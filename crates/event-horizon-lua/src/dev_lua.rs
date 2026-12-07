//! Developer tools hooks exposed to Lua handlers (`horizon.dev.inspect`), gated at runtime by
//! whether `event-horizon-dev-tools` has registered its callback (`--dev-tools` / `HORIZON_DEV_TOOLS=1`).

use std::sync::RwLock;

use mlua::{Error, Function, Lua, MultiValue, UserData, Value};
use mod_api::{EntityRef, MobRef, PlayerRef, ServerHost};

use crate::handles::Args;
use crate::hostcall::{NOT_HERE, TurnHost, host_call};

/// The host call operation name for `horizon.dev.inspect`.
pub(crate) const INSPECT_OP: &str = "dev.inspect";
/// What one `horizon.dev.inspect` call spends of the turn's budget.
pub(crate) const COST: u32 = 10;

/// Callback invoked by `horizon.dev.inspect(player, entity_id)` inside a server turn.
pub type DevInspectHandler = fn(&mut dyn ServerHost, PlayerRef, u32) -> bool;

static DEV_INSPECT: RwLock<Option<DevInspectHandler>> = RwLock::new(None);

/// Registers the handler used by `horizon.dev.inspect` (called by `event-horizon-dev-tools` when
/// developer tools are enabled).
pub fn register_dev_inspect(handler: DevInspectHandler) {
    let mut slot = DEV_INSPECT.write().unwrap_or_else(|e| e.into_inner());
    *slot = Some(handler);
}

fn current_handler() -> Option<DevInspectHandler> {
    *DEV_INSPECT.read().unwrap_or_else(|e| e.into_inner())
}

struct DevToolsCaller;

impl UserData for DevToolsCaller {}

/// Whether `op` is a `horizon.dev` operation.
pub(crate) fn is_op(op: &str) -> bool {
    op == INSPECT_OP
}

/// Budget cost of `op` if it is a `horizon.dev` operation.
pub(crate) fn cost(op: &str) -> Option<u32> {
    is_op(op).then_some(COST)
}

/// Builds the `horizon.dev.inspect(player, target)` Lua function for a mod's runtime table.
pub(crate) fn inspect_function(lua: &Lua) -> mlua::Result<Function> {
    let caller = lua.create_userdata(DevToolsCaller)?;
    lua.create_function(move |lua, args: MultiValue| {
        host_call(lua, INSPECT_OP, caller.clone(), args)
    })
}

fn entity_id_arg(args: &Args, index: usize, call: &str) -> mlua::Result<u32> {
    if let Ok(entity) = args.handle::<EntityRef>(index) {
        return Ok(entity.id());
    }
    if let Ok(mob) = args.handle::<MobRef>(index) {
        return Ok(mob.entity().id());
    }
    if let Ok(player) = args.handle::<PlayerRef>(index) {
        return Ok(player.entity().id());
    }
    let val = args.value(index);
    match val {
        Value::Integer(n) if n >= 0 => u32::try_from(n)
            .map_err(|_| Error::runtime(format!("{call}: entity id {n} does not fit u32"))),
        Value::Number(n) if n.is_finite() && n.fract() == 0.0 && n >= 0.0 => {
            if n <= f64::from(u32::MAX) {
                Ok(n as u32)
            } else {
                Err(Error::runtime(format!(
                    "{call}: entity id {n} does not fit u32"
                )))
            }
        }
        other => Err(Error::runtime(format!(
            "{call}: argument {}: expected entity id or entity handle, got {}",
            index + 1,
            other.type_name()
        ))),
    }
}

/// Executes `horizon.dev.inspect(player, target)` in the active turn.
pub(crate) fn run(host: &mut TurnHost<'_>, _op: &str, args: MultiValue) -> mlua::Result<Value> {
    const CALL: &str = "horizon.dev.inspect";
    let Some(server) = host.server() else {
        return Err(Error::runtime(NOT_HERE));
    };
    let args = Args::new(CALL, args, 2)?;
    let player = args.handle::<PlayerRef>(0)?;
    let entity_id = entity_id_arg(&args, 1, CALL)?;
    let opened = current_handler().is_some_and(|handler| handler(server, player, entity_id));
    Ok(Value::Boolean(opened))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    };

    use mod_api::testing::FakeHost;
    use mod_api::{HostSide, WorldEpoch};

    use crate::discover::{Discovered, ENTRY, Side};
    use crate::host::{LuaHost, LuaMod};

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static LAST_TARGET: AtomicU32 = AtomicU32::new(0);

    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            *DEV_INSPECT.write().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    fn load_one(root: &Path, id: &str, source: &str) -> LuaMod {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(ENTRY), source).unwrap();
        LuaMod::load(&Discovered {
            dir,
            id: id.to_owned(),
            version: "1".to_owned(),
            side: Side::Server,
        })
        .unwrap()
    }

    fn record_handler(_host: &mut dyn ServerHost, _player: PlayerRef, entity_id: u32) -> bool {
        LAST_TARGET.store(entity_id, Ordering::Relaxed);
        entity_id == 42
    }

    #[test]
    fn dev_inspect_calls_registered_handler_and_returns_false_when_unregistered() {
        let _lock = TEST_LOCK.lock().unwrap();
        let _guard = Guard;

        let root = tempfile::tempdir().unwrap();
        let mod_entry = load_one(
            root.path(),
            "dev_inspect_test",
            "horizon.on(\"player_tick_pre\", function(e)\n\
               local ok_num = horizon.dev.inspect(e.player, 42)\n\
               local ok_handle = horizon.dev.inspect(e.player, e.player)\n\
               horizon.log(tostring(ok_num) .. \",\" .. tostring(ok_handle))\n\
             end)",
        );
        let lua_host = LuaHost::new(vec![mod_entry]);

        let player =
            mod_api::__private::game::player_ref(EntityRef::new(WorldEpoch::new(1), 7), 123);
        let mut fake = FakeHost::new();
        let mut event = mod_api::PlayerTickPreEvent { player };
        let _phase = mod_api::__private::PhaseOwner::scope(mod_api::__private::ModPhase::World);

        // Unregistered (--dev-tools off): both return false.
        mod_api::Hooks::player_tick_pre(&lua_host, HostSide::Server(&mut fake), &mut event);
        assert_eq!(lua_host.mods()[0].log_lines(), vec!["false,false"]);

        // Registered: handler runs; 42 returns true, handle id 7 returns false and records 7.
        register_dev_inspect(record_handler);
        LAST_TARGET.store(0, Ordering::Relaxed);
        mod_api::Hooks::player_tick_pre(&lua_host, HostSide::Server(&mut fake), &mut event);
        assert_eq!(
            lua_host.mods()[0].log_lines(),
            vec!["false,false", "true,false"]
        );
        assert_eq!(LAST_TARGET.load(Ordering::Relaxed), 7);
    }

    struct EffectFake {
        inner: FakeHost,
        effects: Vec<mod_api::ActiveEffect>,
    }

    impl mod_api::Host for EffectFake {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::game::BackendRefOf::of(self))
        }
    }
    mod_api::impl_host_areas!(EffectFake);

    impl ServerHost for EffectFake {
        fn backend_mut(&mut self) -> Option<mod_api::BackendMutRef<'_>> {
            ServerHost::backend_mut(&mut self.inner)
        }
    }
    mod_api::impl_server_host_areas!(EffectFake);

    impl mod_api::Backend for EffectFake {}
    mod_api::impl_backend_areas!(EffectFake, except(living));
    impl mod_api::prelude::LivingClientBackend for EffectFake {}
    impl mod_api::prelude::LivingBackend for EffectFake {
        fn living_effects(
            &self,
            _living: mod_api::LivingRef,
        ) -> Option<Vec<mod_api::ActiveEffect>> {
            Some(self.effects.clone())
        }
    }

    #[test]
    fn player_ref_living_effects_reads_active_effect_fields() {
        static INIT_EFFECTS: std::sync::Once = std::sync::Once::new();
        INIT_EFFECTS.call_once(|| {
            let _ = mod_api::__private::resolve_effects(["minecraft:invisibility"], |_| Some(0));
        });
        let key = mod_api::__private::effect_key("minecraft:invisibility")
            .expect("minecraft:invisibility resolved");

        let root = tempfile::tempdir().unwrap();
        let mod_entry = load_one(
            root.path(),
            "player_effects_test",
            "horizon.on(\"player_tick_pre\", function(e)\n\
               local list = e.player:living():effects()\n\
               local first = list and list[1]\n\
               horizon.log(first and (first.id .. \":\" .. tostring(first.duration) .. \":\" .. tostring(first.amplifier) .. \":\" .. tostring(first.ambient) .. \":\" .. tostring(first.visible) .. \":\" .. tostring(first.show_icon)) or \"none\")\n\
             end)",
        );
        let lua_host = LuaHost::new(vec![mod_entry]);

        let player =
            mod_api::__private::game::player_ref(EntityRef::new(WorldEpoch::new(1), 7), 123);
        let mut fake = EffectFake {
            inner: FakeHost::new(),
            effects: vec![mod_api::ActiveEffect::new(key, 120, 1, false, true, false)],
        };
        let mut event = mod_api::PlayerTickPreEvent { player };
        let _phase = mod_api::__private::PhaseOwner::scope(mod_api::__private::ModPhase::World);
        mod_api::Hooks::player_tick_pre(&lua_host, HostSide::Server(&mut fake), &mut event);

        assert_eq!(
            lua_host.mods()[0].log_lines(),
            vec!["minecraft:invisibility:120:1:false:true:false"]
        );
    }
}
