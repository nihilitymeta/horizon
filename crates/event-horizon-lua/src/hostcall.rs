//! Host calls from a Lua handler (issue 74): a handle that reaches the host of the hook call that is
//! running, with no `'static` host and no `unsafe`.
//!
//! A hook hands its host to the dispatch functions as a [`TurnHost`]: the real `mod_api` host kind
//! its method was given (`ServerHost`, `ClientHost`, `Host`), or [`TurnHost::None`] for a hook that
//! gets none. For each mod's turn, [`scoped`] opens a `Lua::scope` and creates one scoped Lua
//! function that closes over that host. A scope may borrow for one call only, so the host never has
//! to be `'static`. The function is stored in the Lua registry under [`SLOT`] and cleared before the
//! scope ends, so a handle kept from an earlier fire finds no slot and raises
//! `no host call outside a hook`.
//!
//! A handle's method is an ordinary `'static` callback: it finds the slot and calls it with the
//! operation's name. The scoped function charges the turn's budget and runs the operation against
//! the turn's host, which must be of the kind the operation needs: a read needs [`TurnHost::read`],
//! a write needs [`TurnHost::server`]. A turn without that kind raises `not available in this hook`.
//! A `None` turn opens a scope too, with no host: its calls raise `not available in this hook`,
//! and a call outside any hook raises `no host call outside a hook`.
//!
//! The operations are the generated handle methods ([`crate::generated::handles`]): `run` converts
//! the arguments, calls the game's method through the turn's host, and converts the result. A
//! handle's userdata passes itself as the first argument, so the operation finds the handle it
//! names. The H0 stub's operations exist under `cfg(test)` only.
//!
//! Re-entrancy: a host call may fire a hook again on this thread. A mod whose turn is open is
//! skipped there (one log line per mod per top-level call), the other mods run, and the nesting is
//! limited to [`MAX_DEPTH`] hook calls open at once. A call past that is refused to its caller.
//!
//! Budget: each turn may spend [`TURN_BUDGET`] units. A read costs 1, a write 10 and a heavy read
//! 100. A call past the budget raises, and the budget stays spent for the rest of the turn, so a
//! `pcall` cannot keep the turn going. The turn is then void, as a failing handler's is. A write is
//! not rolled back by a void turn: the host keeps it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use event_horizon_lua_convert::scalar::ToLuaValue;
use horizon_client::crash::contain;
use mlua::{AnyUserData, Error, Lua, MultiValue, Table, Value};
use mod_api::{BlockClick, ClientHost, Host, HostSide, ServerHost};

use crate::host::{Escaped, LuaMod, warn_once, warn_problem};
use crate::manifest::Power;

/// A right click as a Lua handler reads it (`click` in `use_without_item` and `use_item_on`): its
/// side, dimension, block position, hit, hand, player, the held stack (`stack`, already converted by
/// the generated code: nil for an empty hand) and the player's entity id.
pub(crate) fn block_click_lua(
    lua: &Lua,
    click: &BlockClick<'_>,
    stack: Value,
) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("side", click.side.to_lua_value(lua)?)?;
    table.raw_set("dimension", click.dimension.to_lua_value(lua)?)?;
    table.raw_set("pos", click.pos.to_lua_value(lua)?)?;
    table.raw_set("hit", click.hit.to_lua_value(lua)?)?;
    table.raw_set("hand", click.hand.to_lua_value(lua)?)?;
    table.raw_set("stack", stack)?;
    table.raw_set("player", click.player.to_lua_value(lua)?)?;
    table.raw_set("player_entity_id", click.player_entity_id)?;
    Ok(table)
}

/// The units one turn may spend on host calls.
pub const TURN_BUDGET: u32 = 10_000;
/// The hook calls that may be open at once on one thread. A call past this is refused.
pub const MAX_DEPTH: u32 = 8;
/// The Lua registry key of the turn's scoped function. Only [`scoped`] sets it, and only in a turn.
pub(crate) const SLOT: &str = "event_horizon.host_call";
/// Raised when a handle is called with no turn open.
pub const OUTSIDE: &str = "no host call outside a hook";
/// Raised when the turn's host is not of the kind the operation needs.
pub const NOT_HERE: &str = "not available in this hook";
const SPENT: &str = "host call budget is spent for this turn";
/// Raised by a host call that panicked, and by every later host call of that turn.
const HOST_PANICKED: &str = "the game's host panicked";
/// How much of a panic's message a log line keeps, in characters.
const PANIC_CHARS: usize = 200;

/// The host a hook gave for one call, by the kind its method takes.
pub enum TurnHost<'a> {
    /// A hook that fired on the server: writes and reads.
    Server(&'a mut dyn ServerHost),
    /// A hook that fired on the client: the client's services and reads.
    Client(&'a mut dyn ClientHost),
    /// A read-only client hook.
    ClientRead(&'a dyn ClientHost),
    /// A read-only hook.
    Read(&'a dyn Host),
    /// A goal's handler (#74, B1): reads through `host`; its `e.ctx` actions are queued in `actions`
    /// for the goal call `call` (see goal_actions.rs), and no handle write reaches the mob here.
    Goal {
        host: &'a dyn Host,
        actions: &'a mut Vec<crate::goal_actions::GoalAction>,
        call: u64,
    },
    /// A brain behavior's handler (#74, B2b): as a goal's, with its `e.ctx` actions queued in `actions`
    /// (see behavior_actions.rs) for the behavior call `call`.
    Behavior {
        host: &'a dyn Host,
        actions: &'a mut Vec<crate::behavior_actions::BehaviorAction>,
        call: u64,
    },
    /// A hook that gets no host. Its handles raise `no host call outside a hook`.
    None,
    /// A loot hook: no host, but the tag service its event carries (`horizon.tag_contains` reads it).
    Tags(&'a dyn mod_api::Tags),
}

/// The side a hook call fired on. A hook given a [`HostSide`] (or a server or client host) fires on
/// the side its host belongs to, so the turn says it; a hook given no such host does not say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FiredSide {
    Client,
    Server,
}

impl<'a> TurnHost<'a> {
    /// The turn of a hook that is given a [`HostSide`]: the side it fired on.
    pub fn of_side(side: HostSide<'a>) -> TurnHost<'a> {
        match side {
            HostSide::Server(host) => TurnHost::Server(host),
            HostSide::Client(host) => TurnHost::Client(host),
        }
    }

    /// The side this turn's hook fired on, when its host says: a server host is the server's, a
    /// client host the client's. `None` for a hook whose turn carries no side (a level, a goal, a
    /// behavior, a read or no host): the gate then runs the mod as it did before this was known.
    pub(crate) fn fired(&self) -> Option<FiredSide> {
        match self {
            TurnHost::Server(_) => Some(FiredSide::Server),
            TurnHost::Client(_) | TurnHost::ClientRead(_) => Some(FiredSide::Client),
            TurnHost::Read(_)
            | TurnHost::Goal { .. }
            | TurnHost::Behavior { .. }
            | TurnHost::Tags(_)
            | TurnHost::None => None,
        }
    }

    /// The host for a read: every kind but `None` has one (a server or client host upcast to `Host`).
    pub fn read(&self) -> Option<&dyn Host> {
        match self {
            TurnHost::Server(host) => Some(&**host as &dyn Host),
            TurnHost::Client(host) => Some(&**host as &dyn Host),
            TurnHost::ClientRead(host) => Some(*host as &dyn Host),
            TurnHost::Read(host) => Some(*host),
            TurnHost::Goal { host, .. } => Some(*host),
            TurnHost::Behavior { host, .. } => Some(*host),
            TurnHost::Tags(_) | TurnHost::None => None,
        }
    }

    /// [`TurnHost::read`], or a host that refuses every read. The generated hooks convert their
    /// carried values through this inside their closures; a hook that has a host always has a read.
    pub fn read_or_unavailable(&self) -> &dyn Host {
        self.read().unwrap_or(&Unavailable)
    }

    /// The host for a write, when the turn's hook is a server hook.
    pub fn server(&mut self) -> Option<&mut dyn ServerHost> {
        match self {
            TurnHost::Server(host) => Some(&mut **host),
            _ => None,
        }
    }

    /// The host for the client's services, when the turn's hook is a writable client hook.
    pub fn client(&mut self) -> Option<&mut dyn ClientHost> {
        match self {
            TurnHost::Client(host) => Some(&mut **host),
            _ => None,
        }
    }

    /// The same host for one mod's turn, borrowed again so each mod gets its own scope.
    fn reborrow(&mut self) -> TurnHost<'_> {
        match self {
            TurnHost::Server(host) => TurnHost::Server(&mut **host),
            TurnHost::Client(host) => TurnHost::Client(&mut **host),
            TurnHost::ClientRead(host) => TurnHost::ClientRead(*host),
            TurnHost::Read(host) => TurnHost::Read(*host),
            TurnHost::Tags(tags) => TurnHost::Tags(*tags),
            TurnHost::Goal {
                host,
                actions,
                call,
            } => TurnHost::Goal {
                host: *host,
                actions,
                call: *call,
            },
            TurnHost::Behavior {
                host,
                actions,
                call,
            } => TurnHost::Behavior {
                host: *host,
                actions,
                call: *call,
            },
            TurnHost::None => TurnHost::None,
        }
    }

    /// The call a goal's or a behavior's turn is for, if the turn is one of those.
    pub(crate) fn mob_call(&self) -> Option<u64> {
        match self {
            TurnHost::Goal { call, .. } | TurnHost::Behavior { call, .. } => Some(*call),
            _ => None,
        }
    }
}

/// The host of a turn that has none: every read is refused, as a stale handle's is.
struct Unavailable;
mod_api::impl_host_areas!(Unavailable);
impl Host for Unavailable {}

thread_local! {
    /// The hook calls open on this thread.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Lets go of one open hook call when it ends, also when it panics.
pub(crate) struct OpenCall;

impl Drop for OpenCall {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

/// Opens one hook call on this thread. Refused, with the reason, past [`MAX_DEPTH`].
pub(crate) fn open_call(hook: &str) -> Result<OpenCall, String> {
    let depth = DEPTH.with(Cell::get);
    if depth >= MAX_DEPTH {
        return Err(format!(
            "{hook} is refused: hook calls are nested more than {MAX_DEPTH} deep"
        ));
    }
    DEPTH.with(|open| open.set(depth + 1));
    Ok(OpenCall)
}

/// Logs a hook call that was refused, so the hook's mods do not run. The generated hooks call this
/// on the result of their dispatch.
pub fn refused(result: Result<(), String>) {
    if let Err(err) = result {
        warn_once("host", &Escaped(err).to_string());
    }
}

/// Logs that a mod was skipped because its turn is open: once per process for each mod and hook.
pub(crate) fn note_skipped(id: &str, hook: &str) {
    warn_once(
        id,
        &format!("{id}: {hook}: skipped, this mod's turn is already open"),
    );
}

/// What a turn's scope saw: its budget ran out, or a host call panicked (the message of the first).
/// Either voids the turn, and the scope refuses every later host call of it.
///
/// It also carries who the turn is for ([`TurnScope`]: the mod's id and its effective powers,
/// `powers.rs`), which the scope checks before a gated host call. Every mod turn is opened with
/// [`Void::for_mod`].
#[cfg_attr(test, derive(Default))]
pub(crate) struct Void {
    spent: Cell<bool>,
    panic: RefCell<Option<String>>,
    /// Synced attachment writes this turn has made or tried (see `attachments::MAX_SYNC_WRITES`).
    synced: Cell<u32>,
    /// The turn's walks of the volumes it used, by id, until it writes to one (`volumes.rs`).
    volume_scans: RefCell<HashMap<String, crate::volumes::Scan>>,
    /// Who the turn is for, the mod's own, shared by its turns.
    scope: Arc<TurnScope>,
}

/// Who a mod's turns are for, the same in each of them: the mod's own (`LuaMod::turn_scope`), so opening
/// a turn copies none of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct TurnScope {
    /// The mod whose turn this is, named in a refusal.
    pub(crate) owner: String,
    /// The powers the mod holds in effect; a gated call needs its power here.
    pub(crate) powers: Vec<Power>,
    /// The owner's limits the guard checks a gated call against (`powers::Limits`).
    pub(crate) limits: crate::powers::Limits,
    /// The owner's command rule for the mod, checked by the guard of `run_command` (`command_guard.rs`).
    pub(crate) commands: crate::command_guard::CommandPolicy,
}

impl Void {
    /// The scope of one turn of `m`: nothing spent, nothing panicked, its id and its effective powers.
    pub(crate) fn for_mod(m: &LuaMod) -> Void {
        Void {
            spent: Cell::new(false),
            panic: RefCell::new(None),
            synced: Cell::new(0),
            volume_scans: RefCell::new(HashMap::new()),
            scope: Arc::clone(m.turn_scope()),
        }
    }

    /// The mod whose turn this is.
    pub(crate) fn owner(&self) -> &str {
        &self.scope.owner
    }

    /// The owner's limits on the mod (`powers::Limits`).
    pub(crate) fn limits(&self) -> &crate::powers::Limits {
        &self.scope.limits
    }

    /// The turn's walk of volume `id`, if it made one and has not written to the volume since.
    pub(crate) fn volume_scan(&self, id: &str) -> Option<crate::volumes::Scan> {
        self.volume_scans.borrow().get(id).cloned()
    }

    /// Keeps the turn's walk of volume `id`.
    pub(crate) fn keep_volume_scan(&self, id: &str, scan: crate::volumes::Scan) {
        self.volume_scans.borrow_mut().insert(id.to_owned(), scan);
    }

    /// Drops the turn's walk of volume `id`: the turn is writing to it.
    pub(crate) fn forget_volume_scan(&self, id: &str) {
        self.volume_scans.borrow_mut().remove(id);
    }

    /// Counts one synced attachment write in this turn: false, and nothing counted, once the turn has
    /// `attachments::MAX_SYNC_WRITES` of them.
    pub(crate) fn take_synced_write(&self) -> bool {
        let count = self.synced.get();
        if count >= crate::attachments::MAX_SYNC_WRITES {
            return false;
        }
        self.synced.set(count + 1);
        true
    }

    /// Whether the turn is void: its budget was spent or a host call panicked.
    pub(crate) fn is_void(&self) -> bool {
        self.spent.get() || self.panic.borrow().is_some()
    }

    /// The message of the first host call that panicked in this turn, if one did.
    pub(crate) fn panic_message(&self) -> Option<String> {
        self.panic.borrow().clone()
    }
}

/// Clears the turn's scoped function from [`SLOT`] when it goes, also when the turn unwinds.
struct Slot<'a>(&'a Lua);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let _ = self.0.set_named_registry_value(SLOT, Value::Nil);
    }
}

/// Runs `body` for one mod's turn with `host` open to its handles. A scope holds the scoped
/// function under [`SLOT`] while `body` runs, for every turn, the `None` turn included (its
/// operations find no host). What the scope saw (an exhausted budget, a panicking host call) is
/// recorded in `void`, which the caller checks: it voids the turn even when a `pcall` hid the
/// raise. An error from the scope itself is returned as is.
pub(crate) fn scoped<R>(
    lua: &Lua,
    host: &mut TurnHost<'_>,
    void: &Void,
    body: impl FnOnce(&Lua) -> R,
) -> mlua::Result<R> {
    let mut turn_host = host.reborrow();
    if let Some(server) = turn_host.server() {
        crate::display::flush_turn(server);
    }
    lua.scope(|scope| {
        let mut spent = 0u32;
        let mut counts = crate::powers::TurnCounts::default();
        let calls = scope.create_function_mut(
            move |lua: &Lua, (op, this, args): (String, AnyUserData, MultiValue)| {
                if void.panic.borrow().is_some() {
                    return Err(Error::runtime(HOST_PANICKED));
                }
                if void.spent.get() {
                    return Err(Error::runtime(SPENT));
                }
                let cost = op_cost(&op)?;
                // A gated call the mod does not hold the power for is refused before the host sees it. The
                // refusal is a plain error (the turn is not voided) and costs one unit, not the call's cost;
                // it still needs that one unit left in the turn's budget.
                if let Some(power) =
                    crate::powers::required(&op).filter(|p| !void.scope.powers.contains(p))
                {
                    if spent + 1 > TURN_BUDGET {
                        void.spent.set(true);
                        return Err(Error::runtime(SPENT));
                    }
                    spent += 1;
                    return Err(crate::powers::refuse(&op, &void.scope.owner, power));
                }
                // The guard's own rules refuse a call the power check let through, before the host sees it. Like
                // a power refusal it is a plain error and costs one unit.
                if let Err(refusal) = crate::powers::guard(
                    &op,
                    &args,
                    &mut counts,
                    &void.scope.limits,
                    &void.scope.commands,
                ) {
                    if spent + 1 > TURN_BUDGET {
                        void.spent.set(true);
                        return Err(Error::runtime(SPENT));
                    }
                    spent += 1;
                    return Err(refusal);
                }
                // The raw merge's own rules (a player target, the protected keys), as a guard refusal.
                if let Err(refusal) = crate::nbt_merge::check(&op, &this, &args, &turn_host) {
                    if spent + 1 > TURN_BUDGET {
                        void.spent.set(true);
                        return Err(Error::runtime(SPENT));
                    }
                    spent += 1;
                    return Err(refusal);
                }
                // The disconnect's rules (the target's level, one plain reason, the turn's count). The host receives the
                // reason it rewrites: the mod's id in front, cut to 200 characters.
                let args = match crate::disconnect::check(
                    &op,
                    &this,
                    &args,
                    &turn_host,
                    &void.scope.owner,
                    &mut counts,
                    &void.scope.limits,
                    lua,
                ) {
                    Ok(Some(rewritten)) => rewritten,
                    Ok(None) => args,
                    Err(refusal) => {
                        if spent + 1 > TURN_BUDGET {
                            void.spent.set(true);
                            return Err(Error::runtime(SPENT));
                        }
                        spent += 1;
                        return Err(refusal);
                    }
                };
                if spent + cost > TURN_BUDGET {
                    void.spent.set(true);
                    return Err(Error::runtime(SPENT));
                }
                spent += cost;
                // A panic in the game's host is contained here, so it does not reach the panic hook's
                // exit or unwind through Lua: the turn is void and the handler sees a plain error.
                match contain(|| run_op(lua, &mut turn_host, &op, this, args, void)) {
                    Ok(result) => result,
                    Err(message) => {
                        void.panic.borrow_mut().get_or_insert(message);
                        Err(Error::runtime(HOST_PANICKED))
                    }
                }
            },
        )?;
        lua.set_named_registry_value(SLOT, calls)?;
        let _slot = Slot(lua);
        Ok(body(lua))
    })
}

/// The log line for a host call that panicked in a turn: the mod, the hook, and the first
/// [`PANIC_CHARS`] characters of the message, escaped. A `not implemented` panic is the game's host
/// leaving a method unprovided, so the line says so. The panic that quarantined the pair says so too.
pub(crate) fn panic_line(id: &str, hook: &str, message: &str, quarantined: bool) -> String {
    let shown: String = message.chars().take(PANIC_CHARS).collect();
    let mut line = format!("{id}: {hook}: the game's host panicked: {}", Escaped(shown));
    if message.contains("not implemented") {
        line.push_str(" (this host does not provide the method named in the message)");
    }
    if quarantined {
        line.push_str(" (this mod no longer receives this hook)");
    }
    line
}

/// Records a contained panic of mod `id` in `hook`: the pair is quarantined (when the set has room),
/// and the panic is logged once through `warn_once`.
pub(crate) fn record_panic(id: &str, hook: &str, message: &str) {
    let quarantined = crate::quarantine::quarantine(id, hook);
    warn_problem(id, &panic_line(id, hook, message, quarantined));
}

/// Logs a host call's panic once, if the turn had one. Returns whether it had one.
pub(crate) fn log_panic(id: &str, hook: &str, void: &Void) -> bool {
    match void.panic_message() {
        Some(message) => {
            record_panic(id, hook, &message);
            true
        }
        None => false,
    }
}

/// Runs one step of a mod's turn on the host's side (a build, a commit, a handler group). A panic in
/// it is contained and logged once with [`panic_line`]; the step gives `None`, which ends the turn.
pub(crate) fn contained<T>(id: &str, hook: &str, step: impl FnOnce() -> T) -> Option<T> {
    match contain(step) {
        Ok(value) => Some(value),
        Err(message) => {
            record_panic(id, hook, &message);
            None
        }
    }
}

/// Runs one mod's handlers in its turn with `host` open. Returns whether the turn failed: a handler
/// raised, the scope failed, the budget ran out, or a host call panicked (logged here, once).
pub(crate) fn run_hosted(
    m: &LuaMod,
    hook: &str,
    host: &mut TurnHost<'_>,
    handlers: &[mlua::Function],
    event: &mlua::Table,
) -> bool {
    let void = Void::for_mod(m);
    let outcome = scoped(&m.lua(), host, &void, |lua| {
        let mut failed = false;
        for handler in handlers {
            let called = crate::profile::timed(m.id(), hook, || {
                crate::host::call_handler(lua, handler, event)
            });
            if let Err(err) = called {
                // A panicking host call already has its line; the handler's error is its echo.
                if void.panic_message().is_none() {
                    warn_problem(m.id(), &format!("{}: {hook}: {}", m.id(), Escaped(err)));
                }
                failed = true;
            }
        }
        failed
    });
    if log_panic(m.id(), hook, &void) {
        return true;
    }
    match outcome {
        Ok(failed) => failed || void.is_void(),
        Err(err) => {
            warn_problem(m.id(), &format!("{}: {hook}: {}", m.id(), Escaped(err)));
            true
        }
    }
}

/// The handle's side of a host call: find the turn's scoped function and call it with the
/// operation's name, the handle's userdata (its first argument) and the rest of the arguments.
/// Outside a hook there is no scoped function.
pub fn host_call(
    lua: &Lua,
    op: &'static str,
    this: AnyUserData,
    args: MultiValue,
) -> mlua::Result<Value> {
    let slot: Option<mlua::Function> = lua.named_registry_value(SLOT)?;
    match slot {
        Some(slot) => slot.call((op, this, args)),
        None => Err(Error::runtime(OUTSIDE)),
    }
}

fn unknown(op: &str) -> Error {
    Error::runtime(format!("unknown host call {op}"))
}

/// What an operation costs, from the generated table of the handle families.
#[cfg(not(test))]
fn op_cost(op: &str) -> mlua::Result<u32> {
    if let Some(cost) = crate::goal_actions::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::behavior_actions::cost(op) {
        return Ok(cost);
    }
    if op == crate::commands::FEEDBACK_OP {
        return Ok(crate::commands::FEEDBACK_COST);
    }
    if op == crate::data_maps::DATA_MAP_OP {
        return Ok(crate::data_maps::DATA_MAP_COST);
    }
    if let Some(cost) = crate::tags_lua::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::dev_lua::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::attachments::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::volumes::cost(op) {
        return Ok(cost);
    }
    crate::generated::handles::cost(op).ok_or_else(|| unknown(op))
}

/// Runs an operation through the generated table.
#[cfg(not(test))]
fn run_op(
    lua: &Lua,
    host: &mut TurnHost<'_>,
    op: &str,
    this: AnyUserData,
    args: MultiValue,
    void: &Void,
) -> mlua::Result<Value> {
    if crate::goal_actions::is_op(op) {
        return crate::goal_actions::run(host, op, &this, args);
    }
    if crate::behavior_actions::is_op(op) {
        return crate::behavior_actions::run(host, op, &this, args);
    }
    if op == crate::commands::FEEDBACK_OP {
        return crate::commands::feedback_op(host, &this, args);
    }
    if op == crate::data_maps::DATA_MAP_OP {
        return crate::data_maps::data_map_op(lua, host, args);
    }
    if crate::tags_lua::is_op(op) {
        return crate::tags_lua::run(lua, host, op, args);
    }
    if crate::dev_lua::is_op(op) {
        return crate::dev_lua::run(host, op, args);
    }
    if crate::attachments::cost(op).is_some() {
        return crate::attachments::run(lua, host, op, &this, args, void);
    }
    if crate::volumes::cost(op).is_some() {
        return crate::volumes::run(lua, host, op, &this, args, void);
    }
    crate::generated::handles::run(lua, host, op, &this, args).unwrap_or_else(|| Err(unknown(op)))
}

/// The H0 stub's table first, then the generated one: the stub's names are not generated names.
#[cfg(test)]
fn op_cost(op: &str) -> mlua::Result<u32> {
    if let Some(cost) = crate::goal_actions::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::behavior_actions::cost(op) {
        return Ok(cost);
    }
    if op == crate::commands::FEEDBACK_OP {
        return Ok(crate::commands::FEEDBACK_COST);
    }
    if op == crate::data_maps::DATA_MAP_OP {
        return Ok(crate::data_maps::DATA_MAP_COST);
    }
    if let Some(cost) = crate::tags_lua::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::dev_lua::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::attachments::cost(op) {
        return Ok(cost);
    }
    if let Some(cost) = crate::volumes::cost(op) {
        return Ok(cost);
    }
    match stub::cost(op) {
        Some(cost) => Ok(cost),
        None => crate::generated::handles::cost(op).ok_or_else(|| unknown(op)),
    }
}

#[cfg(test)]
fn run_op(
    lua: &Lua,
    host: &mut TurnHost<'_>,
    op: &str,
    this: AnyUserData,
    args: MultiValue,
    void: &Void,
) -> mlua::Result<Value> {
    if crate::goal_actions::is_op(op) {
        return crate::goal_actions::run(host, op, &this, args);
    }
    if crate::behavior_actions::is_op(op) {
        return crate::behavior_actions::run(host, op, &this, args);
    }
    if op == crate::commands::FEEDBACK_OP {
        return crate::commands::feedback_op(host, &this, args);
    }
    if op == crate::data_maps::DATA_MAP_OP {
        return crate::data_maps::data_map_op(lua, host, args);
    }
    if crate::tags_lua::is_op(op) {
        return crate::tags_lua::run(lua, host, op, args);
    }
    if crate::dev_lua::is_op(op) {
        return crate::dev_lua::run(host, op, args);
    }
    if crate::attachments::cost(op).is_some() {
        return crate::attachments::run(lua, host, op, &this, args, void);
    }
    if crate::volumes::cost(op).is_some() {
        return crate::volumes::run(lua, host, op, &this, args, void);
    }
    match stub::run(lua, host, op, &this, args.clone()) {
        Some(out) => out,
        None => crate::generated::handles::run(lua, host, op, &this, args)
            .unwrap_or_else(|| Err(unknown(op))),
    }
}

#[cfg(test)]
mod stub {
    //! The H0 stub: a handle `Entity` with `position`, `heavy` and `set_velocity`, which reach the
    //! real `EntityRef` methods through the turn's host. Test-only: the handles are the generated
    //! ones, and these names are not theirs.

    use event_horizon_lua_convert::scalar::FromLuaValue;
    use mlua::{AnyUserData, Error, Lua, MultiValue, UserData, UserDataMethods, Value};
    use mod_api::{EntityRef, WorldEpoch};

    use super::{NOT_HERE, TurnHost, host_call};

    const READ: u32 = 1;
    const WRITE: u32 = 10;
    const HEAVY: u32 = 100;

    /// A handle to a world object, by the id and epoch the host gave it. A copy of two numbers.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Entity {
        pub id: u32,
        pub epoch: u32,
    }

    impl UserData for Entity {
        fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
            methods.add_method("id", |_, this, ()| Ok(this.id));
            methods.add_function(
                "position",
                |lua, (this, args): (AnyUserData, MultiValue)| {
                    host_call(lua, "position", this, args)
                },
            );
            methods.add_function("heavy", |lua, (this, args): (AnyUserData, MultiValue)| {
                host_call(lua, "heavy", this, args)
            });
            methods.add_function(
                "set_velocity",
                |lua, (this, args): (AnyUserData, MultiValue)| {
                    host_call(lua, "set_velocity", this, args)
                },
            );
        }
    }

    pub fn cost(op: &str) -> Option<u32> {
        match op {
            "position" => Some(READ),
            "heavy" => Some(HEAVY),
            "set_velocity" => Some(WRITE),
            _ => None,
        }
    }

    /// Runs one stub operation against the turn's host, or `None` for a name the stub does not
    /// have. Each operation asks for the host kind it needs, so a read-only turn refuses a write
    /// with the same error a `None` turn gives a read.
    pub fn run(
        lua: &Lua,
        host: &mut TurnHost<'_>,
        op: &str,
        this: &AnyUserData,
        args: MultiValue,
    ) -> Option<mlua::Result<Value>> {
        cost(op)?;
        let entity = match this.borrow::<Entity>() {
            Ok(entity) => *entity,
            Err(err) => return Some(Err(err)),
        };
        let handle = EntityRef::new(WorldEpoch::new(u64::from(entity.epoch)), entity.id);
        let arg = args.into_iter().next().unwrap_or(Value::Nil);
        Some(match op {
            "position" | "heavy" => {
                let Some(read) = host.read() else {
                    return Some(Err(Error::runtime(NOT_HERE)));
                };
                match EntityRef::position(handle, read) {
                    Some([x, y, z]) => {
                        let point = lua.create_table().and_then(|point| {
                            point.raw_set("x", x)?;
                            point.raw_set("y", y)?;
                            point.raw_set("z", z)?;
                            Ok(point)
                        });
                        point.map(Value::Table)
                    }
                    None => Ok(Value::Nil),
                }
            }
            "set_velocity" => {
                let Some(server) = host.server() else {
                    return Some(Err(Error::runtime(NOT_HERE)));
                };
                match vector(&arg) {
                    Ok(velocity) => Ok(Value::Boolean(handle.set_velocity(server, velocity))),
                    Err(err) => Err(err),
                }
            }
            _ => return None,
        })
    }

    /// Reads `{x, y, z}` strictly: each axis must be a finite number. The error names the argument.
    fn vector(value: &Value) -> mlua::Result<[f64; 3]> {
        let bad =
            |why: String| Error::runtime(format!("set_velocity: argument 1 (velocity) {why}"));
        let Value::Table(table) = value else {
            return Err(bad(format!(
                "must be a table {{x, y, z}}, not {}",
                value.type_name()
            )));
        };
        let axis = |name: &str| -> mlua::Result<f64> {
            let found: Value = table.get(name)?;
            f64::from_lua_value(&found).map_err(|err| bad(format!("field {name}: {err}")))
        };
        Ok([axis("x")?, axis("y")?, axis("z")?])
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    use mod_api::__private::game::{BackendMutRefOf, BackendRefOf};
    use mod_api::Compound;
    use mod_api::prelude::{
        EntitiesBackend, EntitiesBackendMut, LevelsBackend, LevelsBackendMut, LivingBackendMut,
        PlayersBackendMut,
    };
    use mod_api::{
        Backend, BackendMut, BackendMutRef, BackendRef, BlockState, ChunkRef, ClientHost,
        DimensionKey, DisplayRef, DragonRef, EntityRef, FishingHookRef, Host, ItemEntityRef,
        ItemStack, LevelRef, LivingRef, MerchantRef, MinecartRef, MobRef, PlayerRef, ProjectileRef,
        RaidRef, ServerHost, WorldEpoch,
    };

    use crate::handles::Token;

    use super::stub::Entity;
    use super::*;
    use crate::declare;
    use crate::discover::{Discovered, ENTRY, Side};
    use crate::dispatch::{Event, new_event};
    use crate::host::LuaHost;
    use crate::host::tests::{captured_with_prefix, install_capture};

    const HOOK: &str = "block_receive_game";
    const ME: Entity = Entity { id: 1, epoch: 1 };
    /// The same id with an older epoch: a stale handle, which the host does not know.
    const STRANGER: Entity = Entity { id: 1, epoch: 0 };

    /// The `Host` of a test world. Each host kind a test needs is a macro of the real traits: the
    /// generated `impl_*_areas!` give every area its defaults, and only the entity's backend is
    /// written here, as the game writes it.
    macro_rules! host_double {
        ($ty:ty $(, $skip:ident)*) => {
            impl Host for $ty {
                fn backend(&self) -> Option<BackendRef<'_>> {
                    Some(BackendRefOf::of(self))
                }
            }
            impl Backend for $ty {}
            mod_api::impl_host_areas!($ty);
            mod_api::impl_backend_areas!($ty, except(entities, levels $(, $skip)*));
            impl ServerHost for $ty {
                fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
                    Some(BackendMutRefOf::of(self))
                }
            }
            impl BackendMut for $ty {}
            mod_api::impl_server_host_areas!($ty);
            mod_api::impl_backend_mut_areas!($ty, except(entities $(, $skip)*));
            impl ClientHost for $ty {}
            mod_api::impl_client_host_areas!($ty);
        };
    }

    /// Whether `entity` is the test world's `ME`, by id and epoch.
    fn is_me(entity: EntityRef) -> bool {
        entity.id() == ME.id && entity.epoch().get() == u64::from(ME.epoch)
    }

    /// A host that knows `ME` at `at`, counts its writes and keeps the last velocity. `calls` counts
    /// every read the double answers, so a test can see that a refused call never reached it.
    struct Fake {
        at: [f64; 3],
        velocity: Option<[f64; 3]>,
        glowing: Option<bool>,
        writes: u32,
        calls: Cell<u32>,
        /// The radius (the power) of the last blast the host was asked for.
        radius: Option<f32>,
        /// The rule and value of the last `set_game_rule` the host was asked for.
        rule: Option<(String, mod_api::GameRuleValue)>,
        /// The line and level of each command the host was asked to run as `ME`.
        commands: Vec<(String, mod_api::PermissionLevel)>,
        /// The permission level the host reports for a player (pw-10 `disconnect`); `None` is an unreadable one.
        level: Option<u8>,
        /// The plain reason of each disconnect the host was asked for (pw-10).
        kicks: Vec<String>,
        /// The op (`award` or `reset`) and the recipe ids of each recipe write the host was asked for (pw-9).
        recipes: Vec<(&'static str, Vec<String>)>,
        /// The map id and bytes of each picture the host was asked to send (pw-9).
        maps: Vec<(i32, Vec<u8>)>,
        /// How many times the host was asked for a block's break speed with a tool.
        tool_calls: Cell<u32>,
        /// The count of the tool stack the last break-speed question carried (None: no tool).
        tool_count: Cell<Option<u32>>,
    }

    impl Fake {
        fn at(at: [f64; 3]) -> Fake {
            Fake {
                at,
                velocity: None,
                glowing: None,
                writes: 0,
                calls: Cell::new(0),
                radius: None,
                rule: None,
                commands: Vec::new(),
                level: Some(0),
                kicks: Vec::new(),
                recipes: Vec::new(),
                maps: Vec::new(),
                tool_calls: Cell::new(0),
                tool_count: Cell::new(None),
            }
        }

        fn counted(&self) {
            self.calls.set(self.calls.get() + 1);
        }
    }

    host_double!(Fake, levels, players, living);

    impl EntitiesBackend for Fake {
        fn entity_position(&self, entity: EntityRef) -> Option<[f64; 3]> {
            self.counted();
            is_me(entity).then_some(self.at)
        }
        fn entity_is_in_water(&self, entity: EntityRef) -> Option<bool> {
            self.counted();
            is_me(entity).then_some(true)
        }
        fn entity_passengers(&self, entity: EntityRef) -> Option<Vec<EntityRef>> {
            self.counted();
            is_me(entity).then(|| vec![me()])
        }
        fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
            self.counted();
            is_me(entity).then(level)
        }
    }

    impl LevelsBackend for Fake {
        /// `None` for every position: a block state needs the game's block registry to build.
        fn level_block_state(&self, _: LevelRef, _: [i32; 3]) -> Option<BlockState> {
            self.counted();
            None
        }
        /// Records the tool it was asked with, and answers a fixed speed.
        fn level_block_break_speed(
            &self,
            _: LevelRef,
            _: [i32; 3],
            tool: Option<&ItemStack>,
        ) -> Option<f32> {
            self.tool_calls.set(self.tool_calls.get() + 1);
            self.tool_count.set(tool.map(ItemStack::count));
            Some(0.5)
        }
    }

    /// The test world's `ME` as a handle value.
    fn me() -> EntityRef {
        EntityRef::new(WorldEpoch::new(u64::from(ME.epoch)), ME.id)
    }

    /// The test world's overworld, as a handle value.
    fn level() -> LevelRef {
        LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD)
    }

    impl LevelsBackendMut for Fake {
        fn chunk_set_forced(&mut self, _: ChunkRef, _: bool) -> bool {
            self.writes += 1;
            true
        }
        fn level_set_weather(&mut self, _: LevelRef, _: i32, _: i32, _: bool, _: bool) -> bool {
            self.writes += 1;
            true
        }
        fn level_block_tick(&mut self, _: LevelRef, _: [i32; 3]) -> bool {
            self.writes += 1;
            true
        }
        fn level_fluid_tick(&mut self, _: LevelRef, _: [i32; 3]) -> bool {
            self.writes += 1;
            true
        }
        fn level_award_experience(&mut self, _: LevelRef, _: f64, _: f64, _: f64, _: u32) -> bool {
            self.writes += 1;
            true
        }
        /// Counts the spawn as a write; the mob handle stays nil, as a kind the test world has no mob for.
        fn level_spawn_mob(
            &mut self,
            _: LevelRef,
            _: &str,
            _: [f64; 3],
            _: mod_api::SpawnReason,
        ) -> Option<EntityRef> {
            self.writes += 1;
            Some(me())
        }
        /// Counts the blast as a write and keeps its radius; the test world has no blocks or entities to hit.
        fn level_explode(
            &mut self,
            _: LevelRef,
            _: Option<EntityRef>,
            _: [f64; 3],
            radius: f32,
            _: bool,
            _: mod_api::ExplosionInteraction,
            _: mod_api::ExplosionSettings,
        ) -> Result<(), mod_api::ExplodeError> {
            self.writes += 1;
            self.radius = Some(radius);
            Ok(())
        }
        /// Counts the blast as a write, keeps its radius, and destroys each position it was given.
        fn level_explosion_destroy_blocks(
            &mut self,
            _: LevelRef,
            positions: &[[i32; 3]],
            _: Option<EntityRef>,
            _: [f64; 3],
            radius: f32,
            _: bool,
            _: mod_api::ExplosionInteraction,
        ) -> Result<u32, mod_api::ExplosionDestroyError> {
            self.writes += 1;
            self.radius = Some(radius);
            Ok(positions.len() as u32)
        }
        fn level_spawn_item(
            &mut self,
            _: LevelRef,
            _: f64,
            _: f64,
            _: f64,
            _: ItemStack,
            _: u32,
        ) -> Result<Option<EntityRef>, mod_api::StackWriteError> {
            self.writes += 1;
            Ok(None)
        }
        fn level_spawn_item_with_motion(
            &mut self,
            _: LevelRef,
            _: f64,
            _: f64,
            _: f64,
            _: ItemStack,
            _: [f64; 3],
            _: u32,
        ) -> Result<Option<EntityRef>, mod_api::StackWriteError> {
            self.writes += 1;
            Ok(None)
        }
        fn level_pop_resource(
            &mut self,
            _: LevelRef,
            _: [i32; 3],
            _: ItemStack,
        ) -> Result<Option<EntityRef>, mod_api::StackWriteError> {
            self.writes += 1;
            Ok(None)
        }
        fn level_set_game_rule(
            &mut self,
            _: LevelRef,
            rule: &str,
            value: mod_api::GameRuleValue,
        ) -> bool {
            self.writes += 1;
            self.rule = Some((rule.to_owned(), value));
            true
        }
        /// A read: the test world has no blast to resist, so every cell answers no resistance.
        fn level_explosion_resistance(
            &mut self,
            _: LevelRef,
            _: [i32; 3],
            _: Option<EntityRef>,
            _: [f64; 3],
            _: f32,
            _: bool,
            _: mod_api::ExplosionInteraction,
        ) -> Option<mod_api::ExplosionResistance> {
            Some(mod_api::ExplosionResistance::NoResistance)
        }
    }

    /// The stack writes of pw-5: counted as writes; the double keeps no items, so each takes the stack it is
    /// given and answers as the game does for a stack it can place.
    // The areas `host_double!` skips for reads are implemented here: the players read answers the level.
    impl mod_api::prelude::PlayersBackend for Fake {
        fn player_permission_level(&self, _: PlayerRef) -> Option<u8> {
            self.level
        }
    }
    impl mod_api::prelude::PlayersClientBackend for Fake {}
    impl mod_api::prelude::LivingBackend for Fake {
        /// The test world's only living entity is `ME`; any other entity is not living.
        fn entity_living(&self, entity: EntityRef) -> Option<LivingRef> {
            (entity == me()).then(|| LivingRef::new(entity))
        }
    }
    impl mod_api::prelude::LivingClientBackend for Fake {}

    impl PlayersBackendMut for Fake {
        fn player_destroy_block(&mut self, _: PlayerRef, _: [i32; 3], _: bool) -> bool {
            self.writes += 1;
            true
        }
        fn player_trigger_block_use(
            &mut self,
            _: PlayerRef,
            _: [i32; 3],
        ) -> Result<(), mod_api::TriggerCriterionError> {
            self.writes += 1;
            Ok(())
        }
        fn player_disconnect(
            &mut self,
            _: PlayerRef,
            reason: mod_api::Text,
        ) -> Result<bool, mod_api::text::TextFormError> {
            self.writes += 1;
            if let mod_api::text::TextContent::Literal(text) = reason.content {
                self.kicks.push(text);
            }
            Ok(true)
        }
        fn player_award_recipes(&mut self, _: PlayerRef, recipes: &[&str]) -> Option<i32> {
            self.writes += 1;
            self.recipes
                .push(("award", recipes.iter().map(|r| r.to_string()).collect()));
            Some(recipes.len() as i32)
        }
        fn player_reset_recipes(&mut self, _: PlayerRef, recipes: &[&str]) -> Option<i32> {
            self.writes += 1;
            self.recipes
                .push(("reset", recipes.iter().map(|r| r.to_string()).collect()));
            Some(recipes.len() as i32)
        }
        fn player_send_map(&mut self, _: PlayerRef, map_id: i32, colors: &[u8]) -> bool {
            self.writes += 1;
            self.maps.push((map_id, colors.to_vec()));
            true
        }
        fn player_open_screen(
            &mut self,
            _: PlayerRef,
            _: &str,
            _: Option<&str>,
            _: Option<Compound>,
        ) -> bool {
            self.writes += 1;
            true
        }
        fn player_update_screen(&mut self, _: PlayerRef, _: Compound) -> bool {
            self.writes += 1;
            true
        }
        fn player_close_screen(&mut self, _: PlayerRef) -> bool {
            self.writes += 1;
            true
        }
        fn player_give_stack(
            &mut self,
            _: PlayerRef,
            _: ItemStack,
        ) -> Result<(), mod_api::PlayerDataRefusal> {
            self.writes += 1;
            Ok(())
        }
        fn player_set_inventory_slot(
            &mut self,
            _: PlayerRef,
            _: u32,
            _: Option<ItemStack>,
        ) -> Result<(), mod_api::PlayerDataRefusal> {
            self.writes += 1;
            Ok(())
        }
        fn player_set_ender_chest_slot(
            &mut self,
            _: PlayerRef,
            _: u32,
            _: Option<ItemStack>,
        ) -> Result<(), mod_api::PlayerDataRefusal> {
            self.writes += 1;
            Ok(())
        }
    }

    impl LivingBackendMut for Fake {
        fn living_set_equipment(
            &mut self,
            _: LivingRef,
            _: mod_api::EquipmentSlot,
            _: Option<ItemStack>,
        ) -> Result<bool, mod_api::StackWriteError> {
            self.writes += 1;
            Ok(true)
        }
        fn living_set_hand_item(
            &mut self,
            _: LivingRef,
            _: mod_api::Hand,
            _: Option<ItemStack>,
        ) -> Result<bool, mod_api::StackWriteError> {
            self.writes += 1;
            Ok(true)
        }
    }

    impl EntitiesBackendMut for Fake {
        /// pw-10: the output form records the line and level like `entity_run_command`, and answers one feedback line.
        fn entity_run_command_with_output(
            &mut self,
            entity: EntityRef,
            line: &str,
            level: mod_api::PermissionLevel,
        ) -> mod_api::CommandResult {
            if !is_me(entity) {
                return mod_api::CommandResult::default();
            }
            self.commands.push((line.to_owned(), level));
            mod_api::CommandResult::new(true, vec![format!("ran {line}")])
        }
        /// Records the line and level as the host would run them, and answers success for `ME`.
        fn entity_run_command(
            &mut self,
            entity: EntityRef,
            line: &str,
            level: mod_api::PermissionLevel,
        ) -> bool {
            if !is_me(entity) {
                return false;
            }
            self.commands.push((line.to_owned(), level));
            true
        }
        fn entity_set_velocity(&mut self, entity: EntityRef, velocity: [f64; 3]) -> bool {
            self.writes += 1;
            if !is_me(entity) {
                return false;
            }
            self.velocity = Some(velocity);
            true
        }
        fn entity_set_glowing(&mut self, entity: EntityRef, glowing: bool) -> bool {
            self.writes += 1;
            if !is_me(entity) {
                return false;
            }
            self.glowing = Some(glowing);
            true
        }
        fn entity_leash_to(&mut self, _: EntityRef, _: EntityRef) -> bool {
            self.writes += 1;
            true
        }
    }

    /// Writes `source` as mod `id` and loads it.
    fn load(root: &Path, id: &str, source: &str) -> LuaMod {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(ENTRY), source).unwrap();
        LuaMod::load(&Discovered {
            dir,
            id: id.to_string(),
            version: "1".to_string(),
            side: Side::Both,
        })
        .unwrap()
    }

    /// The event for one fire: the handles, and `n`, a count the mod's source reads.
    fn build(n: u32) -> impl Fn(&Lua, &TurnHost<'_>) -> mlua::Result<Event> {
        move |lua: &Lua, _: &TurnHost<'_>| {
            let data = lua.create_table()?;
            data.raw_set("entity", lua.create_userdata(ME)?)?;
            data.raw_set("stranger", lua.create_userdata(STRANGER)?)?;
            data.raw_set("level", lua.create_userdata(Token(level()))?)?;
            data.raw_set("n", n)?;
            new_event(lua, data, &["cancelled", "result"])
        }
    }

    /// Fires `HOOK` with `turn` and `n`; returns how many turns committed.
    fn fire(host: &LuaHost, turn: TurnHost<'_>, n: u32) -> u32 {
        crate::host::tests::lift_handler_budget();
        let mut commits = 0;
        host.dispatch_turns(HOOK, turn, &|| false, &build(n), &mut |_, _, _| {
            commits += 1;
            true
        })
        .unwrap();
        commits
    }

    /// Runs `f` on its own thread; panics if it does not finish, so a deadlock fails the test.
    fn within_time<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(60))
            .expect("the hook call did not finish: deadlock?")
    }

    #[test]
    fn a_read_returns_the_position_as_a_table_and_a_stale_handle_nil() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_read",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local p = event.entity:position()\n\
               horizon.log(type(p) .. \" \" .. tostring(p.x) .. \" \" .. tostring(p.y) .. \" \" .. tostring(p.z))\n\
               horizon.log(tostring(event.stranger:position()))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        fire(&host, TurnHost::Read(&Fake::at([1.0, 2.0, 3.0])), 0);
        assert_eq!(host.mods()[0].log_lines(), ["table 1 2 3", "nil"]);
    }

    #[test]
    fn a_malformed_item_stack_id_is_refused_and_the_host_is_not_asked() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_stack_bad",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local ok, err = pcall(function() return event.level:block_break_speed({x = 1, y = 2, z = 3}, {id = \"Not An Id!\", count = 1}) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([0.0; 3]);
        fire(&host, TurnHost::Read(&fake), 0);
        let lines = host.mods()[0].log_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("false "), "{lines:?}");
        assert!(lines[0].contains("not a valid identifier"), "{lines:?}");
        assert_eq!(
            fake.tool_calls.get(),
            0,
            "a refused argument never reaches the host"
        );
    }

    #[test]
    fn an_optional_item_stack_with_count_zero_reaches_the_host_as_no_tool() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_stack_empty",
            "horizon.on(\"block_receive_game\", function(event)\n\
               horizon.log(tostring(event.level:block_break_speed({x = 1, y = 2, z = 3}, {id = \"minecraft:no_such_item\", count = 0})))\n\
               horizon.log(tostring(event.level:block_break_speed({x = 1, y = 2, z = 3}, nil)))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([0.0; 3]);
        fire(&host, TurnHost::Read(&fake), 0);
        assert_eq!(host.mods()[0].log_lines(), ["0.5", "0.5"]);
        assert_eq!(fake.tool_calls.get(), 2);
        assert_eq!(fake.tool_count.get(), None);
    }

    #[test]
    fn a_write_reaches_the_host_with_the_exact_vector() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_write",
            "horizon.on(\"block_receive_game\", function(event)\n\
               horizon.log(tostring(event.entity:set_velocity({x = 0.5, y = -1, z = 2})))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        fire(&host, TurnHost::Server(&mut fake), 0);
        assert_eq!(fake.velocity, Some([0.5, -1.0, 2.0]));
        assert_eq!(host.mods()[0].log_lines(), ["true"]);
    }

    /// Each turn host kind, with the handle's read and write under `pcall`: a read needs a host
    /// (a `None` turn has none), a write needs a server host.
    #[test]
    fn the_turn_host_kind_decides_what_a_handle_may_do() {
        let root = tempfile::tempdir().unwrap();
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local ok, p = pcall(function() return event.entity:position() end)\n\
               horizon.log(tostring(ok) .. \" \" .. (ok and tostring(p.x) or tostring(p)))\n\
               local wrote, w = pcall(function() return event.entity:set_velocity({x = 1, y = 1, z = 1}) end)\n\
               horizon.log(tostring(wrote) .. \" \" .. tostring(w))\n\
             end)";
        let host = LuaHost::new(vec![load(root.path(), "hc_kinds", source)]);
        let mut server = Fake::at([1.0, 0.0, 0.0]);
        let mut client = Fake::at([1.0, 0.0, 0.0]);
        let read_only = Fake::at([1.0, 0.0, 0.0]);
        let cases: [(&str, TurnHost<'_>, [&str; 2]); 5] = [
            (
                "server",
                TurnHost::Server(&mut server),
                ["true 1", "true true"],
            ),
            (
                "client",
                TurnHost::Client(&mut client),
                ["true 1", "NOT_HERE"],
            ),
            (
                "client_read",
                TurnHost::ClientRead(&read_only),
                ["true 1", "NOT_HERE"],
            ),
            ("read", TurnHost::Read(&read_only), ["true 1", "NOT_HERE"]),
            ("none", TurnHost::None, ["NOT_HERE", "NOT_HERE"]),
        ];
        for (kind, turn, [read, write]) in cases {
            fire(&host, turn, 0);
            let lines = host.mods()[0].log_lines();
            let [got_read, got_write] = [
                lines[lines.len() - 2].clone(),
                lines[lines.len() - 1].clone(),
            ];
            let want = |expect: &'static str| -> &'static str {
                match expect {
                    "NOT_HERE" => NOT_HERE,
                    "OUTSIDE" => OUTSIDE,
                    other => other,
                }
            };
            if read.starts_with("true") {
                assert_eq!(got_read, read, "{kind}: read");
            } else {
                assert!(got_read.contains(want(read)), "{kind}: read: {got_read}");
            }
            if write.starts_with("true") {
                assert_eq!(got_write, write, "{kind}: write");
            } else {
                assert!(
                    got_write.contains(want(write)),
                    "{kind}: write: {got_write}"
                );
            }
        }
        assert_eq!(server.velocity, Some([1.0, 1.0, 1.0]));
        assert_eq!(client.velocity, None);
        assert_eq!(client.writes, 0);
    }

    #[test]
    fn a_bad_vector_is_refused_naming_the_argument_and_the_host_is_not_called() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_bad_vector",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local cases = { {x = 1, y = 2}, {x = 0 / 0, y = 0, z = 0}, \"1,2,3\" }\n\
               for _, v in ipairs(cases) do\n\
                 local ok, err = pcall(function() e:set_velocity(v) end)\n\
                 horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
               end\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        fire(&host, TurnHost::Server(&mut fake), 0);
        let lines = host.mods()[0].log_lines();
        assert_eq!(lines.len(), 3, "{lines:?}");
        for line in &lines {
            assert!(line.starts_with("false "), "{line}");
            assert!(
                line.contains("set_velocity: argument 1 (velocity)"),
                "{line}"
            );
        }
        assert_eq!(fake.writes, 0);
        assert_eq!(fake.velocity, None);
    }

    #[test]
    fn a_handle_kept_from_one_fire_uses_the_host_of_the_next_fire() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_kept",
            "horizon.on(\"block_receive_game\", function(event)\n\
               if event.n == 0 then kept = event.entity end\n\
               if event.n == 1 then horizon.log(tostring(kept:position().x)) end\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        fire(&host, TurnHost::Read(&Fake::at([1.0, 0.0, 0.0])), 0);
        fire(&host, TurnHost::Read(&Fake::at([7.0, 0.0, 0.0])), 1);
        assert_eq!(host.mods()[0].log_lines(), ["7"]);
    }

    #[test]
    fn a_handle_called_between_fires_says_there_is_no_host() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_between",
            "horizon.on(\"block_receive_game\", function(event) kept = event.entity end)",
        );
        let host = LuaHost::new(vec![m]);
        fire(&host, TurnHost::Read(&Fake::at([1.0, 0.0, 0.0])), 0);
        // The chunk runs in the mod's own environment, where `kept` lives.
        let lua = host.mods()[0].lua();
        let err = lua
            .load("return kept:position()")
            .set_environment(declare::environment(&lua).unwrap())
            .eval::<Value>()
            .unwrap_err();
        assert!(err.to_string().contains(OUTSIDE), "{err}");
    }

    /// A handler that reads `n` times, split over ten handlers of 1,000 reads so each one stays
    /// inside its own time budget. The eleventh does `n` more.
    fn counted_reads(call: &str) -> String {
        let mut source = String::new();
        for _ in 0..10 {
            source.push_str(&format!(
                "horizon.on(\"block_receive_game\", function(event)\n\
                   local e = event.entity\n\
                   for i = 1, 1000 do e:{call} end\n\
                 end)\n"
            ));
        }
        source.push_str(&format!(
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               for i = 1, event.n do e:{call} end\n\
             end)\n"
        ));
        source
    }

    #[test]
    fn ten_thousand_reads_fit_the_budget_and_the_next_one_voids_the_turn() {
        let root = tempfile::tempdir().unwrap();
        let m = load(root.path(), "hc_budget", &counted_reads("position()"));
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire(&host, TurnHost::Read(&fake), 0),
            1,
            "10,000 reads are fine"
        );
        assert_eq!(
            fire(&host, TurnHost::Read(&fake), 1),
            0,
            "the 10,001st read raises and the turn is void"
        );
        assert_eq!(
            fire(&host, TurnHost::Read(&fake), 0),
            1,
            "the next fire starts at zero"
        );
    }

    #[test]
    fn a_pcall_cannot_keep_a_spent_turn_going() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_pcall",
            &format!(
                "{}\n\
                 horizon.on(\"block_receive_game\", function(event)\n\
                   local e = event.entity\n\
                   for i = 1, 5 do pcall(e.position, e) end\n\
                 end)",
                counted_reads("position()")
            ),
        );
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire(&host, TurnHost::Read(&fake), 0),
            0,
            "the spent budget makes the pcall'd reads fail, so the turn is void"
        );
    }

    #[test]
    fn a_hundred_heavy_reads_fit_and_one_hundred_and_one_raise() {
        let root = tempfile::tempdir().unwrap();
        let mut source = String::new();
        for _ in 0..10 {
            source.push_str(
                "horizon.on(\"block_receive_game\", function(event)\n\
                   local e = event.entity\n\
                   for i = 1, 10 do e:heavy() end\n\
                 end)\n",
            );
        }
        source.push_str(
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               for i = 1, event.n do e:heavy() end\n\
             end)\n",
        );
        let m = load(root.path(), "hc_heavy", &source);
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire(&host, TurnHost::Read(&fake), 0),
            1,
            "100 heavy reads fit"
        );
        assert_eq!(fire(&host, TurnHost::Read(&fake), 1), 0, "the 101st raises");
    }

    #[test]
    fn a_write_is_kept_when_a_later_error_voids_the_turn() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_keep",
            "horizon.on(\"block_receive_game\", function(event)\n\
               event.entity:set_velocity({x = 3, y = 4, z = 5})\n\
               error(\"a later failure\")\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire(&host, TurnHost::Server(&mut fake), 0),
            0,
            "the turn is void"
        );
        assert_eq!(fake.velocity, Some([3.0, 4.0, 5.0]));
    }

    #[test]
    fn a_write_in_a_read_only_hook_is_refused_and_a_read_still_works() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_readonly",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local ok, err = pcall(function() event.entity:set_velocity({x = 1, y = 1, z = 1}) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
               horizon.log(tostring(event.entity:position().x))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([9.0, 0.0, 0.0]);
        fire(&host, TurnHost::Read(&fake), 0);
        let lines = host.mods()[0].log_lines();
        assert!(lines[0].contains(NOT_HERE), "{lines:?}");
        assert_eq!(lines[1], "9");
        assert_eq!(fake.writes, 0);
    }

    /// Fires the same hook again from its handlers: a write whose vector has x = 999 fires
    /// `dispatch_turns` again with a new `Nesting` host, while `fires` is left.
    struct Nesting<'a> {
        host: &'a LuaHost,
        fires: &'a Cell<u32>,
        refused: &'a Cell<u32>,
        deepest: &'a Cell<u32>,
    }

    impl LevelsBackend for Nesting<'_> {
        fn level_block_state(&self, _: LevelRef, _: [i32; 3]) -> Option<BlockState> {
            None
        }
    }

    host_double!(Nesting<'_>);

    impl EntitiesBackend for Nesting<'_> {
        fn entity_position(&self, _: EntityRef) -> Option<[f64; 3]> {
            None
        }
    }

    impl EntitiesBackendMut for Nesting<'_> {
        fn entity_set_velocity(&mut self, _: EntityRef, velocity: [f64; 3]) -> bool {
            if velocity[0] != 999.0 || self.fires.get() == 0 {
                return true;
            }
            self.fires.set(self.fires.get() - 1);
            self.deepest
                .set(self.deepest.get().max(DEPTH.with(Cell::get)));
            let mut next = Nesting {
                host: self.host,
                fires: self.fires,
                refused: self.refused,
                deepest: self.deepest,
            };
            match self.host.dispatch_turns(
                HOOK,
                TurnHost::Server(&mut next),
                &|| false,
                &build(0),
                &mut |_, _, _| true,
            ) {
                Ok(()) => true,
                Err(_) => {
                    self.refused.set(self.refused.get() + 1);
                    false
                }
            }
        }
    }

    const NESTING_A: &str = "horizon.on(\"block_receive_game\", function(event)\n\
           event.entity:set_velocity({x = 999, y = 0, z = 0})\n\
         end)\n\
         horizon.on(\"block_receive_game\", function(event) horizon.log(\"a again\") end)";
    const NESTING_B: &str = "horizon.on(\"block_receive_game\", function(event)\n\
           horizon.log(\"b ran\")\n\
           event.entity:set_velocity({x = 999, y = 0, z = 0})\n\
         end)";

    #[test]
    fn a_hook_fired_from_inside_a_turn_skips_the_open_mod_once_and_nothing_deadlocks() {
        let (commits, a, b, a_skips, b_skips) = within_time(|| {
            install_capture();
            let root = tempfile::tempdir().unwrap();
            let host = LuaHost::new(vec![
                load(root.path(), "hc_reentry_a", NESTING_A),
                load(root.path(), "hc_reentry_b", NESTING_B),
            ]);
            let (fires, refused, deepest) = (Cell::new(2), Cell::new(0), Cell::new(0));
            let mut turn = Nesting {
                host: &host,
                fires: &fires,
                refused: &refused,
                deepest: &deepest,
            };
            let commits = fire(&host, TurnHost::Server(&mut turn), 0);
            let a_skips = captured_with_prefix("hc_reentry_a: block_receive_game: skipped").len();
            let b_skips = captured_with_prefix("hc_reentry_b: block_receive_game: skipped").len();
            (
                commits,
                host.mods()[0].log_lines(),
                host.mods()[1].log_lines(),
                a_skips,
                b_skips,
            )
        });
        assert_eq!(commits, 2, "both mods' top-level turns committed");
        assert_eq!(a, ["a again"]);
        assert_eq!(b, ["b ran", "b ran"]);
        assert_eq!(a_skips, 1, "one skip line for mod a in this tick");
        assert_eq!(b_skips, 1, "one skip line for mod b in this tick");
    }

    #[test]
    fn a_nesting_deeper_than_the_limit_is_refused_to_the_caller() {
        let (refused, deepest) = within_time(|| {
            let root = tempfile::tempdir().unwrap();
            let mods = (0..10)
                .map(|i| {
                    load(
                        root.path(),
                        &format!("hc_depth_{i}"),
                        "horizon.on(\"block_receive_game\", function(event)\n\
                           local ok, err = pcall(function() event.entity:set_velocity({x = 999, y = 0, z = 0}) end)\n\
                           if not ok then horizon.log(tostring(err)) end\n\
                         end)",
                    )
                })
                .collect();
            let host = LuaHost::new(mods);
            let (fires, refused, deepest) = (Cell::new(100), Cell::new(0), Cell::new(0));
            let mut turn = Nesting {
                host: &host,
                fires: &fires,
                refused: &refused,
                deepest: &deepest,
            };
            fire(&host, TurnHost::Server(&mut turn), 0);
            (refused.get(), deepest.get())
        });
        assert!(refused >= 1, "a call past the depth limit is refused");
        assert_eq!(deepest, MAX_DEPTH, "the deepest call is the limit");
    }

    #[test]
    fn the_handle_is_locked_and_cannot_be_built_or_extended_from_lua() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_sandbox",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               horizon.log(tostring(getmetatable(e)))\n\
               horizon.log(tostring(e.foo))\n\
               horizon.log(tostring(Entity))\n\
               horizon.log(tostring(pcall(function() e.foo = 1 end)))\n\
               horizon.log(tostring(pcall(function() e.position = nil end)))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        fire(&host, TurnHost::Read(&Fake::at([0.0; 3])), 0);
        assert_eq!(
            host.mods()[0].log_lines(),
            ["false", "nil", "nil", "false", "false"]
        );
    }

    /// The event of a mod that holds real handles: `entity` (`ME`), `level`, `stranger` (a stale
    /// handle) and `n`.
    fn build_real(n: u32) -> impl Fn(&Lua, &TurnHost<'_>) -> mlua::Result<Event> {
        move |lua: &Lua, _: &TurnHost<'_>| {
            let data = lua.create_table()?;
            data.raw_set("entity", lua.create_userdata(Token(me()))?)?;
            data.raw_set("level", lua.create_userdata(Token(level()))?)?;
            data.raw_set(
                "stranger",
                lua.create_userdata(Token(EntityRef::new(WorldEpoch::new(0), ME.id)))?,
            )?;
            data.raw_set("n", n)?;
            new_event(lua, data, &["cancelled", "result"])
        }
    }

    /// Fires `HOOK` with real handles and `turn`; returns how many turns committed.
    fn fire_real(host: &LuaHost, turn: TurnHost<'_>, n: u32) -> u32 {
        crate::host::tests::lift_handler_budget();
        let mut commits = 0;
        host.dispatch_turns(HOOK, turn, &|| false, &build_real(n), &mut |_, _, _| {
            commits += 1;
            true
        })
        .unwrap();
        commits
    }

    /// A one-hook mod with `body` as its handler, loaded under a fresh folder.
    fn one_handler(body: &str) -> LuaMod {
        let root = tempfile::tempdir().unwrap();
        let source = format!("horizon.on(\"block_receive_game\", function(event)\n{body}\nend)");
        load(root.path(), "hc_gen", &source)
    }

    #[test]
    fn a_generated_read_returns_its_values_and_a_stale_handle_is_nil() {
        let host = LuaHost::new(vec![one_handler(
            "local p = event.entity:position()\n\
             horizon.log(tostring(p.x == 1 and p.y == 2 and p.z == 3))\n\
             horizon.log(tostring(event.entity:is_in_water()))\n\
             horizon.log(tostring(event.stranger:position()))",
        )]);
        fire_real(&host, TurnHost::Read(&Fake::at([1.0, 2.0, 3.0])), 0);
        assert_eq!(host.mods()[0].log_lines(), ["true", "true", "nil"]);
    }

    #[test]
    fn a_list_of_handles_is_a_table_of_usable_userdata_and_a_level_has_its_methods() {
        let host = LuaHost::new(vec![one_handler(
            "local p = event.entity:passengers()\n\
             horizon.log(tostring(#p) .. \" \" .. tostring(p[1]:is_in_water()))\n\
             local lv = event.entity:level()\n\
             horizon.log(tostring(lv:block_state({x = 1, y = 2, z = 3})) .. \" \" .. tostring(lv))\n\
             horizon.log(tostring(event.entity) .. \" \" .. tostring(event.entity == event.entity))",
        )]);
        fire_real(&host, TurnHost::Read(&Fake::at([1.0, 2.0, 3.0])), 0);
        assert_eq!(
            host.mods()[0].log_lines(),
            ["1 true", "nil LevelRef", "EntityRef(1) true"]
        );
    }

    #[test]
    fn a_bad_position_raises_before_the_host_is_called() {
        let host = LuaHost::new(vec![one_handler(
            "local bad = {\n\
               function() return event.level:block_state({x = 1, y = 2}) end,\n\
               function() return event.level:block_state({x = \"a\", y = 2, z = 3}) end,\n\
               function() return event.level:block_state({x = 0 / 0, y = 2, z = 3}) end,\n\
             }\n\
             for _, f in ipairs(bad) do\n\
               local ok, err = pcall(f)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end",
        )]);
        let fake = Fake::at([1.0, 2.0, 3.0]);
        fire_real(&host, TurnHost::Read(&fake), 0);
        let lines = host.mods()[0].log_lines();
        assert_eq!(lines.len(), 3);
        for line in &lines {
            assert!(
                line.starts_with("false ") && line.contains("LevelRef::block_state: argument 1"),
                "{line}"
            );
        }
        assert_eq!(fake.calls.get(), 0, "the host was not called");
    }

    #[test]
    fn a_handle_of_the_wrong_family_raises_and_the_host_is_not_called() {
        let host = LuaHost::new(vec![one_handler(
            "local ok, err = pcall(function()\n\
               return event.entity:is_passenger_of_same_vehicle(event.level)\n\
             end)\n\
             horizon.log(tostring(ok) .. \" \" .. tostring(err))",
        )]);
        let fake = Fake::at([1.0, 2.0, 3.0]);
        fire_real(&host, TurnHost::Read(&fake), 0);
        let line = &host.mods()[0].log_lines()[0];
        assert!(
            line.starts_with("false ")
                && line.contains(
                    "EntityRef::is_passenger_of_same_vehicle: argument 1: must be a EntityRef"
                ),
            "{line}"
        );
        assert_eq!(fake.calls.get(), 0);
    }

    #[test]
    fn a_read_spends_one_unit_so_ten_thousand_fit_and_the_next_voids_the_turn() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![load(
            root.path(),
            "hc_gen_read",
            &counted_reads("position()"),
        )]);
        let fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire_real(&host, TurnHost::Read(&fake), 0),
            1,
            "10,000 reads fit"
        );
        assert_eq!(
            fire_real(&host, TurnHost::Read(&fake), 1),
            0,
            "the 10,001st voids"
        );
    }

    #[test]
    fn a_heavy_method_spends_one_hundred_units_so_one_hundred_fit_and_the_next_voids() {
        let host = LuaHost::new(vec![one_handler(
            "local e = event.entity\nfor i = 1, event.n do e:passengers() end",
        )]);
        let fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire_real(&host, TurnHost::Read(&fake), 100),
            1,
            "100 x 100 = 10,000 fit"
        );
        assert_eq!(
            fire_real(&host, TurnHost::Read(&fake), 101),
            0,
            "the 101st voids"
        );
    }

    #[test]
    fn a_generated_handle_called_outside_a_hook_says_there_is_no_host() {
        let host = LuaHost::new(vec![one_handler("kept = event.entity")]);
        fire_real(&host, TurnHost::Read(&Fake::at([1.0, 2.0, 3.0])), 0);
        let lua = host.mods()[0].lua();
        let err = lua
            .load("return kept:position()")
            .set_environment(declare::environment(&lua).unwrap())
            .eval::<Value>()
            .unwrap_err();
        assert!(err.to_string().contains(OUTSIDE), "{err}");
    }

    #[test]
    fn a_none_turn_says_the_operation_is_not_available_in_this_hook() {
        let host = LuaHost::new(vec![one_handler(
            "local ok, err = pcall(function() return event.entity:is_in_water() end)\n\
             horizon.log(tostring(ok) .. \" \" .. tostring(err))",
        )]);
        fire_real(&host, TurnHost::None, 0);
        let line = &host.mods()[0].log_lines()[0];
        assert!(
            line.starts_with("false ") && line.contains(NOT_HERE),
            "{line}"
        );
    }

    /// The event of a mod that holds one handle of each new family (H1c): the entity families made
    /// from `ME`, a chunk and a raid of the test level, and `entity` (`ME`) and `level`.
    fn build_families() -> impl Fn(&Lua, &TurnHost<'_>) -> mlua::Result<Event> {
        move |lua: &Lua, _: &TurnHost<'_>| {
            let data = lua.create_table()?;
            data.raw_set("entity", lua.create_userdata(Token(me()))?)?;
            data.raw_set("level", lua.create_userdata(Token(level()))?)?;
            data.raw_set("living", lua.create_userdata(Token(LivingRef::new(me())))?)?;
            data.raw_set("mob", lua.create_userdata(Token(MobRef::new(me())))?)?;
            data.raw_set("dragon", lua.create_userdata(Token(DragonRef::new(me())))?)?;
            data.raw_set(
                "display",
                lua.create_userdata(Token(DisplayRef::new(me())))?,
            )?;
            data.raw_set(
                "minecart",
                lua.create_userdata(Token(MinecartRef::new(me())))?,
            )?;
            data.raw_set(
                "merchant",
                lua.create_userdata(Token(MerchantRef::new(me())))?,
            )?;
            data.raw_set(
                "item",
                lua.create_userdata(Token(ItemEntityRef::new(me())))?,
            )?;
            data.raw_set(
                "projectile",
                lua.create_userdata(Token(ProjectileRef::new(me())))?,
            )?;
            data.raw_set(
                "hook",
                lua.create_userdata(Token(FishingHookRef::new(me())))?,
            )?;
            data.raw_set(
                "chunk",
                lua.create_userdata(Token(ChunkRef::new(level(), [3, -4])))?,
            )?;
            data.raw_set(
                "raid",
                lua.create_userdata(Token(RaidRef::new(level(), 9)))?,
            )?;
            new_event(lua, data, &["cancelled", "result"])
        }
    }

    /// Fires `HOOK` with the handles of [`build_families`] and `turn`.
    fn fire_families(host: &LuaHost, turn: TurnHost<'_>) -> u32 {
        crate::host::tests::lift_handler_budget();
        let mut commits = 0;
        host.dispatch_turns(HOOK, turn, &|| false, &build_families(), &mut |_, _, _| {
            commits += 1;
            true
        })
        .unwrap();
        commits
    }

    #[test]
    fn each_entity_family_reaches_its_entity_and_the_entity_answers() {
        let host = LuaHost::new(vec![one_handler(
            "for _, name in ipairs({\"living\", \"mob\", \"dragon\", \"display\", \"minecart\",\n\
               \"merchant\", \"item\", \"projectile\", \"hook\"}) do\n\
               horizon.log(name .. \" \" .. tostring(event[name]:entity():is_in_water()))\n\
             end",
        )]);
        let fake = Fake::at([0.0; 3]);
        fire_families(&host, TurnHost::Read(&fake));
        let lines = host.mods()[0].log_lines();
        assert_eq!(lines.len(), 9, "{lines:?}");
        for line in &lines {
            assert!(line.ends_with(" true"), "{line}");
        }
    }

    #[test]
    fn a_handle_returned_across_families_keeps_its_methods() {
        let host = LuaHost::new(vec![one_handler(
            "local living = event.dragon:mob():living()\n\
             horizon.log(tostring(living))\n\
             local p = living:entity():position()\n\
             horizon.log(tostring(p.x) .. \" \" .. tostring(p.y) .. \" \" .. tostring(p.z))",
        )]);
        let fake = Fake::at([1.0, 2.0, 3.0]);
        fire_families(&host, TurnHost::Read(&fake));
        assert_eq!(host.mods()[0].log_lines(), ["LivingRef(1)", "1 2 3"]);
    }

    #[test]
    fn a_new_family_read_that_needs_no_host_returns_its_value() {
        let host = LuaHost::new(vec![one_handler(
            "local pos = event.chunk:pos()\n\
             horizon.log(tostring(pos.x) .. \" \" .. tostring(pos.y))\n\
             horizon.log(tostring(event.raid:id()))",
        )]);
        let fake = Fake::at([0.0; 3]);
        fire_families(&host, TurnHost::Read(&fake));
        assert_eq!(host.mods()[0].log_lines(), ["3 -4", "9"]);
    }

    #[test]
    fn a_handle_of_a_new_family_passed_where_another_is_wanted_is_refused_and_the_host_is_not_called()
     {
        let host = LuaHost::new(vec![one_handler(
            "local ok, err = pcall(function()\n\
               return event.entity:dismount_location(event.entity)\n\
             end)\n\
             horizon.log(tostring(ok) .. \" \" .. tostring(err))",
        )]);
        let fake = Fake::at([1.0, 2.0, 3.0]);
        fire_families(&host, TurnHost::Read(&fake));
        let line = &host.mods()[0].log_lines()[0];
        assert!(
            line.starts_with("false ")
                && line.contains("EntityRef::dismount_location: argument 1: must be a LivingRef"),
            "{line}"
        );
        assert_eq!(fake.calls.get(), 0, "the host was not called");
    }

    #[test]
    fn a_bool_write_reaches_the_double_with_its_converted_argument() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_glow",
            "horizon.on(\"block_receive_game\", function(event)\n\
               horizon.log(tostring(event.entity:set_glowing(true)))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        fire_real(&host, TurnHost::Server(&mut fake), 0);
        assert_eq!(fake.glowing, Some(true));
        assert_eq!(host.mods()[0].log_lines(), ["true"]);
    }

    #[test]
    fn a_bad_argument_to_a_write_raises_and_the_host_is_not_called() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_bad_write",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local ok, err = pcall(function() e:leash_to(event.level) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
               ok, err = pcall(function() e:set_glowing(\"yes\") end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        fire_real(&host, TurnHost::Server(&mut fake), 0);
        let lines = host.mods()[0].log_lines();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].starts_with("false ")
                && lines[0].contains("leash_to: argument 1: must be a EntityRef"),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].starts_with("false ") && lines[1].contains("set_glowing: argument 1"),
            "{}",
            lines[1]
        );
        assert_eq!(fake.writes, 0);
        assert_eq!(fake.glowing, None);
    }

    #[test]
    fn a_write_on_a_turn_without_a_server_host_is_refused_before_its_arguments() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_nohost_write",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local ok, err = pcall(function() event.entity:set_glowing(\"not a bool\") end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let read = Fake::at([0.0; 3]);
        let mut client = Fake::at([0.0; 3]);
        let turns: [TurnHost<'_>; 4] = [
            TurnHost::Read(&read),
            TurnHost::ClientRead(&read),
            TurnHost::Client(&mut client),
            TurnHost::None,
        ];
        for turn in turns {
            fire_real(&host, turn, 0);
            let line = host.mods().last().unwrap().log_lines().pop().unwrap();
            assert!(
                line.starts_with("false ") && line.contains(NOT_HERE),
                "{line}"
            );
            assert!(!line.contains("argument 1"), "{line}");
        }
        assert_eq!(read.writes, 0);
        assert_eq!(client.writes, 0);
    }

    #[test]
    fn a_thousand_writes_fit_the_budget_and_the_next_one_voids_the_turn() {
        let root = tempfile::tempdir().unwrap();
        // Ten handlers of 100 writes (1,000 writes, 10,000 units), then one more that writes `n`.
        let mut source = String::new();
        for _ in 0..10 {
            source.push_str(
                "horizon.on(\"block_receive_game\", function(event)\n\
                   local e = event.entity\n\
                   for i = 1, 100 do e:set_glowing(true) end\n\
                 end)\n",
            );
        }
        source.push_str(
            "horizon.on(\"block_receive_game\", function(event)\n\
               for i = 1, event.n do event.entity:set_glowing(true) end\n\
             end)",
        );
        let m = load(root.path(), "hc_wbudget", &source);
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire_real(&host, TurnHost::Server(&mut fake), 0),
            1,
            "1,000 writes are 10,000 units"
        );
        assert_eq!(fake.writes, 1000);
        assert_eq!(
            fire_real(&host, TurnHost::Server(&mut fake), 1),
            0,
            "the 1,001st write raises and the turn is void"
        );
    }

    #[test]
    fn reads_and_writes_share_one_budget() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_mixed",
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               for i = 1, 500 do e:position() end\n\
               for i = 1, 950 do e:set_glowing(true) end\n\
             end)\n\
             horizon.on(\"block_receive_game\", function(event)\n\
               for i = 1, event.n do event.entity:position() end\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire_real(&host, TurnHost::Server(&mut fake), 0),
            1,
            "500 reads and 950 writes are exactly 10,000 units"
        );
        assert_eq!(
            fire_real(&host, TurnHost::Server(&mut fake), 1),
            0,
            "one more read past the budget voids the turn"
        );
    }
    /// The generated `Hooks` method of `entity_struck_by_lightning`, a server hook with two
    /// `EntityRef` inputs, fired with `fake` as its server host. `entity` and `bolt` are `ME`.
    fn strike(host: &LuaHost, fake: &mut Fake) {
        use mod_api::Hooks;
        let mut event = mod_api::EntityStruckByLightningEvent {
            entity: me(),
            bolt: me(),
            cancelled: false,
        };
        let _ = host.entity_struck_by_lightning(fake, &mut event);
    }

    /// A level with nothing to answer: `living_knockback` only passes it on.
    struct NoLevel;
    impl mod_api::LevelHost for NoLevel {}
    impl mod_api::LevelRandomHost for NoLevel {}

    /// Fires `living_knockback` for a melee push of 0.4 on entity 7 from attacker 9, with the
    /// output `cancelled` given as `cancelled`. Returns the flow and the event's `cancelled`.
    fn knock(host: &LuaHost, cancelled: bool) -> (mod_api::Flow, bool) {
        use mod_api::Hooks;
        let source = mod_api::HurtSource {
            damage_type: "generic",
            causing: 9,
            direct: 9,
            position: None,
        };
        let mut event = mod_api::LivingKnockbackEvent {
            entity: 7,
            kind: "hit",
            source: &source,
            attacker: 9,
            attacker_main: None,
            attacker_off: None,
            entry: mod_api::KnockbackEntry::Short,
            strength: 0.4,
            x: 0.25,
            z: -0.5,
            cancelled,
        };
        let flow = host.living_knockback(&mut NoLevel, &mut event);
        (flow, event.cancelled)
    }

    #[test]
    fn living_knockback_hands_its_fields_to_the_handler_and_takes_its_cancel_answer() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_knockback_answer",
            "horizon.on(\"living_knockback\", function(event)\n\
               horizon.log(event.entity .. \" \" .. event.attacker .. \" \" .. event.kind .. \" \" \
                 .. event.entry .. \" \" .. event.source.damage_type .. \" \" .. event.strength \
                 .. \" \" .. event.x .. \" \" .. event.z)\n\
               event.cancelled = true\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let (flow, cancelled) = knock(&host, false);
        assert_eq!(
            host.mods()[0].log_lines(),
            ["7 9 hit short generic 0.4 0.25 -0.5"]
        );
        assert!(cancelled && matches!(flow, mod_api::Flow::Cancel));
    }

    #[test]
    fn a_living_knockback_handler_error_voids_the_turn_and_its_cancel_is_not_kept() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_knockback_void",
            "horizon.on(\"living_knockback\", function(event)\n\
               event.cancelled = true\n\
               error(\"a later failure\")\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let (flow, cancelled) = knock(&host, false);
        assert!(!cancelled && matches!(flow, mod_api::Flow::Continue));
    }

    #[test]
    fn a_bad_living_knockback_cancel_is_refused_and_the_previous_value_kept() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_knockback_bad",
            "horizon.on(\"living_knockback\", function(event)\n\
               event.cancelled = \"yes\"\n\
               horizon.log(\"ran to the end\")\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let (flow, cancelled) = knock(&host, false);
        assert_eq!(host.mods()[0].log_lines(), ["ran to the end"]);
        assert!(!cancelled && matches!(flow, mod_api::Flow::Continue));
    }

    #[test]
    fn a_carried_entity_handle_is_usable_in_a_server_turn() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_carried",
            "horizon.on(\"entity_struck_by_lightning\", function(event)\n\
               horizon.log(tostring(event.entity:position().x))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        strike(&host, &mut Fake::at([1.0, 2.0, 3.0]));
        assert_eq!(host.mods()[0].log_lines(), ["1"]);
    }

    #[test]
    fn a_carried_handle_kept_in_a_global_uses_the_next_fires_host_and_none_outside_a_turn() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_carried_kept",
            "horizon.on(\"entity_struck_by_lightning\", function(event)\n\
               if kept == nil then kept = event.entity\n\
               else horizon.log(tostring(kept:position().x)) end\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        strike(&host, &mut Fake::at([1.0, 0.0, 0.0]));
        strike(&host, &mut Fake::at([7.0, 0.0, 0.0]));
        assert_eq!(host.mods()[0].log_lines(), ["7"]);
        let lua = host.mods()[0].lua();
        let err = lua
            .load("return kept:position()")
            .set_environment(declare::environment(&lua).unwrap())
            .eval::<Value>()
            .unwrap_err();
        assert!(err.to_string().contains(OUTSIDE), "{err}");
    }

    #[test]
    fn a_carried_option_handle_is_nil_for_none_and_a_userdata_for_some() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_carried_option",
            "horizon.on(\"living_visibility\", function(event)\n\
               horizon.log(tostring(event.looking == nil))\n\
               if event.looking ~= nil then horizon.log(tostring(event.looking:position().x)) end\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let fake = Fake::at([1.0, 2.0, 3.0]);
        let mut none = mod_api::LivingVisibilityEvent {
            entity: LivingRef::new(me()),
            looking: None,
            visibility: 0.5,
        };
        mod_api::Hooks::living_visibility(&host, &fake, &mut none);
        let mut some = mod_api::LivingVisibilityEvent {
            looking: Some(me()),
            ..none
        };
        mod_api::Hooks::living_visibility(&host, &fake, &mut some);
        assert_eq!(host.mods()[0].log_lines(), ["true", "false", "1"]);
    }

    #[test]
    fn a_carried_handle_cannot_be_written_back() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_carried_write",
            "horizon.on(\"entity_struck_by_lightning\", function(event)\n\
               local ok, err = pcall(function() event.entity = 1 end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        strike(&host, &mut Fake::at([1.0, 2.0, 3.0]));
        let line = &host.mods()[0].log_lines()[0];
        assert!(
            line.starts_with("false ") && line.contains("event.entity is read-only"),
            "{line}"
        );
    }

    #[test]
    fn the_coverage_file_lists_every_hook_and_keeps_the_handle_outputs_skipped() {
        let coverage = include_str!("generated/hooks_coverage.txt");
        let lines: Vec<&str> = coverage
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .filter(|line| {
                !line.starts_with("block_part.")
                    && !line.starts_with("item_part.")
                    && !line.starts_with("block_entity_part.")
                    && !line.starts_with("fluid_part.")
                    && !line.starts_with("entity_part.")
                    && !line.starts_with("menu_part.")
            })
            .collect();
        assert_eq!(lines.len(), 830);
        // The BlockPart methods: one line each, emitted or with its reason.
        let parts: Vec<&str> = coverage
            .lines()
            .filter(|line| line.starts_with("block_part."))
            .collect();
        assert_eq!(parts.len(), 84);
        assert_eq!(
            parts
                .iter()
                .filter(|line| line.ends_with(" emitted"))
                .count(),
            27
        );
        assert!(parts.contains(&"block_part.can_survive emitted"));
        assert!(parts.contains(&"block_part.piston_push_reaction emitted"));
        assert!(parts.contains(&"block_part.use_without_item emitted"));
        assert!(parts.contains(&"block_part.on_block_state_change emitted"));
        assert!(parts.contains(&"block_part.friction skipped: hot path (needs measurement)"));
        assert!(
            parts.contains(
                &"block_part.block_render_visibility skipped: hot path (needs measurement)"
            )
        );
        assert!(parts.contains(&"block_part.rotate skipped: worldgen worker"));
        // The ItemPart methods: 41 lines, 19 emitted; the nine hot ones and a block-only type skipped.
        let items: Vec<&str> = coverage
            .lines()
            .filter(|line| line.starts_with("item_part."))
            .collect();
        assert_eq!(items.len(), 41);
        assert_eq!(
            items
                .iter()
                .filter(|line| line.ends_with(" emitted"))
                .count(),
            19
        );
        assert!(items.contains(&"item_part.use_item emitted"));
        assert!(items.contains(&"item_part.use_on emitted"));
        assert!(items.contains(&"item_part.tooltip skipped: hot path (needs measurement)"));
        assert_eq!(
            items
                .iter()
                .filter(|line| line.ends_with("hot path (needs measurement)"))
                .count(),
            9
        );
        // The BlockEntityPart methods: 22 lines, 6 emitted; the nine hot ones, the two NBT ones and the
        // attachment one skipped.
        let block_entities: Vec<&str> = coverage
            .lines()
            .filter(|line| line.starts_with("block_entity_part."))
            .collect();
        assert_eq!(block_entities.len(), 22);
        assert_eq!(
            block_entities
                .iter()
                .filter(|line| line.ends_with(" emitted"))
                .count(),
            6
        );
        assert!(block_entities.contains(&"block_entity_part.on_chunk_unloaded emitted"));
        assert!(block_entities.contains(&"block_entity_part.block_entity_on_load emitted"));
        assert!(block_entities.contains(&"block_entity_part.screen_click emitted"));
        assert!(block_entities.contains(&"block_entity_part.block_entity_data_received emitted"));
        assert!(block_entities.contains(
            &"block_entity_part.block_entity_tick skipped: hot path (needs measurement)"
        ));
        assert!(
            block_entities.contains(
                &"block_entity_part.block_entity skipped: NBT output (Compound is denied)"
            )
        );
        assert_eq!(
            block_entities
                .iter()
                .filter(|line| line.ends_with("hot path (needs measurement)"))
                .count(),
            9
        );
        // The FluidPart methods: one line, the fluid_rules answer, bound.
        let fluids: Vec<&str> = coverage
            .lines()
            .filter(|line| line.starts_with("fluid_part."))
            .collect();
        assert_eq!(fluids, ["fluid_part.fluid_rules emitted"]);
        // The EntityPart methods: the three plain methods are bound; the mob's methods are not.
        let entities: Vec<&str> = coverage
            .lines()
            .filter(|line| line.starts_with("entity_part."))
            .collect();
        assert_eq!(
            entities,
            [
                "entity_part.general_entity_tick skipped: per-mob object, per-tick turn: needs measurement",
                "entity_part.is_shearable emitted",
                "entity_part.on_sheared emitted",
                "entity_part.register_behaviors skipped: declared in the entity part's behaviors table (not a handler)",
                "entity_part.register_goals skipped: declared in the entity part's goals table (not a handler)",
                "entity_part.spawn_cluster_size emitted",
            ]
        );
        let emitted = lines
            .iter()
            .filter(|line| line.ends_with(" emitted"))
            .count();
        assert_eq!(emitted, crate::generated::hooks::EMITTED.len());
        assert!(coverage.contains("# hooks: 830, emitted: 454, skipped: 376\n"));
        assert!(lines.contains(&"loot_function emitted"));
        assert!(lines.contains(&"loot_condition emitted"));
        assert!(lines.contains(&"player_command emitted"));
        assert!(lines.contains(&"right_click_block emitted"));
        // The declaration hooks are answered from the records, and no mod can subscribe to them.
        assert!(lines.contains(&"blocks emitted (host records)"));
        assert!(lines.contains(&"items emitted (host records)"));
        assert!(lines.contains(&"register_client_commands emitted (host records)"));
        assert!(lines.contains(&"data_map_types emitted (host records)"));
        assert!(lines.contains(&"data_pack_files emitted (host records)"));
        assert!(lines.contains(&"register_commands emitted (host records)"));
        assert!(lines.contains(&"register_configs emitted (host records)"));
        assert!(!crate::generated::hooks::EMITTED.contains(&"register_configs"));
        assert!(!crate::generated::hooks::EMITTED.contains(&"blocks"));
        assert!(lines.contains(&"explosion_detonate skipped: handle output"));
        assert!(lines.contains(&"chunk_sent emitted"));
        assert!(lines.contains(&"play_sound_source emitted"));
        assert!(lines.contains(
            &"block_drops skipped: handle input: host `&dyn LevelHost` is not carried by a turn"
        ));
    }

    /// A host whose entity position panics for its first `panics` reads, then answers `ME` at
    /// (1, 2, 3). The panic is the message an unprovided method raises (`unimplemented!`), or the
    /// given one.
    struct Panicky {
        panics: Cell<u32>,
        message: String,
        /// How many panics this double has raised.
        raised: Cell<u32>,
    }

    impl Panicky {
        fn new(panics: u32, message: &str) -> Panicky {
            Panicky {
                panics: Cell::new(panics),
                message: message.to_owned(),
                raised: Cell::new(0),
            }
        }
    }

    host_double!(Panicky);

    impl LevelsBackend for Panicky {}
    impl EntitiesBackendMut for Panicky {}

    impl EntitiesBackend for Panicky {
        fn entity_position(&self, entity: EntityRef) -> Option<[f64; 3]> {
            if self.panics.get() > 0 {
                self.panics.set(self.panics.get() - 1);
                self.raised.set(self.raised.get() + 1);
                panic!("{}", self.message);
            }
            is_me(entity).then_some([1.0, 2.0, 3.0])
        }
    }

    /// `not implemented`, as a host raises for a method it does not provide.
    const UNPROVIDED: &str = "not implemented: Host::entity_position";

    /// A mod that reads its entity's position, then logs `after` (its handler's last line).
    fn reader(root: &Path, id: &str) -> LuaMod {
        load(
            root,
            id,
            "horizon.on(\"block_receive_game\", function(event)\n\
               local p = event.entity:position()\n\
               horizon.log(\"read \" .. p.x)\n\
             end)",
        )
    }

    /// The scope's state after a turn: no turn open on this thread, no hook call open, and no
    /// scoped function left in the mod's registry.
    fn assert_released(m: &LuaMod) {
        assert!(!m.turn().held_here(), "{} still holds its turn", m.id());
        assert_eq!(DEPTH.with(Cell::get), 0, "a hook call is still open");
        let slot: Value = m.lua().named_registry_value(SLOT).unwrap();
        assert!(
            matches!(slot, Value::Nil),
            "{} kept its scoped function",
            m.id()
        );
    }

    #[test]
    fn a_panicking_host_read_voids_the_turn_and_the_other_mod_still_runs() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            reader(root.path(), "hc_panic_a"),
            load(
                root.path(),
                "hc_panic_a_other",
                "horizon.on(\"block_receive_game\", function() horizon.log(\"other ran\") end)",
            ),
        ]);
        let panicky = Panicky::new(1, UNPROVIDED);
        let first = fire(&host, TurnHost::Read(&panicky), 0);
        assert_eq!(first, 1, "only the other mod's turn commits");
        assert!(
            host.mods()[0].log_lines().is_empty(),
            "the handler's line ran"
        );
        assert_eq!(host.mods()[1].log_lines(), ["other ran"]);
        assert_eq!(
            captured_with_prefix("hc_panic_a: block_receive_game: the game's host panicked"),
            [format!(
                "hc_panic_a: block_receive_game: the game's host panicked: {UNPROVIDED} \
                 (this host does not provide the method named in the message) (this mod no longer receives this hook)"
            )]
        );
        assert_released(&host.mods()[0]);
        // Quarantined for this hook: the next call is not delivered to the mod, and the other mod's
        // turn still commits.
        let second = fire(&host, TurnHost::Read(&panicky), 0);
        assert_eq!(second, 1);
        assert!(host.mods()[0].log_lines().is_empty());
        assert_eq!(panicky.raised.get(), 1);
        assert_released(&host.mods()[0]);
    }

    #[test]
    fn a_panic_in_the_event_build_skips_the_mod_and_the_others_run() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            reader(root.path(), "hc_build_b"),
            load(
                root.path(),
                "hc_build_b_other",
                "horizon.on(\"block_receive_game\", function() horizon.log(\"other ran\") end)",
            ),
        ]);
        let calls = Cell::new(0);
        let build = |lua: &Lua, _: &TurnHost<'_>| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                panic!("the build broke");
            }
            let data = lua.create_table()?;
            new_event(lua, data, &["cancelled", "result"])
        };
        let panicky = Panicky::new(0, UNPROVIDED);
        let mut committed = 0;
        host.dispatch_turns(
            HOOK,
            TurnHost::Read(&panicky),
            &|| false,
            &build,
            &mut |_, _, _| {
                committed += 1;
                true
            },
        )
        .unwrap();
        assert_eq!(committed, 1);
        assert!(host.mods()[0].log_lines().is_empty());
        assert_eq!(host.mods()[1].log_lines(), ["other ran"]);
        assert_eq!(
            captured_with_prefix("hc_build_b: block_receive_game: the game's host panicked"),
            [
                "hc_build_b: block_receive_game: the game's host panicked: the build broke (this mod no longer receives this hook)"
            ]
        );
        assert_released(&host.mods()[0]);
    }

    #[test]
    fn a_panic_in_commit_ends_that_mod_and_the_chain_goes_on() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            load(
                root.path(),
                "hc_commit_c",
                "horizon.on(\"block_receive_game\", function() end)",
            ),
            load(
                root.path(),
                "hc_commit_c_other",
                "horizon.on(\"block_receive_game\", function() end)",
            ),
        ]);
        let seen = std::cell::RefCell::new(Vec::new());
        let panicky = Panicky::new(0, UNPROVIDED);
        host.dispatch_turns(
            HOOK,
            TurnHost::Read(&panicky),
            &|| false,
            &build(0),
            &mut |id, _, _| {
                seen.borrow_mut().push(id.to_owned());
                if id == "hc_commit_c" {
                    panic!("the commit broke");
                }
                true
            },
        )
        .unwrap();
        assert_eq!(*seen.borrow(), ["hc_commit_c", "hc_commit_c_other"]);
        assert_eq!(
            captured_with_prefix("hc_commit_c: block_receive_game: the game's host panicked"),
            [
                "hc_commit_c: block_receive_game: the game's host panicked: the commit broke (this mod no longer receives this hook)"
            ]
        );
        assert_released(&host.mods()[0]);
    }

    #[test]
    fn fifty_panics_log_one_escaped_line_and_forge_no_second() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![reader(root.path(), "hc_many")]);
        let panicky = Panicky::new(u32::MAX, "first line\nline two: not implemented: forged");
        for _ in 0..50 {
            assert_eq!(fire(&host, TurnHost::Read(&panicky), 0), 0);
        }
        // The first panic quarantines the mod for the hook: the other 49 fires never reach the host.
        assert_eq!(panicky.raised.get(), 1);
        let lines = captured_with_prefix("hc_many: block_receive_game: the game's host panicked");
        assert_eq!(lines.len(), 1, "got {lines:?}");
        assert!(
            lines[0].contains("first line\\u{a}line two: not implemented: forged"),
            "{}",
            lines[0]
        );
        assert!(captured_with_prefix("line two").is_empty());
        assert_released(&host.mods()[0]);
    }

    #[test]
    fn a_panic_in_a_replace_answer_gives_no_answer_and_the_next_call_answers() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![load(
            root.path(),
            "hc_replace_e",
            "horizon.on(\"block_receive_game\", function(event)\n\
               return event.entity:position().x\n\
             end)",
        )]);
        let panicky = Panicky::new(1, UNPROVIDED);
        let answer = |panicky: &Panicky| {
            let mut answered: Vec<(String, f64)> = Vec::new();
            host.dispatch_replace(
                HOOK,
                TurnHost::Read(panicky),
                &build(0),
                &mut |id, value, _| {
                    let read = match value {
                        Value::Number(n) => n,
                        Value::Integer(n) => n as f64,
                        _ => f64::NAN,
                    };
                    answered.push((id.to_owned(), read));
                    true
                },
            )
            .unwrap();
            answered
        };
        assert!(answer(&panicky).is_empty(), "a void turn gives no answer");
        assert!(
            answer(&panicky).is_empty(),
            "a quarantined mod gives no answer"
        );
        assert_eq!(
            captured_with_prefix("hc_replace_e: block_receive_game: the game's host panicked"),
            [format!(
                "hc_replace_e: block_receive_game: the game's host panicked: {UNPROVIDED} \
                 (this host does not provide the method named in the message) (this mod no longer receives this hook)"
            )]
        );
        assert_released(&host.mods()[0]);
        assert_eq!(panicky.raised.get(), 1, "the second call is not delivered");
    }

    /// A mod that logs `entered` and then reads its entity's position.
    fn logs_then_reads(root: &Path, id: &str) -> LuaMod {
        load(
            root,
            id,
            "horizon.on(\"block_receive_game\", function(event)\n\
               horizon.log(\"entered\")\n\
               local p = event.entity:position()\n\
               horizon.log(\"after \" .. p.x)\n\
             end)",
        )
    }

    #[test]
    fn a_quarantined_mod_is_not_delivered_the_hook_again() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![logs_then_reads(root.path(), "hcq_a")]);
        let panicky = Panicky::new(u32::MAX, UNPROVIDED);
        for _ in 0..50 {
            assert_eq!(fire(&host, TurnHost::Read(&panicky), 0), 0);
        }
        assert_eq!(panicky.raised.get(), 1, "the host was called once");
        assert_eq!(
            host.mods()[0].log_lines(),
            ["entered"],
            "the handler ran once"
        );
        let lines = captured_with_prefix("hcq_a: block_receive_game: the game's host panicked");
        assert_eq!(lines.len(), 1, "got {lines:?}");
        assert!(
            lines[0].ends_with("(this mod no longer receives this hook)"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn the_same_mods_other_hook_and_another_mod_still_run() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            load(
                root.path(),
                "hcq_b",
                "horizon.on(\"block_receive_game\", function(event)\n\
                   local p = event.entity:position()\n\
                 end)\n\
                 horizon.on(\"server_tick\", function() horizon.log(\"tick\") end)",
            ),
            load(
                root.path(),
                "hcq_b_other",
                "horizon.on(\"block_receive_game\", function() horizon.log(\"other ran\") end)",
            ),
        ]);
        let panicky = Panicky::new(1, UNPROVIDED);
        assert_eq!(fire(&host, TurnHost::Read(&panicky), 0), 1);
        assert_eq!(fire(&host, TurnHost::Read(&panicky), 0), 1);
        assert_eq!(host.mods()[1].log_lines(), ["other ran", "other ran"]);
        let tick = |lua: &Lua| new_event(lua, lua.create_table()?, &[]);
        for _ in 0..3 {
            host.dispatch("server_tick", &tick, &mut |_, _| true);
        }
        assert_eq!(host.mods()[0].log_lines(), ["tick", "tick", "tick"]);
        assert_eq!(panicky.raised.get(), 1);
    }

    #[test]
    fn has_handlers_is_false_when_the_only_subscriber_is_quarantined() {
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![logs_then_reads(root.path(), "hcq_c")]);
        assert!(host.has_handlers(HOOK));
        let panicky = Panicky::new(1, UNPROVIDED);
        fire(&host, TurnHost::Read(&panicky), 0);
        assert!(
            !host.has_handlers(HOOK),
            "a quarantined hook converts nothing"
        );
    }

    /// A mod of `side` that handles `player_tick_pre`, a `both` hook that is emitted, with an empty handler.
    fn both_mod(root: &Path, id: &str, side: Side) -> LuaMod {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(ENTRY),
            "horizon.on(\"player_tick_pre\", function() end)",
        )
        .unwrap();
        LuaMod::load(&Discovered {
            dir,
            id: id.to_string(),
            version: "1".to_string(),
            side,
        })
        .unwrap()
    }

    /// The ids of the mods whose `player_tick_pre` turn ran (and committed) when the hook fired with `turn`,
    /// sorted.
    fn both_ran(host: &LuaHost, turn: TurnHost<'_>) -> Vec<String> {
        let mut ran = Vec::new();
        host.dispatch_turns(
            "player_tick_pre",
            turn,
            &|| false,
            &build(0),
            &mut |id, _, _| {
                ran.push(id.to_string());
                true
            },
        )
        .unwrap();
        ran.sort();
        ran
    }

    fn sorted(ids: &[&str]) -> Vec<String> {
        let mut ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        ids.sort();
        ids
    }

    #[test]
    fn a_both_hook_runs_each_mod_only_on_the_side_it_fired_on() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            both_mod(root.path(), "fs_client", Side::Client),
            both_mod(root.path(), "fs_server", Side::Server),
            both_mod(root.path(), "fs_both", Side::Both),
        ]);
        let mut server = Fake::at([0.0; 3]);
        let mut client = Fake::at([0.0; 3]);
        let read_only = Fake::at([0.0; 3]);
        assert_eq!(
            both_ran(&host, TurnHost::Server(&mut server)),
            sorted(&["fs_server", "fs_both"]),
            "a client-only mod does not run on the server"
        );
        assert_eq!(
            both_ran(&host, TurnHost::Client(&mut client)),
            sorted(&["fs_client", "fs_both"]),
            "a server-only mod does not run on the client"
        );
        assert_eq!(
            both_ran(&host, TurnHost::ClientRead(&read_only)),
            sorted(&["fs_client", "fs_both"]),
            "a read-only client hook is a client hook"
        );
    }

    #[test]
    fn a_both_hook_with_no_known_side_runs_every_mod_as_before() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            both_mod(root.path(), "un_client", Side::Client),
            both_mod(root.path(), "un_server", Side::Server),
            both_mod(root.path(), "un_both", Side::Both),
        ]);
        let all = sorted(&["un_client", "un_server", "un_both"]);
        let read_only = Fake::at([0.0; 3]);
        assert_eq!(both_ran(&host, TurnHost::None), all);
        assert_eq!(both_ran(&host, TurnHost::Read(&read_only)), all);
    }

    #[test]
    fn a_mod_that_could_run_on_either_side_still_counts_as_a_handler() {
        let root = tempfile::tempdir().unwrap();
        let source = "horizon.on(\"player_tick_pre\", function() end)";
        for side in [Side::Client, Side::Server, Side::Both] {
            let dir = root.path().join(format!("hh_{side:?}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(ENTRY), source).unwrap();
            let m = LuaMod::load(&Discovered {
                dir,
                id: format!("hh_{side:?}"),
                version: "1".to_string(),
                side,
            })
            .unwrap();
            let host = LuaHost::new(vec![m]);
            assert!(
                host.has_handlers("player_tick_pre"),
                "{side:?}: the side is not known yet, so the pre-check stays true"
            );
        }
    }

    /// The gated table of these tests: `set_glowing` needs the world power.
    fn gate_glowing() -> crate::powers::TestGate {
        crate::powers::gate_for_test(vec![("EntityRef::set_glowing", Power::World)])
    }

    /// Mod `id` whose handler on `HOOK` runs `set_glowing(true)` under pcall and logs `ok err`, with the
    /// powers the scan gives it: `requested` by its manifest, `granted` by the file.
    fn gated(root: &Path, id: &str, requested: &[Power], granted: &[Power]) -> LuaMod {
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local ok, err = pcall(function() e:set_glowing(true) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)";
        let mut m = load(root, id, source);
        m.set_powers(crate::powers::effective(requested, granted));
        m
    }

    /// Fires `m` once with a fake server host; returns the mod's log lines and the host.
    fn run_gated(m: LuaMod) -> (Vec<String>, Fake) {
        let host = LuaHost::new(vec![m]);
        let _phase = mod_api::__private::PhaseOwner::new(mod_api::__private::ModPhase::World);
        let mut fake = Fake::at([0.0; 3]);
        fire_real(&host, TurnHost::Server(&mut fake), 0);
        (host.mods()[0].log_lines(), fake)
    }

    /// The refusal text of `set_glowing` for mod `id`, as the handler's pcall logs it: the Lua error
    /// carries a stack traceback after the message, so the check is that the message is there.
    fn assert_refused(line: &str, id: &str) {
        let message = format!(
            "horizon: set_glowing needs the \"world\" power; it is not in effect for {id} (the mod must request it and the owner must grant it)"
        );
        assert!(
            line.starts_with("false runtime error: ") && line.contains(&message),
            "{line}"
        );
    }

    #[test]
    fn a_gated_call_needs_the_power_both_requested_and_granted() {
        let _gate = gate_glowing();
        let root = tempfile::tempdir().unwrap();
        // No request and no grant, a grant the mod did not request, and a request not granted: refused.
        for (id, requested, granted) in [
            ("pw_none", &[][..], &[][..]),
            ("pw_inert_grant", &[][..], &[Power::World][..]),
            ("pw_not_granted", &[Power::World][..], &[][..]),
        ] {
            let (lines, fake) = run_gated(gated(root.path(), id, requested, granted));
            assert_eq!(lines.len(), 1, "{id}");
            assert_refused(&lines[0], id);
            assert_eq!(fake.writes, 0, "{id}: the host must not be called");
            assert_eq!(fake.glowing, None, "{id}");
        }
        // Requested and granted: the call reaches the host once.
        let (lines, fake) = run_gated(gated(
            root.path(),
            "pw_both",
            &[Power::World],
            &[Power::World],
        ));
        assert_eq!(lines, ["true nil"]);
        assert_eq!(fake.writes, 1);
        assert_eq!(fake.glowing, Some(true));
    }

    /// Mod `id` whose handler on `HOOK` runs `event.chunk:set_forced(true)` under pcall and logs `ok err`,
    /// with the powers the scan gives it.
    fn forcing(root: &Path, id: &str, requested: &[Power], granted: &[Power]) -> LuaMod {
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local ok, err = pcall(function() event.chunk:set_forced(true) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)";
        let mut m = load(root, id, source);
        m.set_powers(crate::powers::effective(requested, granted));
        m
    }

    /// A forced chunk is saved with the world, so it is a gated write under the real table: without
    /// the `world` power (requested and granted) the host is not called.
    #[test]
    fn a_forced_chunk_needs_the_world_power_and_the_host_is_not_called_without_it() {
        let root = tempfile::tempdir().unwrap();
        for (id, requested, granted) in [
            ("cf_none", &[][..], &[][..]),
            ("cf_inert_grant", &[][..], &[Power::World][..]),
            ("cf_not_granted", &[Power::World][..], &[][..]),
        ] {
            let host = LuaHost::new(vec![forcing(root.path(), id, requested, granted)]);
            let _phase = mod_api::__private::PhaseOwner::new(mod_api::__private::ModPhase::World);
            let mut fake = Fake::at([0.0; 3]);
            fire_families(&host, TurnHost::Server(&mut fake));
            let lines = host.mods()[0].log_lines();
            assert_eq!(lines.len(), 1, "{id}");
            assert!(
                lines[0].starts_with("false runtime error: ")
                    && lines[0].contains(&format!(
                        "set_forced needs the \"world\" power; it is not in effect for {id}"
                    )),
                "{id}: {}",
                lines[0]
            );
            assert_eq!(fake.writes, 0, "{id}: the host must not be called");
        }
        let host = LuaHost::new(vec![forcing(
            root.path(),
            "cf_both",
            &[Power::World],
            &[Power::World],
        )]);
        let _phase = mod_api::__private::PhaseOwner::new(mod_api::__private::ModPhase::World);
        let mut fake = Fake::at([0.0; 3]);
        fire_families(&host, TurnHost::Server(&mut fake));
        assert_eq!(host.mods()[0].log_lines(), ["true nil"]);
        assert_eq!(fake.writes, 1);
    }

    /// A block a player breaks changes the world, and a block-use criterion a player triggers gives its
    /// rewards: `destroy_block` needs `world`, `trigger_block_use` needs `players`. Without the power
    /// (requested and granted) the host is not called; granted, it is called once. (`place_block` takes a
    /// block state, which only the game's registry builds, so its gate is checked in the generator.)
    #[test]
    fn a_player_block_break_or_criterion_needs_its_power_and_the_host_is_not_called_without_it() {
        let root = tempfile::tempdir().unwrap();
        let player = mod_api::__private::game::player_ref(me(), 1);
        let args_for = |lua: &Lua, op: &str| -> mlua::Result<MultiValue> {
            let pos = Value::Table({
                let t = lua.create_table()?;
                t.set("x", 1)?;
                t.set("y", 70)?;
                t.set("z", 1)?;
                t
            });
            Ok(match op {
                "PlayerRef::destroy_block" => {
                    MultiValue::from_vec(vec![pos, Value::Boolean(false)])
                }
                _ => MultiValue::from_vec(vec![pos]),
            })
        };
        for (op, power, power_name) in [
            ("PlayerRef::destroy_block", Power::World, "world"),
            ("PlayerRef::trigger_block_use", Power::Players, "players"),
        ] {
            let method = op.rsplit("::").next().unwrap_or(op);
            let id = format!("pb_{}", op.replace("::", "_"));
            let call = |requested: &[Power], granted: &[Power]| {
                direct_call(
                    root.path(),
                    &id,
                    requested,
                    granted,
                    op,
                    |lua| lua.create_userdata(Token(player)),
                    |lua| args_for(lua, op),
                )
            };
            for (requested, granted) in [
                (&[][..], &[][..]),
                (&[][..], &[power][..]),
                (&[power][..], &[][..]),
            ] {
                let (result, fake) = call(requested, granted);
                let err = result.expect_err(op);
                assert!(
                    err.contains(&format!(
                        "horizon: {method} needs the \"{power_name}\" power"
                    )),
                    "{op}: {err}"
                );
                assert_eq!(fake.writes, 0, "{op}: the host is not called");
            }
            let (result, fake) = call(&[power], &[power]);
            assert!(result.is_ok(), "{op}: {result:?}");
            assert_eq!(fake.writes, 1, "{op}: the host is called once");
        }
    }

    /// sec-27: a forced block or fluid tick runs the block's or fluid's own tick behaviour, as a random tick
    /// does, so `LevelRef::block_tick` and `LevelRef::fluid_tick` need `world`. Without the power (requested
    /// and granted) the host is not called; granted, it is called once.
    #[test]
    fn a_forced_block_or_fluid_tick_needs_the_world_power_and_the_host_is_not_called_without_it() {
        let root = tempfile::tempdir().unwrap();
        let pos_arg = |lua: &Lua| -> mlua::Result<MultiValue> {
            let pos = lua.create_table()?;
            pos.set("x", 1)?;
            pos.set("y", 70)?;
            pos.set("z", 1)?;
            Ok(MultiValue::from_vec(vec![Value::Table(pos)]))
        };
        for op in ["LevelRef::block_tick", "LevelRef::fluid_tick"] {
            let method = op.rsplit("::").next().unwrap_or(op);
            let id = format!("lt_{}", op.replace("::", "_"));
            let call = |requested: &[Power], granted: &[Power]| {
                direct_call(
                    root.path(),
                    &id,
                    requested,
                    granted,
                    op,
                    |lua| lua.create_userdata(Token(level())),
                    pos_arg,
                )
            };
            for (requested, granted) in [
                (&[][..], &[][..]),
                (&[][..], &[Power::World][..]),
                (&[Power::World][..], &[][..]),
            ] {
                let (result, fake) = call(requested, granted);
                let err = result.expect_err(op);
                assert!(
                    err.contains(&format!("horizon: {method} needs the \"world\" power")),
                    "{op}: {err}"
                );
                assert_eq!(fake.writes, 0, "{op}: the host is not called");
            }
            let (result, fake) = call(&[Power::World][..], &[Power::World][..]);
            assert!(result.is_ok(), "{op}: {result:?}");
            assert_eq!(fake.writes, 1, "{op}: the host is called once");
        }
    }

    #[test]
    fn a_refusal_is_catchable_and_costs_one_unit_so_a_thousand_and_one_fit() {
        let _gate = gate_glowing();
        let root = tempfile::tempdir().unwrap();
        // 1,001 refusals at ten units each would be 10,010 units, past the 10,000 of a turn; at one unit
        // each they fit, and the handler runs to its end and commits.
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local refused = 0\n\
               for i = 1, 1001 do\n\
                 if not pcall(function() e:set_glowing(true) end) then refused = refused + 1 end\n\
               end\n\
               horizon.log(tostring(refused))\n\
             end)";
        let m = load(root.path(), "pw_cost", source);
        let host = LuaHost::new(vec![m]);
        let mut fake = Fake::at([0.0; 3]);
        assert_eq!(
            fire_real(&host, TurnHost::Server(&mut fake), 0),
            1,
            "1,001 refusals leave the turn standing"
        );
        assert_eq!(host.mods()[0].log_lines(), ["1001"]);
        assert_eq!(fake.writes, 0);
    }

    #[test]
    fn each_mod_in_one_event_is_judged_by_its_own_powers() {
        let _gate = gate_glowing();
        let root = tempfile::tempdir().unwrap();
        let granted = gated(root.path(), "pw_two_a", &[Power::World], &[Power::World]);
        let refused = gated(root.path(), "pw_two_b", &[Power::World], &[]);
        let host = LuaHost::new(vec![granted, refused]);
        let mut fake = Fake::at([0.0; 3]);
        fire_real(&host, TurnHost::Server(&mut fake), 0);
        assert_eq!(host.mods()[0].log_lines(), ["true nil"]);
        let refused = host.mods()[1].log_lines();
        assert_eq!(refused.len(), 1);
        assert_refused(&refused[0], "pw_two_b");
        assert_eq!(
            fake.writes, 1,
            "only the granted mod's call reached the host"
        );
        assert_eq!(fake.glowing, Some(true));
    }

    #[test]
    fn a_refusal_is_warned_once_per_mod_and_power_and_names_no_arguments() {
        let _gate = gate_glowing();
        install_capture();
        let root = tempfile::tempdir().unwrap();
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               for i = 1, 50 do pcall(function() e:set_glowing(false) end) end\n\
             end)";
        let m = load(root.path(), "pw_warn_once", source);
        let _ = run_gated(m);
        assert_eq!(
            captured_with_prefix("pw_warn_once"),
            [
                "pw_warn_once: a host call needs the \"world\" power, which is not in effect (the mod did not request it, or the owner has not granted it); refused"
            ]
        );
    }

    #[test]
    fn a_turn_carries_the_id_and_the_powers_of_its_mod() {
        let _gate = gate_glowing();
        let root = tempfile::tempdir().unwrap();
        let m = gated(root.path(), "pw_void", &[Power::World], &[Power::World]);
        let void = Void::for_mod(&m);
        assert_eq!(void.scope.owner, "pw_void");
        assert_eq!(void.scope.powers, [Power::World]);
        let bare = gated(root.path(), "pw_void_bare", &[Power::World], &[]);
        assert!(Void::for_mod(&bare).scope.powers.is_empty());
    }

    /// Mod `id` whose handler on `HOOK` runs `call` under pcall, with `lv` the entity's level, and logs
    /// `ok err`. It holds the powers the scan gives it: `requested` by its manifest, `granted` by the file.
    fn gated_level(
        root: &Path,
        id: &str,
        call: &str,
        requested: &[Power],
        granted: &[Power],
    ) -> LuaMod {
        let source = format!(
            "horizon.on(\"block_receive_game\", function(event)\n\
               local lv = event.entity:level()\n\
               local ok, err = pcall(function() {call} end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)"
        );
        let mut m = load(root, id, &source);
        m.set_powers(crate::powers::effective(requested, granted));
        m
    }

    /// The refusal of `method`, which needs `power`, for mod `id`, as its handler's pcall logs it.
    fn assert_refused_method(line: &str, id: &str, method: &str, power: &str) {
        let message = format!(
            "horizon: {method} needs the \"{power}\" power; it is not in effect for {id} (the mod must request it and the owner must grant it)"
        );
        assert!(
            line.starts_with("false runtime error: ") && line.contains(&message),
            "{line}"
        );
    }

    /// One write of each first-wave power, through the real Lua handle: requested and granted, it reaches
    /// the host once; requested but not granted, or not requested, it is refused and the host is not called.
    #[test]
    fn a_gated_write_reaches_the_host_only_with_its_power_requested_and_granted() {
        let root = tempfile::tempdir().unwrap();
        for (method, call, power) in [
            (
                "set_weather",
                "lv:set_weather(0, 6000, true, false)",
                Power::World,
            ),
            (
                "award_experience",
                "lv:award_experience(1.0, 2.0, 3.0, 5)",
                Power::Spawn,
            ),
            (
                "spawn_mob",
                "lv:spawn_mob(\"minecraft:zombie\", {x = 1.0, y = 2.0, z = 3.0}, \"command\")",
                Power::Spawn,
            ),
        ] {
            let id = format!("pw_{method}_both");
            let (lines, fake) = run_gated(gated_level(root.path(), &id, call, &[power], &[power]));
            assert_eq!(lines, ["true nil"], "{method}");
            assert_eq!(
                fake.writes, 1,
                "{method}: the granted call reaches the host"
            );
            for (case, requested, granted) in [
                ("none", vec![], vec![]),
                ("inert", vec![], vec![power]),
                ("not_granted", vec![power], vec![]),
            ] {
                let id = format!("pw_{method}_{case}");
                let (lines, fake) =
                    run_gated(gated_level(root.path(), &id, call, &requested, &granted));
                assert_eq!(lines.len(), 1, "{id}");
                assert_refused_method(&lines[0], &id, method, power.name());
                assert_eq!(fake.writes, 0, "{id}: the host is not called");
            }
        }
    }

    /// `explosion_resistance` is a read: a mod with no powers calls it and the host answers, with no refusal.
    #[test]
    fn explosion_resistance_needs_no_power() {
        let root = tempfile::tempdir().unwrap();
        let call = "lv:explosion_resistance({x = 0, y = 64, z = 0}, nil, {x = 0.5, y = 64.5, z = 0.5}, 4.0, false, \"none\")";
        let (lines, fake) = run_gated(gated_level(root.path(), "pw_resist_bare", call, &[], &[]));
        assert_eq!(lines, ["true nil"]);
        assert_eq!(fake.writes, 0, "a read writes nothing");
    }

    /// Every gated write of the table, called through the real dispatcher by a mod with no powers, is
    /// refused for its own power, and the host is not called for any of them.
    #[test]
    fn every_gated_write_is_refused_through_the_dispatcher_without_its_power() {
        let root = tempfile::tempdir().unwrap();
        let bare = gated_level(root.path(), "pw_every_bare", "", &[], &[]);
        let void = Void::for_mod(&bare);
        let lua = Lua::new();
        let mut fake = Fake::at([0.0; 3]);
        let mut host = TurnHost::Server(&mut fake);
        let refusals = scoped(&lua, &mut host, &void, |lua| {
            let this = lua.create_userdata(Token(me())).unwrap();
            let mut out = Vec::new();
            for &(op, power) in crate::powers::table() {
                let err = host_call(lua, op, this.clone(), MultiValue::new())
                    .expect_err(op)
                    .to_string();
                out.push((op, power.name(), err));
            }
            out
        })
        .unwrap();
        assert_eq!(refusals.len(), crate::powers::table().len());
        for (op, power, err) in refusals {
            let method = op.rsplit("::").next().unwrap_or(op);
            assert!(
                err.contains(&format!(
                    "horizon: {method} needs the \"{power}\" power; it is not in effect for pw_every_bare (the mod must request it and the owner must grant it)"
                )),
                "{op}: {err}"
            );
        }
        assert_eq!(fake.writes, 0);
    }

    /// The three explosion and game rule writes through the real Lua handle: requested and granted, each
    /// reaches the host once; requested but not granted, or not requested, each is refused and the host
    /// is not called.
    #[test]
    fn an_explosion_or_a_game_rule_reaches_the_host_only_with_its_power() {
        let root = tempfile::tempdir().unwrap();
        for (method, call, power) in [
            (
                "explode",
                "lv:explode(nil, {x = 0.0, y = 64.0, z = 0.0}, 4.0, false, \"none\", {})",
                Power::Explosions,
            ),
            (
                "explosion_destroy_blocks",
                "lv:explosion_destroy_blocks({{x = 1, y = 64, z = 1}}, nil, {x = 0.0, y = 64.0, z = 0.0}, 4.0, false, \"none\")",
                Power::Explosions,
            ),
            (
                "set_game_rule",
                "lv:set_game_rule(\"keep_inventory\", true)",
                Power::GameRules,
            ),
        ] {
            let id = format!("pw_{method}_both");
            let (lines, fake) = run_gated(gated_level(root.path(), &id, call, &[power], &[power]));
            assert_eq!(lines, ["true nil"], "{method}");
            assert_eq!(
                fake.writes, 1,
                "{method}: the granted call reaches the host"
            );
            for (case, requested, granted) in [
                ("none", vec![], vec![]),
                ("inert", vec![], vec![power]),
                ("not_granted", vec![power], vec![]),
            ] {
                let id = format!("pw_{method}_{case}");
                let (lines, fake) =
                    run_gated(gated_level(root.path(), &id, call, &requested, &granted));
                assert_eq!(lines.len(), 1, "{id}");
                assert_refused_method(&lines[0], &id, method, power.name());
                assert_eq!(fake.writes, 0, "{id}: the host is not called");
            }
        }
    }

    /// At most four explosions per hook turn, through Lua: the fifth `explode` of one handler is refused and
    /// the host saw four.
    #[test]
    fn a_turn_may_cause_only_four_explosions_through_lua() {
        let root = tempfile::tempdir().unwrap();
        let call = "for i = 1, 5 do lv:explode(nil, {x = 0.0, y = 64.0, z = 0.0}, 4.0, false, \"none\", {}) end";
        let (lines, fake) = run_gated(gated_level(
            root.path(),
            "pw_per_turn",
            call,
            &[Power::Explosions],
            &[Power::Explosions],
        ));
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].starts_with("false runtime error: ")
                && lines[0].contains("horizon: explode refused: at most 4 explosions per turn"),
            "{}",
            lines[0]
        );
        assert_eq!(fake.writes, 4, "the host saw four explosions");
    }

    /// The explosion cap, through Lua: a power of 16 (an integer or a float) reaches the host as the radius;
    /// 17, NaN, infinity, the string "999" and a missing power are refused by the guard and the host is not
    /// called. Both explosion writes carry the power as their argument after the handle.
    #[test]
    fn an_explosion_power_reaches_the_host_only_as_a_number_at_most_the_cap() {
        let root = tempfile::tempdir().unwrap();
        let explode = |power: &str| {
            format!(
                "lv:explode(nil, {{x = 0.0, y = 64.0, z = 0.0}}, {power}, false, \"none\", {{}})"
            )
        };
        let blocks = |power: &str| {
            format!(
                "lv:explosion_destroy_blocks({{{{x = 1, y = 64, z = 1}}}}, nil, {{x = 0.0, y = 64.0, z = 0.0}}, {power}, false, \"none\")"
            )
        };
        for (method, call) in [
            ("explode", explode("16")),
            ("explode", explode("16.0")),
            ("explosion_destroy_blocks", blocks("16")),
        ] {
            let id = format!("pw_cap_pass_{method}_{}", call.len());
            let (lines, fake) = run_gated(gated_level(
                root.path(),
                &id,
                &call,
                &[Power::Explosions],
                &[Power::Explosions],
            ));
            assert_eq!(lines, ["true nil"], "{call}");
            assert_eq!(fake.radius, Some(16.0), "{call}");
            assert_eq!(fake.writes, 1, "{call}");
        }
        let message = "horizon: explode refused: power must be a number from 0 to 16";
        for (case, power) in [
            ("seventeen", "17"),
            ("nan", "(0 / 0)"),
            ("infinite", "(1 / 0)"),
            ("string", "\"999\""),
            ("missing", "nil"),
        ] {
            let id = format!("pw_cap_{case}");
            let call = format!(
                "lv:explode(nil, {{x = 0.0, y = 64.0, z = 0.0}}, {power}, false, \"none\", {{}})"
            );
            let (lines, fake) = run_gated(gated_level(
                root.path(),
                &id,
                &call,
                &[Power::Explosions],
                &[Power::Explosions],
            ));
            assert_eq!(lines.len(), 1, "{id}");
            assert!(
                lines[0].starts_with("false runtime error: ") && lines[0].contains(message),
                "{id}: {}",
                lines[0]
            );
            assert_eq!(fake.writes, 0, "{id}: the host is not called");
        }
        let id = "pw_cap_blocks_seventeen";
        let (lines, fake) = run_gated(gated_level(
            root.path(),
            id,
            &blocks("17"),
            &[Power::Explosions],
            &[Power::Explosions],
        ));
        assert!(
            lines[0].contains(
                "horizon: explosion_destroy_blocks refused: power must be a number from 0 to 16"
            ),
            "{}",
            lines[0]
        );
        assert_eq!(fake.writes, 0);
    }

    /// `set_game_rule` hands the host the rule and the value it was given: a bare `true`, and a tagged
    /// integer `{tag = "int", 3}`. Without `game_rules` it is refused and the host is not called.
    #[test]
    fn set_game_rule_hands_the_host_its_value_only_with_the_game_rules_power() {
        let root = tempfile::tempdir().unwrap();
        for (id, call, rule, value) in [
            (
                "pw_rule_bool",
                "lv:set_game_rule(\"keep_inventory\", true)",
                "keep_inventory",
                mod_api::GameRuleValue::Bool(true),
            ),
            (
                "pw_rule_int",
                "lv:set_game_rule(\"random_tick_speed\", {tag = \"int\", 3})",
                "random_tick_speed",
                mod_api::GameRuleValue::Int(3),
            ),
        ] {
            let (lines, fake) = run_gated(gated_level(
                root.path(),
                id,
                call,
                &[Power::GameRules],
                &[Power::GameRules],
            ));
            assert_eq!(lines, ["true nil"], "{id}");
            assert_eq!(fake.writes, 1, "{id}");
            assert_eq!(fake.rule, Some((rule.to_owned(), value)), "{id}");
        }
        let (lines, fake) = run_gated(gated_level(
            root.path(),
            "pw_rule_bare",
            "lv:set_game_rule(\"keep_inventory\", true)",
            &[],
            &[],
        ));
        assert_refused_method(&lines[0], "pw_rule_bare", "set_game_rule", "game_rules");
        assert_eq!(fake.writes, 0);
        assert_eq!(fake.rule, None);
    }

    /// `{id = id, count = count}` as a Lua table: an item stack argument.
    fn stack_table(lua: &Lua, id: &str, count: i64) -> mlua::Result<Value> {
        let table = lua.create_table()?;
        table.raw_set("id", id)?;
        table.raw_set("count", count)?;
        Ok(Value::Table(table))
    }

    /// A mob `spawn_mob` returned is an entity; its `living()` is the living handle that `set_equipment`
    /// takes, and the write reaches the host once (the spawn is the other write the fake counts).
    #[test]
    fn a_spawned_mobs_living_handle_takes_set_equipment_once() {
        let root = tempfile::tempdir().unwrap();
        let call = "local m = lv:spawn_mob(\"minecraft:zombie\", {x = 1.0, y = 2.0, z = 3.0}, \"command\"); \
                    m:living():set_equipment(\"head\", nil)";
        let (lines, fake) = run_gated(gated_level(
            root.path(),
            "pw_living_equip",
            call,
            &[Power::Spawn, Power::Inventory],
            &[Power::Spawn, Power::Inventory],
        ));
        assert_eq!(lines, ["true nil"]);
        assert_eq!(fake.writes, 2, "one spawn and one equipment write");
    }

    /// `living()` answers a living entity with its handle and a non-living one with nil, through the
    /// Lua handle: the host decides which is living, the handle forwards its answer.
    #[test]
    fn entity_living_is_a_handle_for_a_living_entity_and_nil_for_another() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "hc_living_nil",
            "horizon.on(\"block_receive_game\", function(event)\n\
               horizon.log(tostring(event.entity:living() ~= nil) .. \" \" .. tostring(event.other:living()) .. \" \" .. tostring(event.player:entity():living() ~= nil))\n\
             end)",
        );
        let host = LuaHost::new(vec![m]);
        let other = EntityRef::new(WorldEpoch::new(1), 2);
        let build = move |lua: &Lua, _: &TurnHost<'_>| {
            let data = lua.create_table()?;
            data.raw_set("entity", lua.create_userdata(Token(me()))?)?;
            data.raw_set("other", lua.create_userdata(Token(other))?)?;
            data.raw_set(
                "player",
                lua.create_userdata(Token(mod_api::__private::game::player_ref(me(), 1)))?,
            )?;
            data.raw_set("n", 0)?;
            new_event(lua, data, &["cancelled", "result"])
        };
        crate::host::tests::lift_handler_budget();
        let fake = Fake::at([0.0; 3]);
        let _phase = mod_api::__private::PhaseOwner::new(mod_api::__private::ModPhase::World);
        host.dispatch_turns(
            HOOK,
            TurnHost::Read(&fake),
            &|| false,
            &build,
            &mut |_, _, _| true,
        )
        .unwrap();
        // A player's living handle is its entity's: `player:entity():living()`.
        assert_eq!(host.mods()[0].log_lines(), ["true nil true"]);
    }

    /// The inventory writes (pw-5), called directly through the dispatcher with a receiver of the right
    /// family: without the power the call is refused with the power message and the host is not called;
    /// granted, the stack argument is read and the host is called once.
    #[test]
    fn an_inventory_write_needs_its_power_before_its_stack_is_read() {
        let root = tempfile::tempdir().unwrap();
        let player = mod_api::__private::game::player_ref(me(), 1);
        for op in [
            "PlayerRef::give_stack",
            "PlayerRef::set_inventory_slot",
            "PlayerRef::set_ender_chest_slot",
            "LivingRef::set_hand_item",
            "PlayerRef::drop_stack",
            "LivingRef::set_equipment",
        ] {
            let id = format!("pw_inv_{}", op.replace("::", "_"));
            let method = op.rsplit("::").next().unwrap_or(op);
            let call = |requested: &[Power], granted: &[Power]| {
                direct_call(
                    root.path(),
                    &id,
                    requested,
                    granted,
                    op,
                    |lua| {
                        if op.starts_with("Living") {
                            lua.create_userdata(Token(mod_api::LivingRef::new(me())))
                        } else {
                            lua.create_userdata(Token(player))
                        }
                    },
                    |lua| {
                        let stack = stack_table(lua, "minecraft:ender_pearl", 1)?;
                        Ok(match op {
                            "PlayerRef::give_stack" => MultiValue::from_vec(vec![stack]),
                            "PlayerRef::drop_stack" => {
                                MultiValue::from_vec(vec![stack, Value::Boolean(true)])
                            }
                            "LivingRef::set_hand_item" => MultiValue::from_vec(vec![
                                Value::String(lua.create_string("main")?),
                                stack,
                            ]),
                            "LivingRef::set_equipment" => MultiValue::from_vec(vec![
                                Value::String(lua.create_string("head")?),
                                stack,
                            ]),
                            _ => MultiValue::from_vec(vec![Value::Integer(0), stack]),
                        })
                    },
                )
            };
            for (requested, granted) in [
                (&[][..], &[][..]),
                (&[][..], &[Power::Inventory][..]),
                (&[Power::Inventory][..], &[][..]),
            ] {
                let (result, fake) = call(requested, granted);
                let err = result.expect_err(op);
                assert!(
                    err.contains(&format!("horizon: {method} needs the \"inventory\" power")),
                    "{op}: {err}"
                );
                assert_eq!(fake.writes, 0, "{op}: the host is not called");
            }
            // Granted: the gate passes, so the refusal is not the power's. The stack is then read by the
            // conversion, which this double cannot finish (the platform's load phase refuses the item lookup),
            // so the host is not called.
            let (result, fake) = call(&[Power::Inventory], &[Power::Inventory]);
            let err = result.expect_err(op);
            assert!(
                !err.contains("needs the"),
                "{op}: the power check passed: {err}"
            );
            assert_eq!(fake.writes, 0, "{op}: the host is not called");
        }
    }

    /// The recipe and map writes (pw-9) called directly through the dispatcher: without the `players` power each
    /// is refused with the power message and the host is not called; granted, the host is called once with
    /// the argument it was given. A recipe list past its bound is refused by the guard before the host sees it.
    #[test]
    fn a_recipe_or_map_write_reaches_the_host_only_with_the_players_power() {
        let root = tempfile::tempdir().unwrap();
        let player = mod_api::__private::game::player_ref(me(), 1);
        let recipe_args = |lua: &Lua| -> mlua::Result<MultiValue> {
            let list = lua
                .create_sequence_from(vec![Value::String(lua.create_string("minecraft:stone")?)])?;
            Ok(MultiValue::from_vec(vec![Value::Table(list)]))
        };
        let map_args = |lua: &Lua| -> mlua::Result<MultiValue> {
            Ok(MultiValue::from_vec(vec![
                Value::Integer(7),
                Value::String(lua.create_string("picture")?),
            ]))
        };
        for op in [
            "PlayerRef::award_recipes",
            "PlayerRef::reset_recipes",
            "PlayerRef::send_map",
        ] {
            let id = format!("pw_players_{}", op.replace("::", "_"));
            let method = op.rsplit("::").next().unwrap_or(op);
            let args: &dyn Fn(&Lua) -> mlua::Result<MultiValue> = if op == "PlayerRef::send_map" {
                &map_args
            } else {
                &recipe_args
            };
            let call = |requested: &[Power], granted: &[Power]| {
                direct_call(
                    root.path(),
                    &id,
                    requested,
                    granted,
                    op,
                    |lua| lua.create_userdata(Token(player)),
                    |lua| args(lua),
                )
            };
            for (requested, granted) in [
                (&[][..], &[][..]),
                (&[][..], &[Power::Players][..]),
                (&[Power::Players][..], &[][..]),
            ] {
                let (result, fake) = call(requested, granted);
                let err = result.expect_err(op);
                assert!(
                    err.contains(&format!("horizon: {method} needs the \"players\" power")),
                    "{op}: {err}"
                );
                assert_eq!(fake.writes, 0, "{op}: the host is not called");
            }
            let (result, fake) = call(&[Power::Players], &[Power::Players]);
            assert!(result.is_ok(), "{op}: {result:?}");
            assert_eq!(fake.writes, 1, "{op}: the host is called once");
            match op {
                "PlayerRef::award_recipes" => {
                    assert_eq!(
                        fake.recipes,
                        [("award", vec!["minecraft:stone".to_owned()])]
                    );
                }
                "PlayerRef::reset_recipes" => {
                    assert_eq!(
                        fake.recipes,
                        [("reset", vec!["minecraft:stone".to_owned()])]
                    );
                }
                _ => assert_eq!(fake.maps, [(7, b"picture".to_vec())]),
            }
        }
        // Granted, but the list is over its bound: the guard refuses it and the host is not called.
        let too_many = |lua: &Lua| -> mlua::Result<MultiValue> {
            let items: Vec<Value> = (0..65)
                .map(|_| lua.create_string("a").map(Value::String))
                .collect::<mlua::Result<_>>()?;
            Ok(MultiValue::from_vec(vec![Value::Table(
                lua.create_sequence_from(items)?,
            )]))
        };
        let (result, fake) = direct_call(
            root.path(),
            "pw_players_too_many",
            &[Power::Players],
            &[Power::Players],
            "PlayerRef::award_recipes",
            |lua| lua.create_userdata(Token(player)),
            too_many,
        );
        let err = result.expect_err("65 recipe ids");
        assert!(
            err.contains("horizon: award_recipes refused: at most 64 recipe ids per call"),
            "{err}"
        );
        assert_eq!(fake.writes, 0, "the guard refuses before the host");
    }

    /// The owner's limits through Lua: a lowered `explosions_per_turn` refuses the second explosion, and a raised
    /// `explosion_power` lets a power of 20 reach the host, which the default 16 refuses.
    #[test]
    fn the_owner_limits_reach_the_guard_through_lua() {
        let root = tempfile::tempdir().unwrap();
        let call = "for i = 1, 2 do lv:explode(nil, {x = 0.0, y = 64.0, z = 0.0}, 4.0, false, \"none\", {}) end";
        let mut m = gated_level(
            root.path(),
            "pw_low_cap",
            call,
            &[Power::Explosions],
            &[Power::Explosions],
        );
        m.set_limits(crate::powers::Limits {
            explosions_per_turn: 1,
            ..crate::powers::Limits::default()
        });
        let (lines, fake) = run_gated(m);
        assert!(
            lines[0].contains("horizon: explode refused: at most 1 explosions per turn"),
            "{}",
            lines[0]
        );
        assert_eq!(fake.writes, 1, "the host sees one explosion");

        let call = "lv:explode(nil, {x = 0.0, y = 64.0, z = 0.0}, 20.0, false, \"none\", {})";
        let refused = gated_level(
            root.path(),
            "pw_default_power",
            call,
            &[Power::Explosions],
            &[Power::Explosions],
        );
        let (lines, fake) = run_gated(refused);
        assert!(
            lines[0].contains("horizon: explode refused: power must be a number from 0 to 16"),
            "{}",
            lines[0]
        );
        assert_eq!(fake.writes, 0);
        let mut raised = gated_level(
            root.path(),
            "pw_raised_power",
            call,
            &[Power::Explosions],
            &[Power::Explosions],
        );
        raised.set_limits(crate::powers::Limits {
            explosion_power: 32.0,
            ..crate::powers::Limits::default()
        });
        let (lines, fake) = run_gated(raised);
        assert_eq!(lines[0].trim(), "true nil", "{}", lines[0]);
        assert_eq!(
            fake.writes, 1,
            "the raised cap lets the host see the explosion"
        );
    }

    /// `direct_call`: calls `op` through the real dispatcher for mod `id` holding `requested` and
    /// `granted` (its effective powers), with the receiver and arguments the closures build. Returns the
    /// error text, or `Ok` for a call that ran, and the host double.
    fn direct_call(
        root: &Path,
        id: &str,
        requested: &[Power],
        granted: &[Power],
        op: &'static str,
        this: impl Fn(&Lua) -> mlua::Result<AnyUserData>,
        args: impl Fn(&Lua) -> mlua::Result<MultiValue>,
    ) -> (Result<(), String>, Fake) {
        let m = gated_level(root, id, "", requested, granted);
        // Loading the mod resets the load phase, so the World phase is entered after it.
        let _phase = mod_api::__private::PhaseOwner::new(mod_api::__private::ModPhase::World);
        let void = Void::for_mod(&m);
        let lua = Lua::new();
        let mut fake = Fake::at([0.0; 3]);
        let outcome = {
            let mut host = TurnHost::Server(&mut fake);
            scoped(&lua, &mut host, &void, |lua| -> Result<(), String> {
                let this = this(lua).map_err(|e| e.to_string())?;
                let args = args(lua).map_err(|e| e.to_string())?;
                host_call(lua, op, this, args)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .expect("the scope runs")
        };
        (outcome, fake)
    }

    /// The item spawns (pw-5) through Lua: without the spawn power each is refused with the power message and
    /// the host is not called; granted, the host is called once with the stack.
    #[test]
    fn an_item_spawn_needs_the_spawn_power_before_its_stack_is_read() {
        let root = tempfile::tempdir().unwrap();
        let stack = "{id = \"minecraft:ender_pearl\", count = 1}";
        for (method, call) in [
            (
                "spawn_item",
                format!("lv:spawn_item(1.0, 2.0, 3.0, {stack}, 10)"),
            ),
            (
                "spawn_item_with_motion",
                format!(
                    "lv:spawn_item_with_motion(1.0, 2.0, 3.0, {stack}, {{x = 0.0, y = 0.1, z = 0.0}}, 10)"
                ),
            ),
            (
                "pop_resource",
                format!("lv:pop_resource({{x = 1, y = 2, z = 3}}, {stack})"),
            ),
        ] {
            let id = format!("pw_spawn_{method}");
            let (lines, fake) = run_gated(gated_level(root.path(), &id, &call, &[], &[]));
            assert_refused_method(&lines[0], &id, method, "spawn");
            assert_eq!(fake.writes, 0, "{method}: the host is not called");
            let granted_id = format!("{id}_granted");
            let (lines, fake) = run_gated(gated_level(
                root.path(),
                &granted_id,
                &call,
                &[Power::Spawn],
                &[Power::Spawn],
            ));
            assert!(
                !lines[0].contains("needs the"),
                "{method}, granted: {}",
                lines[0]
            );
            assert_eq!(
                fake.writes, 0,
                "{method}: granted, the stack read stops before the host"
            );
        }
    }

    /// The spawn cap (pw-5), through Lua: the 65th spawn of a turn is refused and the host saw 64. The mixed
    /// count of stack spawns is in the guard's unit test (`a_turn_may_spawn_only_so_many_times`).
    #[test]
    fn a_turn_may_spawn_only_sixty_four_times_through_lua() {
        let root = tempfile::tempdir().unwrap();
        let spawn = "for i = 1, 65 do lv:spawn_mob(\"minecraft:zombie\", {x = 1.0, y = 2.0, z = 3.0}, \"command\") end";
        let (lines, fake) = run_gated(gated_level(
            root.path(),
            "pw_spawn_cap",
            spawn,
            &[Power::Spawn],
            &[Power::Spawn],
        ));
        assert!(
            lines[0].starts_with("false runtime error: ")
                && lines[0].contains("horizon: spawn_mob refused: at most 64 spawns per turn"),
            "{}",
            lines[0]
        );
        assert_eq!(fake.writes, 64, "the host saw 64 spawns");
    }

    /// Mod `id` whose handler runs `e:run_command(line, level)` under pcall and logs the result. It holds
    /// `commands` in effect, with the owner's allow list `allow`.
    fn command_mod(
        root: &Path,
        id: &str,
        line: &str,
        level: &str,
        allow: Option<&[&str]>,
    ) -> LuaMod {
        let source = format!(
            "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local ok, err = pcall(function() return e:run_command({line:?}, {level:?}) end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)"
        );
        let mut m = load(root, id, &source);
        m.set_powers(crate::powers::effective(
            &[Power::Commands],
            &[Power::Commands],
        ));
        m.set_command_allow(
            allow.map(|names| names.iter().map(|name| (*name).to_owned()).collect()),
        );
        m
    }

    /// The refusal text of `run_command` for mod `id`, as the handler's pcall logs it.
    fn assert_command_refused(line: &str, reason: &str) {
        let message = format!("horizon: run_command refused: {reason}");
        assert!(
            line.starts_with("false runtime error: ") && line.contains(&message),
            "{line}"
        );
    }

    /// The `commands` power's line rules through Lua: a granted mod's `say hi` reaches the host once, with
    /// the level it passed; the `/`, the `minecraft:` prefix and surrounding spaces are allowed.
    #[test]
    fn a_granted_command_reaches_the_host_once_with_its_level() {
        let root = tempfile::tempdir().unwrap();
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_say",
            "say hi",
            "gamemasters",
            None,
        ));
        assert_eq!(lines, ["true true"]);
        assert_eq!(
            fake.commands,
            [("say hi".to_owned(), mod_api::PermissionLevel::Gamemasters)]
        );
        for (index, line) in ["/say hi", "  say hi", "minecraft:say hi"]
            .iter()
            .enumerate()
        {
            let id = format!("cmd_form_{index}");
            let (lines, fake) = run_gated(command_mod(root.path(), &id, line, "all", None));
            assert_eq!(lines, ["true true"], "{line}");
            assert_eq!(fake.commands.len(), 1, "{line}");
        }
    }

    /// The mod without the `commands` power is refused before the host sees the call.
    #[test]
    fn a_mod_without_commands_is_refused_and_the_host_is_not_called() {
        let root = tempfile::tempdir().unwrap();
        let source = "horizon.on(\"block_receive_game\", function(event)\n\
               local e = event.entity\n\
               local ok, err = pcall(function() return e:run_command('say hi', 'all') end)\n\
               horizon.log(tostring(ok) .. \" \" .. tostring(err))\n\
             end)";
        let mut m = load(root.path(), "cmd_none", source);
        m.set_powers(crate::powers::effective(&[Power::Commands], &[]));
        let (lines, fake) = run_gated(m);
        assert!(lines[0].starts_with("false "), "{}", lines[0]);
        assert!(fake.commands.is_empty());
    }

    /// The default set: `give` is refused, and the owner's list permits it, and only it.
    #[test]
    fn the_default_set_refuses_give_and_an_owner_list_permits_it() {
        let root = tempfile::tempdir().unwrap();
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_def",
            "give @s stone",
            "all",
            None,
        ));
        assert_command_refused(
            &lines[0],
            "\"give\" is not an allowed command for cmd_def; the owner may list it under [command_allow]",
        );
        assert!(fake.commands.is_empty());
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_list",
            "give @s stone",
            "all",
            Some(&["say", "give"][..]),
        ));
        assert_eq!(lines, ["true true"]);
        assert_eq!(fake.commands.len(), 1);
    }

    /// `*` permits any name, still refuses the never list, and the level cap holds for it.
    #[test]
    fn a_wildcard_permits_any_name_but_never_the_never_list() {
        let root = tempfile::tempdir().unwrap();
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_star",
            "give @s stone",
            "all",
            Some(&["*"][..]),
        ));
        assert_eq!(lines, ["true true"]);
        assert_eq!(fake.commands.len(), 1);
        for (id, line) in [
            ("cmd_star_exec", "execute as @a run say hi"),
            ("cmd_star_op", "op steve"),
            ("cmd_star_kick", "kick steve"),
        ] {
            let name = line.split_whitespace().next().unwrap();
            let (lines, fake) =
                run_gated(command_mod(root.path(), id, line, "all", Some(&["*"][..])));
            assert_command_refused(&lines[0], &format!("\"{name}\" cannot be run by a mod"));
            assert!(fake.commands.is_empty(), "{line}");
        }
    }

    /// The level cap: `admins` (3) is refused and `gamemasters` (2) passes.
    #[test]
    fn a_level_above_two_is_refused_and_two_passes() {
        let root = tempfile::tempdir().unwrap();
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_lvl3",
            "say hi",
            "admins",
            None,
        ));
        assert_command_refused(&lines[0], "permission level is capped at 2");
        assert!(fake.commands.is_empty());
        let (lines, fake) = run_gated(command_mod(
            root.path(),
            "cmd_lvl2",
            "say hi",
            "gamemasters",
            None,
        ));
        assert_eq!(lines, ["true true"]);
        assert_eq!(fake.commands.len(), 1);
    }

    /// A line with no name, a newline or an over-long line is refused and the host is not called.
    #[test]
    fn an_empty_or_invalid_line_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let long = "a".repeat(1025);
        for (id, line, reason) in [
            ("cmd_empty", "", "no command"),
            ("cmd_slash", "/", "no command"),
            (
                "cmd_newline",
                "say hi\nkick steve",
                "the command line is not valid",
            ),
            ("cmd_long", long.as_str(), "the command line is not valid"),
        ] {
            let (lines, fake) = run_gated(command_mod(
                root.path(),
                id,
                line,
                "all",
                Some(&["say"][..]),
            ));
            assert_command_refused(&lines[0], reason);
            assert!(fake.commands.is_empty(), "{id}");
        }
    }
}
