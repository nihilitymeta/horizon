//! The time budget of a Lua state: one interrupt per state, reading a stack of deadlines.
//!
//! A call that must not run for long goes through `within` (or `within_with`). The state gets one
//! interrupt, installed on first use and kept for the state's life. It reads the deadline in force
//! on the thread that runs Lua, which is the earliest deadline on that thread's stack of nested
//! calls into this state, and fails once that deadline has passed. The stack is per thread: a call
//! that ends on one thread never touches the deadlines of a call running on another. The failure is
//! repeated at every interrupt point, so a `pcall` in the mod cannot swallow it. Outside any call
//! the stack is empty, and the interrupt only reads the thread's (empty) stack.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mlua::{Error, Lua, VmState};

/// The message a call stops with when `within` gives none.
const DEFAULT_MESSAGE: &str = "the mod ran over its time budget";

/// The latest deadline a budget can hold, as nanoseconds since its base instant.
const LATEST: u64 = u64::MAX - 1;

/// Source of budget ids, so frames of different states on one thread never mix.
static NEXT_BUDGET: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The calls this thread has running into Lua, innermost last.
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// The budget of one state: its id, its base instant and the state's calls on each thread.
struct Budget {
    id: u64,
    base: Instant,
}

/// One nested call on a thread: the budget it belongs to, the deadline in force for it (never later
/// than its caller's) and the message the interrupt fails with once that deadline passes.
#[derive(Clone, Copy)]
struct Frame {
    budget: u64,
    deadline: u64,
    message: &'static str,
}

impl Budget {
    /// Nanoseconds since the base instant, capped below the latest deadline.
    fn now(&self) -> u64 {
        u64::try_from(self.base.elapsed().as_nanos())
            .unwrap_or(LATEST)
            .min(LATEST)
    }
}

/// The innermost frame of `budget` on the calling thread, if a call of it runs here.
fn innermost(frames: &[Frame], budget: u64) -> Option<Frame> {
    frames
        .iter()
        .rev()
        .find(|frame| frame.budget == budget)
        .copied()
}

/// Pops the frame of one call when it ends, also when the call panics. A guard belongs to the thread
/// that made it: it is not `Send`, so it cannot pop another thread's frames.
struct Guard {
    depth: usize,
    /// The deadline this call asked for (its own, which an outer call may have shortened).
    own: u64,
    _thread_bound: PhantomData<*const ()>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Guards are scoped, so the frames above `depth` are this call's and nothing else's.
        let _ = FRAMES.try_with(|frames| frames.borrow_mut().truncate(self.depth));
    }
}

/// Runs `f`, a call into `lua`, with `limit` as its time budget. The call stops with the default
/// message once the budget is spent. See `within_with`.
pub fn within<T>(lua: &Lua, limit: Duration, f: impl FnOnce() -> T) -> T {
    within_with(lua, limit, DEFAULT_MESSAGE, f)
}

/// Runs `f`, a call into `lua`, with `limit` as its time budget, and fails the call with `message`
/// once that budget is spent. If a budget is already running on this thread for this state (a nested
/// call), the deadline in force is the earlier of the two, so a nested call never extends its caller.
/// When `f` returns, the caller's deadline is restored.
pub fn within_with<T>(
    lua: &Lua,
    limit: Duration,
    message: &'static str,
    f: impl FnOnce() -> T,
) -> T {
    let budget = install(lua);
    let _guard = enter(&budget, limit, message);
    f()
}

/// Runs `f` as `within_with`, and also says whether the call's own deadline had passed by the time `f`
/// returned. A call that failed with the deadline passed was stopped by its time budget, as opposed to
/// failing for another reason; the caller uses this to tell the two apart.
pub fn within_with_expiry<T>(
    lua: &Lua,
    limit: Duration,
    message: &'static str,
    f: impl FnOnce() -> T,
) -> (T, bool) {
    let budget = install(lua);
    let guard = enter(&budget, limit, message);
    let out = f();
    let expired = budget.now() >= guard.own;
    (out, expired)
}

/// The state's budget, installing its one interrupt on first use.
fn install(lua: &Lua) -> Arc<Budget> {
    if let Some(existing) = lua.app_data_ref::<Arc<Budget>>() {
        return Arc::clone(&existing);
    }
    let budget = Arc::new(Budget {
        id: NEXT_BUDGET.fetch_add(1, Ordering::Relaxed),
        base: Instant::now(),
    });
    lua.set_app_data(Arc::clone(&budget));
    let interrupt = Arc::clone(&budget);
    lua.set_interrupt(move |_| check(&interrupt));
    budget
}

/// Pushes the frame of a call that may run for `limit` on this thread and returns the guard that
/// pops it.
fn enter(budget: &Budget, limit: Duration, message: &'static str) -> Guard {
    let limit = u64::try_from(limit.as_nanos()).unwrap_or(LATEST);
    let own = budget.now().saturating_add(limit).min(LATEST);
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let depth = frames.len();
        let frame = match innermost(&frames, budget.id) {
            Some(outer) if outer.deadline <= own => outer,
            _ => Frame {
                budget: budget.id,
                deadline: own,
                message,
            },
        };
        frames.push(frame);
        Guard {
            depth,
            own,
            _thread_bound: PhantomData,
        }
    })
}

/// The interrupt: on the thread running Lua, continue while that thread's deadline for this state is
/// ahead, and fail once it has passed. A thread with no call of this state running has no deadline.
fn check(budget: &Budget) -> mlua::Result<VmState> {
    let frame = FRAMES
        .try_with(|frames| innermost(&frames.borrow(), budget.id))
        .ok()
        .flatten();
    match frame {
        Some(frame) if budget.now() >= frame.deadline => Err(Error::runtime(frame.message)),
        _ => Ok(VmState::Continue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::new_state;

    /// The most a test lets a stopped call take. Far past every budget used here, so a call that
    /// was not stopped fails the test instead of hanging it.
    const SLACK: Duration = Duration::from_secs(5);

    #[test]
    fn a_runaway_is_stopped_at_its_deadline() {
        let lua = new_state().unwrap();
        let limit = Duration::from_millis(100);
        let started = Instant::now();
        let result = within(&lua, limit, || lua.load("while true do end").exec());
        let elapsed = started.elapsed();
        assert!(result.is_err(), "the loop must be stopped");
        assert!(elapsed >= limit, "stopped early: {elapsed:?}");
        assert!(elapsed < SLACK, "not stopped in time: {elapsed:?}");
    }

    #[test]
    fn the_state_is_usable_after_and_costs_nothing_when_idle() {
        let lua = new_state().unwrap();
        let _ = within(&lua, Duration::from_millis(50), || {
            lua.load("while true do end").exec()
        });
        let sum: i64 = lua.load("return 1 + 1").eval().unwrap();
        assert_eq!(sum, 2);
        // Outside any call the interrupt is installed but has no deadline, so a long loop runs.
        let started = Instant::now();
        let count: i64 = lua
            .load("local n = 0 for _ = 1, 5000000 do n = n + 1 end return n")
            .eval()
            .unwrap();
        assert_eq!(count, 5_000_000);
        assert!(started.elapsed() < SLACK);
    }

    #[test]
    fn a_nested_call_cannot_extend_its_caller() {
        let lua = new_state().unwrap();
        let outer = Duration::from_millis(100);
        let started = Instant::now();
        let result = within(&lua, outer, || {
            let inner = lua
                .create_function(|lua, ()| {
                    within(lua, Duration::from_secs(10), || {
                        lua.load("while true do end").exec()
                    })
                })
                .unwrap();
            inner.call::<()>(())
        });
        let elapsed = started.elapsed();
        assert!(result.is_err(), "the inner loop must be stopped");
        assert!(elapsed >= outer, "stopped early: {elapsed:?}");
        assert!(
            elapsed < Duration::from_secs(2),
            "the inner call ran past its caller's deadline: {elapsed:?}"
        );
    }

    #[test]
    fn a_nested_call_may_shorten_and_the_outer_budget_is_restored() {
        let lua = new_state().unwrap();
        let outer = Duration::from_millis(400);
        let inner_limit = Duration::from_millis(50);
        let started = Instant::now();
        let result = within(&lua, outer, || {
            let inner = lua
                .create_function(move |lua, ()| {
                    within(lua, inner_limit, || lua.load("while true do end").exec())
                })
                .unwrap();
            // The inner call is stopped at its own 50 ms; the outer call then keeps running.
            assert!(inner.call::<()>(()).is_err());
            lua.load("while true do end").exec()
        });
        let elapsed = started.elapsed();
        assert!(result.is_err(), "the outer loop must be stopped");
        assert!(
            elapsed >= outer,
            "the outer deadline was not restored after the inner call: {elapsed:?}"
        );
        assert!(elapsed < SLACK, "not stopped in time: {elapsed:?}");
    }

    #[test]
    fn pcall_cannot_swallow_the_budget_through_within() {
        let lua = new_state().unwrap();
        let started = Instant::now();
        let result = within(&lua, Duration::from_millis(100), || {
            lua.load("while true do pcall(function() while true do end end) end")
                .exec()
        });
        assert!(result.is_err(), "a pcall must not swallow the stop");
        assert!(started.elapsed() < SLACK);
    }

    #[test]
    fn expiry_tells_a_stopped_call_from_one_that_failed_early() {
        let lua = new_state().unwrap();
        let limit = Duration::from_millis(20);
        let (stopped, expired) = within_with_expiry(&lua, limit, "stopped", || {
            lua.load("while true do end").exec().is_err()
        });
        assert!(stopped && expired, "the loop is stopped by its deadline");
        let (failed, expired) = within_with_expiry(&lua, Duration::from_secs(5), "late", || {
            lua.load("error('early')").exec().is_err()
        });
        assert!(
            failed && !expired,
            "an ordinary error well before the deadline"
        );
    }

    #[test]
    fn the_failure_carries_the_message_of_the_call_that_ran_over() {
        let lua = new_state().unwrap();
        let err = within_with(
            &lua,
            Duration::from_millis(50),
            "the test call ran over",
            || lua.load("while true do end").exec(),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("the test call ran over"),
            "got {err}"
        );
    }

    #[test]
    fn a_call_ending_on_one_thread_keeps_another_threads_deadline() {
        // Thread A enters its call (frame on the stack), sleeps, then holds the state's lock for
        // 0.4 s of Lua. Thread B enters while A sleeps (its own frame, 20 ms budget) and queues
        // for the lock at 250 ms, while A still holds it. A's call ends first and its frame is
        // popped; B must still be stopped by its own deadline with its own message, and A's call
        // must end normally.
        let lua = new_state().unwrap();
        let base = Instant::now();
        let spent = lua
            .create_function(move |_, ()| Ok(base.elapsed().as_millis() as u64))
            .unwrap();
        let a_chunk = lua
            .load("local s = ... local s0 = s() while s() - s0 < 400 do end")
            .into_function()
            .unwrap();
        let b_chunk = lua
            .load("local s = ... while s() < 2000 do end")
            .into_function()
            .unwrap();
        let (a_lua, a_spent) = (lua.clone(), spent.clone());
        let a = std::thread::spawn(move || {
            within(&a_lua, Duration::from_secs(10), || {
                std::thread::sleep(Duration::from_millis(200));
                a_chunk.call::<()>(a_spent)
            })
        });
        std::thread::sleep(Duration::from_millis(100));
        let (b_lua, b_spent) = (lua.clone(), spent);
        let b_started = Instant::now();
        let b = std::thread::spawn(move || {
            let result = within_with(
                &b_lua,
                Duration::from_millis(20),
                "thread B ran over",
                || {
                    std::thread::sleep(Duration::from_millis(150));
                    b_chunk.call::<()>(b_spent)
                },
            );
            (result, b_started.elapsed())
        });
        let a_result = a.join().unwrap();
        let (b_result, b_elapsed) = b.join().unwrap();
        assert!(
            a_result.is_ok(),
            "thread A's call was disturbed: {a_result:?}"
        );
        let err = b_result.expect_err("thread B must be stopped by its own deadline");
        assert!(err.to_string().contains("thread B ran over"), "got {err}");
        assert!(
            b_elapsed < Duration::from_secs(1),
            "B not stopped in time: {b_elapsed:?}"
        );
    }
}
