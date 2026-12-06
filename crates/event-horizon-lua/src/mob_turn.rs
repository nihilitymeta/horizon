//! The turn runner of a mob's declared handlers (#74): what the goals of an entity part (goal.rs) run
//! their Lua turns on, and what brain behaviors will too. The pieces both use:
//!
//! - [`turn_budget`]: the deadline of one turn (`GOAL_TURN_BUDGET`, or a test's own on its thread);
//! - [`intern`]: a record's name as the `&'static str` a game trait wants, leaked once per name;
//! - [`Handler`]: one handler of one record on one mod, with its strikes and quarantine. A turn that
//!   overruns its deadline is a budget failure: [`GOAL_STRIKES`] of them in a row quarantine the handler,
//!   a `stop` included;
//! - [`Keys`]: a record's handler keys, made once when the record is added to a mob;
//! - [`skipped`] and [`warn_skipped`]: a turn the window budget skipped, counted by the profiler and
//!   warned once per mod ([`SkipWarned`]);
//! - [`run_turn`]: one turn on its deadline, which settles the strikes and drops the actions of a budget
//!   failure. The caller applies the actions that are left;
//! - [`event`]: the `e` table a handler gets (`mob`, and `ctx` made for the call);
//! - [`queue`]: one `e.ctx` action queued for its call, with the call's room (`MAX_ACTIONS`).
//!
//! The window budget itself is `goal_budget::Budget`, shared by every declared handler of every mob.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mlua::{AnyUserData, Error, Lua};
use mod_api::MobRef;

use crate::budget;
use crate::dispatch::{self, Event};
use crate::goal_actions::MAX_ACTIONS;
use crate::goal_budget::{GOAL_STRIKES, GOAL_TURN_BUDGET};
use crate::handles;
use crate::host::{LuaMod, warn_once};
use crate::hostcall::{TurnHost, refused};
use crate::quarantine;

/// The hook a goal or behavior runs when it is left. It runs under the turn deadline like the others, and
/// it is the one hook the window's spent budget (or the mod's share) skips.
pub(crate) const STOP: &str = "stop";

/// The names this process has seen, each leaked once: a trait names its items with `&'static str`, and
/// the names are the mods' declared records, so the leak is bounded by the records declared.
static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// The budget failures in a row of each handler that has any, by mod then handler key. A handler with
/// none has no entry, and a handler's entry goes once it is quarantined (it runs no turn again).
static STRIKES: Mutex<BTreeMap<String, BTreeMap<String, u32>>> = Mutex::new(BTreeMap::new());
/// The entries in [`STRIKES`], which lets a turn with nothing to clear (the common case) skip the lock.
static STRIKING: AtomicUsize = AtomicUsize::new(0);

/// The deadline a turn runs under: `GOAL_TURN_BUDGET`, or in tests a value the test set on its own
/// thread, so tests that check results are not timed against the wall clock.
pub(crate) fn turn_budget() -> Duration {
    #[cfg(test)]
    {
        if let Some(limit) = TURN_BUDGET_OVERRIDE.with(Cell::get) {
            return limit;
        }
    }
    GOAL_TURN_BUDGET
}

#[cfg(test)]
thread_local! {
    /// A test's own turn deadline, on its thread; unset in production.
    pub(crate) static TURN_BUDGET_OVERRIDE: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// The name as a `&'static str`, leaked once per distinct name.
pub(crate) fn intern(name: &str) -> &'static str {
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = names.iter().find(|known| **known == name) {
        return found;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(leaked);
    leaked
}

/// The handler keys of one declared record (a goal or a behavior), one per hook its calls run, made
/// once when the record is added to a mob so that a turn does not format its key.
pub(crate) struct Keys(Box<[(&'static str, String)]>);

impl Keys {
    /// The keys of the record `name` for `hooks`, as `key` makes them.
    pub(crate) fn new(name: &str, hooks: &[&'static str], key: fn(&str, &str) -> String) -> Keys {
        Keys(hooks.iter().map(|hook| (*hook, key(name, hook))).collect())
    }

    /// The key made for `hook`, if it is one of the hooks the keys were made for.
    pub(crate) fn get(&self, hook: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(known, _)| *known == hook)
            .map(|(_, key)| key.as_str())
    }
}

/// One handler of one declared record (a goal or a behavior) on one mod: what a turn of it is recorded
/// against. `label` is the record's name, `noun` what the record is (named in the quarantine warning),
/// `hook` the handler's hook and `key` its key in the mod's handler table.
pub(crate) struct Handler<'a> {
    pub(crate) module: &'a LuaMod,
    pub(crate) label: &'a str,
    pub(crate) noun: &'static str,
    pub(crate) hook: &'a str,
    pub(crate) key: Cow<'a, str>,
}

impl Handler<'_> {
    /// Whether this handler is quarantined for its mod: after `GOAL_STRIKES` budget failures in a row.
    pub(crate) fn quarantined(&self) -> bool {
        quarantine::is_quarantined(self.module.id(), &self.key)
    }

    /// Records how a turn of this handler ended: a budget failure (the turn failed with its deadline
    /// passed) adds a strike, and any other turn clears them. Returns whether the turn's actions are
    /// dropped: a budget failure drops them. The third strike quarantines the handler.
    pub(crate) fn settle(&self, failed: bool, expired: bool) -> bool {
        let id = self.module.id();
        let key: &str = &self.key;
        if !(failed && expired) {
            // No handler has a strike: there is nothing to clear, and no lock to take.
            if STRIKING.load(Ordering::SeqCst) == 0 {
                return false;
            }
            let mut strikes = STRIKES.lock().unwrap_or_else(PoisonError::into_inner);
            clear_strikes(&mut strikes, id, key);
            return false;
        }
        let mut strikes = STRIKES.lock().unwrap_or_else(PoisonError::into_inner);
        let keys = strikes.entry(id.to_owned()).or_default();
        let count = match keys.get_mut(key) {
            Some(count) => count,
            None => {
                STRIKING.fetch_add(1, Ordering::SeqCst);
                keys.entry(key.to_owned()).or_insert(0)
            }
        };
        *count += 1;
        if *count >= GOAL_STRIKES {
            // A quarantined handler runs no turn again, so its strikes are never read again.
            if quarantine::quarantine(id, key) {
                clear_strikes(&mut strikes, id, key);
            }
            warn_once(
                id,
                &format!(
                    "{id}: {}: {} went over its {GOAL_TURN_BUDGET:?} turn budget {GOAL_STRIKES} times in a row; the {} is quarantined",
                    self.label, self.hook, self.noun
                ),
            );
        }
        true
    }
}

/// Clears the strikes of the handler `key` of mod `id`.
fn clear_strikes(strikes: &mut BTreeMap<String, BTreeMap<String, u32>>, id: &str, key: &str) {
    let Some(keys) = strikes.get_mut(id) else {
        return;
    };
    if keys.remove(key).is_some() {
        STRIKING.fetch_sub(1, Ordering::SeqCst);
    }
    if keys.is_empty() {
        strikes.remove(id);
    }
}

/// Whether a mod was warned that the window budget skipped its goals, and its behaviors: once a flag
/// is set, [`warn_skipped`] formats nothing and takes no lock.
#[derive(Debug, Default)]
pub(crate) struct SkipWarned {
    pub(crate) goals: AtomicBool,
    pub(crate) behaviors: AtomicBool,
}

/// Records a turn of `module`'s `hook` that the window budget skipped, so no Lua ran: the profiler
/// counts it (one atomic load while recording is off). A record with no handler for `hook` had
/// nothing to skip, so `has` false records nothing.
pub(crate) fn skipped(module: &LuaMod, hook: &str, has: bool) {
    if has {
        crate::profile::skipped(module.id(), hook);
    }
}

/// Warns once that `module`'s `nouns` (goals, behaviors) were skipped by the window budget. `warned`
/// is the mod's own flag for them (`SkipWarned`); the line is the same each time, and `warn_once`
/// would log it only the first time anyway.
pub(crate) fn warn_skipped(module: &LuaMod, warned: &AtomicBool, nouns: &str) {
    if warned.load(Ordering::Relaxed) || warned.swap(true, Ordering::Relaxed) {
        return;
    }
    let id = module.id();
    warn_once(
        id,
        &format!("{id}: {nouns}: over the shared time budget; some {nouns} were skipped"),
    );
}

/// Runs one turn of `handler` on the deadline `limit` (`message` names a turn the deadline stops). `body`
/// makes the dispatch call, queuing its actions into the vector it is given. A turn that fails (an error,
/// a panic, or a budget failure) sets `failed`, and its error is logged. The strikes are settled, and the
/// actions of a dropped turn are cleared. Returns whether they were dropped; the caller applies the rest.
pub(crate) fn run_turn<A>(
    handler: &Handler<'_>,
    limit: Duration,
    message: &'static str,
    failed: &Cell<bool>,
    actions: &mut Vec<A>,
    body: impl FnOnce(&mut Vec<A>) -> Result<(), String>,
) -> bool {
    let (opened, expired) =
        budget::within_with_expiry(&handler.module.lua(), limit, message, || body(actions));
    if opened.is_err() {
        failed.set(true);
    }
    refused(opened);
    let dropped = handler.settle(failed.get(), expired);
    if dropped {
        actions.clear();
    }
    dropped
}

/// The `e` table a handler gets: `mob` (the MobRef) and `ctx`, made for the call by `ctx` (the call's
/// number is read from the turn, so a kept `ctx` can tell it is stale).
pub(crate) fn event(
    mob: MobRef,
    ctx: fn(&Lua, u64) -> mlua::Result<AnyUserData>,
) -> impl Fn(&Lua, &TurnHost<'_>) -> mlua::Result<Event> {
    move |lua, turn| {
        let data = lua.create_table()?;
        data.raw_set("mob", handles::family_out(lua, mob)?)?;
        let call = turn.mob_call().unwrap_or(0);
        data.raw_set("ctx", ctx(lua, call)?)?;
        dispatch::new_event(lua, data, &[])
    }
}

/// Queues one `e.ctx` action of the call `call` into its turn's `actions`. The turn must be that call
/// (else the `ctx` is stale and `unavailable` is raised), and the call must have room (`MAX_ACTIONS`).
pub(crate) fn queue<A>(
    actions: &mut Vec<A>,
    current: u64,
    call: u64,
    action: A,
    unavailable: &str,
) -> mlua::Result<()> {
    if current != call {
        return Err(Error::runtime(unavailable.to_owned()));
    }
    if actions.len() >= MAX_ACTIONS {
        return Err(Error::runtime(format!(
            "a call may make at most {MAX_ACTIONS} actions; this one is over"
        )));
    }
    actions.push(action);
    Ok(())
}
