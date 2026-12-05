//! The time budget of mod goals (#74): every goal turn of every mob shares one budget of Lua time per
//! window, so a mod's goals cannot take more of a server tick than the budget allows.
//!
//! The host has no tick counter, so the window is a fixed span of wall-clock time: it starts at the
//! first goal turn after the previous window ended, and it lasts [`GOAL_WINDOW`]. Each goal turn is
//! timed; the turns spend the window's [`GOAL_WINDOW_BUDGET`], and once it is spent:
//!
//! - `can_use` answers false without running Lua (the goal does not start);
//! - `can_continue` gives its last answer without running Lua (a running goal is never stopped by
//!   the budget);
//! - `tick` is skipped;
//! - `start` is not budget-gated: it only follows a `can_use` that answered true;
//! - `stop` is skipped too, like `tick`: a skipped `stop` changes nothing but the mod's Lua
//!   notification (the goal stops either way). A `stop` that runs is charged like the other turns.
//!
//! A skipped call costs the budget check and nothing else: the profiler counts it under its hook
//! (`profile::skipped`, the `skipped` of `/luaprofile`) while recording is on, and the mod is warned
//! once, the first time (`mob_turn::warn_skipped`).
//!
//! Fairness, in two parts. While less than [`GOAL_RESERVE`] is left, only a goal that was skipped in
//! the last turn it asked for may start (`can_use` runs for it); the others are skipped. So a goal
//! skipped in one window gets the reserve in the next one before the goals that were never skipped.
//! And one mod may spend at most [`GOAL_MOD_SHARE`] of a window while another mod has goals or
//! behaviors registered (see `enroll`): its turns are skipped, as above, once it reaches the share.
//! A lone mod keeps the whole window.
//!
//! Each goal turn also has its own deadline, [`GOAL_TURN_BUDGET`], which is shorter than the window's
//! budget: a handler that loops is stopped at 1 ms, not at the 50 ms handler budget. So the worst case
//! for one window is [`GOAL_WINDOW_BUDGET`] plus one turn's [`GOAL_TURN_BUDGET`] (a turn that starts
//! just inside the window's budget runs to its deadline). A turn stopped by its deadline is a budget
//! failure: its queued actions are dropped, and [`GOAL_STRIKES`] of them in a row quarantine that goal
//! handler (goal.rs). `stop` is on the same 1 ms deadline and counts strikes the same way.
//!
//! The clock is injected ([`Clock`]), so the window logic is tested with a fake one. [`Budget::shared`]
//! is the process's budget, on the system clock.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The Lua time all goal turns of all mobs may take in one window.
pub const GOAL_WINDOW_BUDGET: Duration = Duration::from_millis(4);
/// The length of a window of wall-clock time.
pub const GOAL_WINDOW: Duration = Duration::from_millis(50);
/// The most of a window one mod may spend while another mod has goals or behaviors registered: half of
/// [`GOAL_WINDOW_BUDGET`].
pub const GOAL_MOD_SHARE: Duration = Duration::from_millis(2);
/// The deadline of one goal turn: its `can_use`, `can_continue`, `tick` or `start` handler, on the
/// interrupt of the mod's Lua state (a nested call may shorten it, never lengthen it).
pub const GOAL_TURN_BUDGET: Duration = Duration::from_millis(1);
/// The budget failures in a row after which a goal handler is quarantined.
pub const GOAL_STRIKES: u32 = 3;
/// The part of the budget kept back for goals that were skipped in their last turn: a `can_use` runs
/// when at least this much is left, or when its goal was skipped.
pub const GOAL_RESERVE: Duration = Duration::from_millis(1);

/// Where the budget reads the time from.
pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The system's monotonic clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The window's state: when it started, how much Lua time its turns have spent, and how much of that each
/// mod spent. `enrolled` is the mods that have goals or behaviors registered; it lasts across windows.
#[derive(Debug, Default)]
struct Window {
    start: Option<Instant>,
    spent: Duration,
    by_mod: BTreeMap<String, Duration>,
    enrolled: BTreeSet<String>,
}

/// The shared budget of goal turns. Every goal turn asks it before it runs and reports its time after.
pub struct Budget {
    clock: Arc<dyn Clock>,
    window: Mutex<Window>,
}

impl Budget {
    /// A budget with no window open, on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Budget {
            clock,
            window: Mutex::new(Window::default()),
        }
    }

    /// Records that `mod_id` has goals or behaviors registered, so the other mods are held to their share.
    pub fn enroll(&self, mod_id: &str) {
        self.with_window(|window, _| {
            if !window.enrolled.contains(mod_id) {
                window.enrolled.insert(mod_id.to_owned());
            }
        });
    }

    /// The process's budget, on the system clock: the one every mod's goals share.
    pub fn shared() -> Arc<Budget> {
        static SHARED: OnceLock<Arc<Budget>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Budget::new(Arc::new(SystemClock)))))
    }

    /// The window that `now` falls in, opened at `now` if the last one ended.
    fn roll(window: &mut Window, now: Instant) {
        match window.start {
            Some(start) if now.saturating_duration_since(start) < GOAL_WINDOW => {}
            _ => {
                window.start = Some(now);
                window.spent = Duration::ZERO;
                window.by_mod.clear();
            }
        }
    }

    /// Whether `mod_id` is within its share: it may spend up to [`GOAL_MOD_SHARE`] of the window, unless
    /// another mod is registered, when it has spent that much already it is held back.
    fn within_share(window: &Window, mod_id: &str) -> bool {
        let others = window.enrolled.iter().any(|other| other != mod_id);
        let own = window.by_mod.get(mod_id).copied().unwrap_or(Duration::ZERO);
        !others || own < GOAL_MOD_SHARE
    }

    fn with_window<T>(&self, f: impl FnOnce(&mut Window, Instant) -> T) -> T {
        let now = self.clock.now();
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        Self::roll(&mut window, now);
        f(&mut window, now)
    }

    /// The Lua time the current window has spent so far.
    #[cfg(test)]
    pub fn spent(&self) -> Duration {
        self.with_window(|window, _| window.spent)
    }

    /// Whether a `can_use` turn of `mod_id` may run: some budget is left, when less than [`GOAL_RESERVE`]
    /// is left its goal was skipped in its last turn (`skipped`), and the mod is within its share.
    pub fn may_start(&self, mod_id: &str, skipped: bool) -> bool {
        self.with_window(|window, _| {
            let left = GOAL_WINDOW_BUDGET.saturating_sub(window.spent);
            !left.is_zero()
                && (left >= GOAL_RESERVE || skipped)
                && Self::within_share(window, mod_id)
        })
    }

    /// Whether a turn of a running goal (`tick`, `can_continue`, `stop`) of `mod_id` may run: some budget
    /// is left and the mod is within its share.
    pub fn may_run(&self, mod_id: &str) -> bool {
        self.with_window(|window, _| {
            window.spent < GOAL_WINDOW_BUDGET && Self::within_share(window, mod_id)
        })
    }

    /// Reports `used` Lua time of a turn of `mod_id`. It counts against the window the turn is in.
    pub fn charge(&self, mod_id: &str, used: Duration) {
        self.with_window(|window, _| {
            window.spent += used;
            // The mod's own entry, made (and its id copied) only by its first charge in the window.
            match window.by_mod.get_mut(mod_id) {
                Some(spent) => *spent += used,
                None => {
                    window.by_mod.insert(mod_id.to_owned(), used);
                }
            }
        });
    }

    /// The clock the budget reads, for the time a turn takes.
    pub fn now(&self) -> Instant {
        self.clock.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock the test moves by hand.
    struct Manual(Mutex<Instant>);

    impl Manual {
        fn at(start: Instant) -> Arc<Manual> {
            Arc::new(Manual(Mutex::new(start)))
        }
        fn advance(&self, by: Duration) {
            *self.0.lock().unwrap() += by;
        }
    }

    impl Clock for Manual {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }
    }

    fn budget_at(start: Instant) -> (Budget, Arc<Manual>) {
        let clock = Manual::at(start);
        (Budget::new(clock.clone()), clock)
    }

    #[test]
    fn a_fresh_budget_has_the_whole_window_to_spend() {
        let (budget, _) = budget_at(Instant::now());
        assert!(budget.may_start("a", false));
        assert!(budget.may_run("a"));
        assert_eq!(budget.spent(), Duration::ZERO);
    }

    #[test]
    fn a_spent_window_refuses_every_turn_but_stop_is_not_asked() {
        let (budget, _) = budget_at(Instant::now());
        budget.charge("a", Duration::from_millis(4));
        assert!(!budget.may_start("a", false));
        assert!(!budget.may_start("a", true));
        assert!(!budget.may_run("a"));
    }

    #[test]
    fn the_next_window_starts_when_the_last_one_has_ended_and_resets_the_spend() {
        let base = Instant::now();
        let (budget, clock) = budget_at(base);
        budget.charge("a", Duration::from_millis(4));
        clock.advance(GOAL_WINDOW - Duration::from_millis(1));
        assert!(!budget.may_run("a"), "the window is still open");
        clock.advance(Duration::from_millis(1));
        assert!(budget.may_run("a"), "the window ended: its spend is gone");
        assert_eq!(budget.spent(), Duration::ZERO);
    }

    #[test]
    fn a_window_opens_at_the_first_turn_not_at_a_fixed_tick() {
        let base = Instant::now();
        let (budget, clock) = budget_at(base);
        clock.advance(Duration::from_secs(10));
        budget.charge("a", Duration::from_millis(1));
        // The window opened at the first call after the clock moved, so it lasts until 50 ms after
        // that, not until 50 ms after `base`.
        clock.advance(GOAL_WINDOW - Duration::from_millis(1));
        assert_eq!(budget.spent(), Duration::from_millis(1));
    }

    #[test]
    fn below_the_reserve_only_a_skipped_goal_may_start() {
        let (budget, _) = budget_at(Instant::now());
        budget.charge(
            "a",
            GOAL_WINDOW_BUDGET - GOAL_RESERVE + Duration::from_micros(1),
        );
        assert!(!budget.may_start("a", false), "a goal not skipped waits");
        assert!(
            budget.may_start("a", true),
            "a goal skipped before may use the reserve"
        );
        assert!(budget.may_run("a"), "a running goal still gets its turn");
    }

    #[test]
    fn at_the_reserve_every_goal_may_start() {
        let (budget, _) = budget_at(Instant::now());
        budget.charge("a", GOAL_WINDOW_BUDGET - GOAL_RESERVE);
        assert!(budget.may_start("a", false));
    }

    #[test]
    fn a_charge_counts_against_the_window_it_is_made_in() {
        let base = Instant::now();
        let (budget, clock) = budget_at(base);
        budget.charge("a", Duration::from_millis(2));
        clock.advance(Duration::from_millis(30));
        budget.charge("a", Duration::from_millis(1));
        assert_eq!(budget.spent(), Duration::from_millis(3));
    }

    #[test]
    fn a_mod_at_its_share_yields_only_while_another_mod_is_registered() {
        let (budget, _) = budget_at(Instant::now());
        budget.enroll("a");
        budget.charge("a", GOAL_MOD_SHARE);
        assert!(budget.may_run("a"), "a lone mod keeps the whole window");
        budget.enroll("b");
        assert!(
            !budget.may_run("a"),
            "at its share with another mod registered"
        );
        assert!(!budget.may_start("a", false));
        assert!(budget.may_run("b"), "the other mod's share is still free");
        assert!(budget.may_start("b", false));
    }
}
