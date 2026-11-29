//! Command values between the game and Lua: the `event.source` and `event.command` that a mod sees
//! in `run_mod_command`. Both are read-only. [`source_lua`] and [`invocation_lua`] are called by the
//! generated hook (`crate::generated::hooks_impl`), in the turn, so a handle they give is answered
//! by the game only while the turn is open, as every other handle is.
//!
//! A value that has no faithful Lua form is an `Err`: the generated build closure then refuses the
//! delivery for that mod and logs one line. A partial table is never given.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use event_horizon_lua_convert::scalar::ToLuaValue;
use mlua::{AnyUserData, Error, Lua, MultiValue, Table, UserData, Value};
use mod_api::{
    CommandArgumentValue, CommandInvocation, CommandSource, DimensionKey, Host, Tag, Text,
};

use crate::handles::{Family, family_list_out, family_out};
use crate::host::LuaMod;
use crate::hostcall::{NOT_HERE, TurnHost};
use crate::stacks;

/// The most handles a list argument (`entities`, `players`) carries to Lua. A longer list refuses
/// the delivery.
pub const MAX_LIST: usize = 256;

/// A `Value` that is a Lua string of `text`.
fn text(lua: &Lua, text: &str) -> mlua::Result<Value> {
    Ok(Value::String(lua.create_string(text)?))
}

/// A table of the named fields, in the given order.
fn named(lua: &Lua, fields: Vec<(&str, Value)>) -> mlua::Result<Value> {
    let table = lua.create_table()?;
    for (key, value) in fields {
        table.raw_set(key, value)?;
    }
    Ok(Value::Table(table))
}

/// `{x = .., y = .., z = ..}` from three numbers.
fn xyz(lua: &Lua, [x, y, z]: [f64; 3]) -> mlua::Result<Value> {
    named(
        lua,
        vec![
            ("x", Value::Number(x)),
            ("y", Value::Number(y)),
            ("z", Value::Number(z)),
        ],
    )
}

/// `"ns:id"` of a dimension. A key the game never gave out is refused.
fn dimension_text(lua: &Lua, host: &dyn Host, key: DimensionKey) -> mlua::Result<Value> {
    let id = key
        .id(host)
        .ok_or_else(|| Error::runtime("an unknown dimension"))?;
    text(lua, &id)
}

/// The `event.source` table of a command: `kind`, the `permission` and what the kind names. A
/// player or a minecart is a handle; a command block's dimension is named through the host.
pub fn source_lua(lua: &Lua, host: &dyn Host, source: &CommandSource) -> mlua::Result<Value> {
    match source {
        CommandSource::Player { player, permission } => named(
            lua,
            vec![
                ("kind", text(lua, "player")?),
                ("permission", permission.to_lua_value(lua)?),
                ("player", family_out(lua, *player)?),
            ],
        ),
        CommandSource::Console { permission } => named(
            lua,
            vec![
                ("kind", text(lua, "console")?),
                ("permission", permission.to_lua_value(lua)?),
            ],
        ),
        CommandSource::CommandBlock {
            position,
            level,
            permission,
        } => named(
            lua,
            vec![
                ("kind", text(lua, "command_block")?),
                ("permission", permission.to_lua_value(lua)?),
                ("position", xyz(lua, position.map(f64::from))?),
                ("level", dimension_text(lua, host, *level)?),
            ],
        ),
        CommandSource::CommandBlockMinecart { entity, permission } => named(
            lua,
            vec![
                ("kind", text(lua, "command_block_minecart")?),
                ("permission", permission.to_lua_value(lua)?),
                ("entity", family_out(lua, *entity)?),
            ],
        ),
        CommandSource::Function { id, permission } => named(
            lua,
            vec![
                ("kind", text(lua, "function")?),
                ("permission", permission.to_lua_value(lua)?),
                ("id", text(lua, &id.to_string())?),
            ],
        ),
        _ => Err(Error::runtime("an unknown command source")),
    }
}

/// A list of handles as a Lua array, refused past [`MAX_LIST`].
fn handles_lua<F: Family>(lua: &Lua, handles: &[F]) -> mlua::Result<Value> {
    if handles.len() > MAX_LIST {
        return Err(Error::runtime(format!(
            "a list is over the cap of {MAX_LIST}"
        )));
    }
    family_list_out(lua, handles.to_vec())
}

/// One argument's Lua value. Every variant either converts whole or is refused.
fn argument_lua(lua: &Lua, host: &dyn Host, value: &CommandArgumentValue) -> mlua::Result<Value> {
    match value {
        CommandArgumentValue::String(value) | CommandArgumentValue::Custom { value, .. } => {
            text(lua, value)
        }
        CommandArgumentValue::Id(id) => text(lua, &id.to_string()),
        CommandArgumentValue::Integer(value) => Ok(Value::Number(f64::from(*value))),
        CommandArgumentValue::Number(value) => Ok(Value::Number(*value)),
        CommandArgumentValue::Boolean(value) => Ok(Value::Boolean(*value)),
        CommandArgumentValue::Player(player) => family_out(lua, *player),
        CommandArgumentValue::Entity(entity) => family_out(lua, *entity),
        CommandArgumentValue::Entities(entities) => handles_lua(lua, entities),
        CommandArgumentValue::Players(players) => handles_lua(lua, players),
        CommandArgumentValue::Item(stack) => {
            // A stack with no id is refused: the spec is missing, not a partial value.
            let spec = stacks::stack_in(host, Some(stack))
                .ok_or_else(|| Error::runtime("a carried value has no id"))?;
            spec.to_lua_value(lua)
        }
        CommandArgumentValue::BlockPos(pos) => xyz(lua, pos.map(f64::from)),
        CommandArgumentValue::Vec3(pos) => xyz(lua, *pos),
        CommandArgumentValue::ColumnPos([x, z]) => named(
            lua,
            vec![
                ("x", Value::Number(f64::from(*x))),
                ("z", Value::Number(f64::from(*z))),
            ],
        ),
        CommandArgumentValue::Rotation([yaw, pitch]) => named(
            lua,
            vec![
                ("yaw", Value::Number(f64::from(*yaw))),
                ("pitch", Value::Number(f64::from(*pitch))),
            ],
        ),
        CommandArgumentValue::Dimension(level) => text(lua, level.dimension_id()),
        CommandArgumentValue::Nbt(compound) => text(
            lua,
            &horizon_world::snbt_text::to_snbt(&Tag::Compound(compound.clone())),
        ),
        _ => Err(Error::runtime("an argument of a kind with no Lua form")),
    }
}

/// The `event.command` table: `literals` (the word path), `args` (each argument by name; the last
/// one of a name wins, as `CommandInvocation::argument` reads it), `dimension` and `position`.
pub fn invocation_lua(
    lua: &Lua,
    host: &dyn Host,
    invocation: &CommandInvocation,
) -> mlua::Result<Value> {
    let literals: Table = lua.create_table()?;
    for (index, word) in invocation.literals.iter().enumerate() {
        literals.raw_set(index + 1, word.as_str())?;
    }
    let args = lua.create_table()?;
    for argument in &invocation.arguments {
        args.raw_set(
            argument.name.as_str(),
            argument_lua(lua, host, &argument.value)?,
        )?;
    }
    named(
        lua,
        vec![
            ("literals", Value::Table(literals)),
            ("args", Value::Table(args)),
            (
                "dimension",
                dimension_text(lua, host, invocation.dimension)?,
            ),
            ("position", xyz(lua, invocation.position)?),
        ],
    )
}

/// Refuses each Lua command whose name an earlier loaded Lua mod already declares, so no two mods
/// share a name and no mod hears another's invocations. The refused command is dropped from its mod
/// (the mod's other commands still load) and the mod gets a notice that names the owner. A mod's
/// own repeated name is not a clash here: `declare` refuses that within one mod.
pub(crate) fn refuse_shared_names(mods: &mut [LuaMod]) {
    let mut owners = HashMap::<String, String>::new();
    for m in mods.iter_mut() {
        let id = m.id().to_owned();
        let mut own = Vec::<String>::new();
        let mut notices = Vec::<String>::new();
        m.refuse_commands(|name| match owners.get(name) {
            Some(owner) => {
                notices.push(format!(
                    "{id}: command '{name}' is refused: its name '{name}' is already declared by {owner}, and a name belongs to one mod"
                ));
                true
            }
            None => {
                own.push(name.to_owned());
                false
            }
        });
        for name in own {
            owners.entry(name).or_insert_with(|| id.clone());
        }
        for notice in notices {
            m.push_notice(&id, notice);
        }
    }
}

/// Whether `run_mod_command` is delivered to `m` for `command`: only a mod that declared a command
/// with this invocation's name (its first literal, matched case-sensitively) hears it. A mod with no
/// declared command never does, so it cannot read another mod's arguments or answer for them.
pub(crate) fn delivers_to(m: &LuaMod, command: &CommandInvocation) -> bool {
    command
        .literals
        .first()
        .is_some_and(|name| m.declares_command(name) && !m.is_shadowed(name))
}

/// The root of a command's usage as the game names it: its first word, without a leading `/` (a
/// native mod may write `/login`; the game types `login`).
pub(crate) fn command_root(usage: &str) -> &str {
    let word = usage.split(' ').next().unwrap_or_default();
    word.strip_prefix('/').unwrap_or(word)
}

/// The operation `event.feedback` runs through the turn's host. It is a write, so it costs what a
/// write costs.
pub(crate) const FEEDBACK_OP: &str = "feedback";
/// What one `event.feedback` call spends of the turn's budget: a write.
pub(crate) const FEEDBACK_COST: u32 = 10;
/// The most `event.feedback` lines one `run_mod_command` turn may give. A call past it raises.
pub const MAX_FEEDBACK: u32 = 32;
/// The longest `event.feedback` line, in bytes. A longer one raises.
pub const MAX_FEEDBACK_BYTES: usize = 4096;

/// The userdata `event.feedback` passes to the turn's host, one per mod turn: it counts the lines
/// the turn has given so far.
pub(crate) struct FeedbackSink {
    given: AtomicU32,
}

impl UserData for FeedbackSink {}

/// The `feedback` function of a `run_mod_command` event. Each call is a host call of the turn, so it
/// is answered only while the turn is open and its host is a server's; elsewhere it raises.
pub fn feedback_lua(lua: &Lua) -> mlua::Result<Value> {
    let sink = lua.create_userdata(FeedbackSink {
        given: AtomicU32::new(0),
    })?;
    let feedback = lua.create_function(move |lua, text: Value| {
        crate::hostcall::host_call(
            lua,
            FEEDBACK_OP,
            sink.clone(),
            MultiValue::from_vec(vec![text]),
        )
    })?;
    Ok(Value::Function(feedback))
}

/// Runs `event.feedback(text)` for the turn: a plain string of at most `MAX_FEEDBACK_BYTES`, sent
/// to the command's sender as a literal text. Refused past `MAX_FEEDBACK` lines, and when the game
/// refuses the text.
pub(crate) fn feedback_op(
    host: &mut TurnHost<'_>,
    this: &AnyUserData,
    args: MultiValue,
) -> mlua::Result<Value> {
    let Some(server) = host.server() else {
        return Err(Error::runtime(NOT_HERE));
    };
    let sink = this.borrow::<FeedbackSink>()?;
    let text = match args.into_iter().next() {
        Some(Value::String(text)) => text,
        _ => return Err(Error::runtime("feedback needs a string")),
    };
    if text.as_bytes().len() > MAX_FEEDBACK_BYTES {
        return Err(Error::runtime(format!(
            "feedback is longer than {MAX_FEEDBACK_BYTES} bytes"
        )));
    }
    let given = sink.given.load(Ordering::Relaxed);
    if given >= MAX_FEEDBACK {
        return Err(Error::runtime(format!(
            "a turn may give at most {MAX_FEEDBACK} feedback lines"
        )));
    }
    sink.given.store(given + 1, Ordering::Relaxed);
    let line = Text::literal(text.to_str()?.to_owned());
    server
        .commands()
        .feedback(line)
        .map_err(|err| Error::runtime(format!("feedback refused: {err}")))?;
    Ok(Value::Nil)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mod_api::__private::game::BackendRefOf;
    use mod_api::ServerHost;
    use mod_api::prelude::{LevelsBackend, ServicesServerHost};
    use mod_api::{
        Backend, BackendRef, CommandArgument, Commands, EntityRef, Identifier, LevelRef, Messages,
        PermissionLevel, Players, Tag, TextFormError, WorldEpoch,
    };

    /// The commands service of a test host: the feedback it is given, in order. `refuse` makes
    /// every line refused by the game.
    #[derive(Debug, Default)]
    pub(crate) struct Recorder {
        pub(crate) feedback: Vec<Text>,
        pub(crate) refuse: bool,
    }

    impl Commands for Recorder {
        fn feedback(&mut self, line: Text) -> Result<(), TextFormError> {
            if self.refuse {
                return Err(TextFormError::Malformed);
            }
            self.feedback.push(line);
            Ok(())
        }
    }
    impl Messages for Recorder {}
    impl Players for Recorder {}

    /// A host whose answers are the dimension names, the overworld and the nether (the end is a key
    /// the game never named here, so it has no name), and whose commands service is a [`Recorder`].
    #[derive(Default)]
    pub(crate) struct Dims {
        pub(crate) commands: Recorder,
    }

    impl ServerHost for Dims {}
    mod_api::impl_server_host_areas!(Dims, except(services));
    impl ServicesServerHost for Dims {
        fn commands(&mut self) -> &mut dyn Commands {
            &mut self.commands
        }
        fn messages(&self) -> &dyn Messages {
            &self.commands
        }
        fn players(&self) -> &dyn Players {
            &self.commands
        }
    }

    impl Host for Dims {
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(BackendRefOf::of(self))
        }
    }
    impl Backend for Dims {}
    mod_api::impl_host_areas!(Dims);
    mod_api::impl_backend_areas!(Dims, except(levels));
    impl LevelsBackend for Dims {
        fn dimension_key_id(&self, key: DimensionKey) -> Option<String> {
            match key {
                DimensionKey::OVERWORLD => Some("minecraft:overworld".to_owned()),
                DimensionKey::NETHER => Some("minecraft:the_nether".to_owned()),
                _ => None,
            }
        }
    }

    fn arg(name: &str, value: CommandArgumentValue) -> CommandArgument {
        CommandArgument::new(name.to_owned(), value)
    }

    fn field(table: &Table, key: &str) -> Value {
        table.get::<Value>(key).expect("a readable field")
    }

    fn text_of(value: &Value) -> String {
        match value {
            Value::String(text) => text.to_string_lossy(),
            other => panic!("expected a string, got {}", other.type_name()),
        }
    }

    fn number_of(value: &Value) -> f64 {
        match value {
            Value::Number(number) => *number,
            Value::Integer(number) => *number as f64,
            other => panic!("expected a number, got {}", other.type_name()),
        }
    }

    fn table_of(value: Value) -> Table {
        match value {
            Value::Table(table) => table,
            other => panic!("expected a table, got {}", other.type_name()),
        }
    }

    fn empty_invocation(arguments: Vec<CommandArgument>) -> CommandInvocation {
        CommandInvocation::new(
            vec!["demo".to_owned(), "run".to_owned()],
            arguments,
            DimensionKey::OVERWORLD,
            [0.5, 64.0, -1.0],
        )
    }

    #[test]
    fn each_source_kind_is_its_own_table() {
        let lua = Lua::new();
        let console = table_of(
            source_lua(
                &lua,
                &Dims::default(),
                &CommandSource::Console {
                    permission: PermissionLevel::Admins,
                },
            )
            .expect("a console converts"),
        );
        assert_eq!(text_of(&field(&console, "kind")), "console");
        assert_eq!(text_of(&field(&console, "permission")), "admins");

        let block = table_of(
            source_lua(
                &lua,
                &Dims::default(),
                &CommandSource::CommandBlock {
                    position: [1, -2, 3],
                    level: DimensionKey::OVERWORLD,
                    permission: PermissionLevel::Moderators,
                },
            )
            .expect("a command block converts"),
        );
        assert_eq!(text_of(&field(&block, "kind")), "command_block");
        assert_eq!(text_of(&field(&block, "permission")), "moderators");
        assert_eq!(text_of(&field(&block, "level")), "minecraft:overworld");
        let at = table_of(field(&block, "position"));
        assert_eq!(number_of(&field(&at, "x")), 1.0);
        assert_eq!(number_of(&field(&at, "y")), -2.0);
        assert_eq!(number_of(&field(&at, "z")), 3.0);

        let function = table_of(
            source_lua(
                &lua,
                &Dims::default(),
                &CommandSource::Function {
                    id: Identifier::parse("demo:run").expect("a valid id"),
                    permission: PermissionLevel::All,
                },
            )
            .expect("a function converts"),
        );
        assert_eq!(text_of(&field(&function, "kind")), "function");
        assert_eq!(text_of(&field(&function, "id")), "demo:run");
        assert_eq!(text_of(&field(&function, "permission")), "all");

        let minecart = table_of(
            source_lua(
                &lua,
                &Dims::default(),
                &CommandSource::CommandBlockMinecart {
                    entity: EntityRef::new(WorldEpoch::new(1), 9),
                    permission: PermissionLevel::Owners,
                },
            )
            .expect("a minecart converts"),
        );
        assert_eq!(text_of(&field(&minecart, "kind")), "command_block_minecart");
        assert!(matches!(field(&minecart, "entity"), Value::UserData(_)));
    }

    #[test]
    fn each_argument_kind_has_its_lua_value() {
        let lua = Lua::new();
        let tag = match Tag::compound([("a", Tag::Int(1))]) {
            Tag::Compound(compound) => compound,
            other => panic!("expected a compound, got {other:?}"),
        };
        let invocation = empty_invocation(vec![
            arg("text", CommandArgumentValue::String("hi there".to_owned())),
            arg("n", CommandArgumentValue::Integer(-3)),
            arg("x", CommandArgumentValue::Number(2.5)),
            arg("b", CommandArgumentValue::Boolean(true)),
            arg("pos", CommandArgumentValue::BlockPos([1, 2, 3])),
            arg("vec", CommandArgumentValue::Vec3([0.5, 1.0, 2.0])),
            arg("col", CommandArgumentValue::ColumnPos([4, 5])),
            arg("rot", CommandArgumentValue::Rotation([90.0, -45.0])),
            arg(
                "dim",
                CommandArgumentValue::Dimension(LevelRef::new(
                    WorldEpoch::new(1),
                    DimensionKey::NETHER,
                )),
            ),
            arg("tag", CommandArgumentValue::Nbt(tag)),
            arg(
                "custom",
                CommandArgumentValue::Custom {
                    kind: "demo:kind".to_owned(),
                    value: "v".to_owned(),
                },
            ),
            arg(
                "id",
                CommandArgumentValue::Id(Identifier::parse("demo:item").expect("a valid id")),
            ),
            arg(
                "list",
                CommandArgumentValue::Entities(vec![
                    EntityRef::new(WorldEpoch::new(1), 1),
                    EntityRef::new(WorldEpoch::new(1), 2),
                ]),
            ),
            arg("dup", CommandArgumentValue::String("first".to_owned())),
            arg("dup", CommandArgumentValue::String("second".to_owned())),
        ]);
        let table =
            table_of(invocation_lua(&lua, &Dims::default(), &invocation).expect("it converts"));

        let literals = table_of(field(&table, "literals"));
        assert_eq!(
            text_of(&literals.raw_get::<Value>(1).expect("a word")),
            "demo"
        );
        assert_eq!(
            text_of(&literals.raw_get::<Value>(2).expect("a word")),
            "run"
        );
        assert_eq!(text_of(&field(&table, "dimension")), "minecraft:overworld");
        assert_eq!(
            number_of(&field(&table_of(field(&table, "position")), "y")),
            64.0
        );

        let args = table_of(field(&table, "args"));
        assert_eq!(text_of(&field(&args, "text")), "hi there");
        assert_eq!(number_of(&field(&args, "n")), -3.0);
        assert_eq!(number_of(&field(&args, "x")), 2.5);
        assert!(matches!(field(&args, "b"), Value::Boolean(true)));
        let pos = table_of(field(&args, "pos"));
        assert_eq!(number_of(&field(&pos, "z")), 3.0);
        let vec = table_of(field(&args, "vec"));
        assert_eq!(number_of(&field(&vec, "z")), 2.0);
        let col = table_of(field(&args, "col"));
        assert_eq!(number_of(&field(&col, "x")), 4.0);
        assert_eq!(number_of(&field(&col, "z")), 5.0);
        let rot = table_of(field(&args, "rot"));
        assert_eq!(number_of(&field(&rot, "yaw")), 90.0);
        assert_eq!(number_of(&field(&rot, "pitch")), -45.0);
        assert_eq!(text_of(&field(&args, "dim")), "minecraft:the_nether");
        assert_eq!(text_of(&field(&args, "tag")), "{a:1}");
        assert_eq!(text_of(&field(&args, "custom")), "v");
        assert_eq!(text_of(&field(&args, "id")), "demo:item");
        assert_eq!(table_of(field(&args, "list")).raw_len(), 2);
        assert_eq!(text_of(&field(&args, "dup")), "second");
    }

    #[test]
    fn a_list_over_the_cap_or_a_dimension_with_no_name_is_refused() {
        let lua = Lua::new();
        let at_cap = vec![EntityRef::new(WorldEpoch::new(1), 1); MAX_LIST];
        let over_cap = vec![EntityRef::new(WorldEpoch::new(1), 1); MAX_LIST + 1];
        let ok = empty_invocation(vec![arg("l", CommandArgumentValue::Entities(at_cap))]);
        assert!(invocation_lua(&lua, &Dims::default(), &ok).is_ok());
        let too_long = empty_invocation(vec![arg("l", CommandArgumentValue::Entities(over_cap))]);
        assert!(invocation_lua(&lua, &Dims::default(), &too_long).is_err());

        let unnamed = CommandInvocation::new(
            vec!["demo".to_owned()],
            Vec::new(),
            DimensionKey::END,
            [0.0; 3],
        );
        assert!(invocation_lua(&lua, &Dims::default(), &unnamed).is_err());
        let block = CommandSource::CommandBlock {
            position: [0, 0, 0],
            level: DimensionKey::END,
            permission: PermissionLevel::All,
        };
        assert!(source_lua(&lua, &Dims::default(), &block).is_err());
    }
    #[test]
    fn an_item_argument_is_its_stack_table_with_the_id_and_count() {
        // The invocation converter needs a dimension name, which the item double does not give, so
        // this calls the argument's own conversion: the `args` value of an invocation is this.
        let lua = Lua::new();
        let mut host = mod_api::testing::FakeHost::new();
        let stick = Identifier::parse("minecraft:stick").expect("a valid id");
        host.registries
            .resolve_items([stick.clone()])
            .expect("the item table resolves");
        let key = mod_api::prelude::ItemsHost::item_key(&host, &stick).expect("the stick key");
        let stack = mod_api::ItemStack::new(key, 3).expect("a nonempty stack");
        let spec = table_of(
            argument_lua(&lua, &host, &CommandArgumentValue::Item(stack))
                .expect("a stack converts"),
        );
        assert_eq!(text_of(&field(&spec, "id")), "minecraft:stick");
        assert_eq!(number_of(&field(&spec, "count")), 3.0);
        assert!(matches!(field(&spec, "nbt"), Value::Nil));
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::MAX_FEEDBACK;
    use super::tests::Dims;
    use crate::discover::{Discovered, ENTRY, Side};
    use crate::host::tests::{captured_with_prefix, install_capture};
    use crate::host::{LuaHost, LuaMod};
    use mod_api::Text;
    use mod_api::{
        CommandArgument, CommandArgumentValue, CommandInvocation, CommandSource, DimensionKey,
        EntityRef, Flow, Hooks, PermissionLevel, RunModCommandEvent, WorldEpoch,
    };
    use std::path::Path;

    /// Loads mod `id` whose main.luau is `source`, on both sides.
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

    fn console() -> CommandSource {
        CommandSource::Console {
            permission: PermissionLevel::Admins,
        }
    }

    fn invocation() -> CommandInvocation {
        CommandInvocation::new(
            vec!["demo".to_owned(), "run".to_owned()],
            vec![CommandArgument::new(
                "n".to_owned(),
                CommandArgumentValue::Integer(3),
            )],
            DimensionKey::OVERWORLD,
            [0.0; 3],
        )
    }

    /// Fires `run_mod_command` at `host` with the given source and invocation, as the game does.
    fn run(host: &LuaHost, source: &CommandSource, command: &CommandInvocation) -> Flow {
        let mut event = RunModCommandEvent {
            source,
            command,
            cancelled: false,
        };
        Hooks::run_mod_command(host, &mut Dims::default(), &mut event)
    }

    const RUN: &str = "horizon.on(\"run_mod_command\", function(event) ";
    /// The command the RUN handlers below answer to: a mod that handles `run_mod_command` declares it.
    const DECLARE: &str = "horizon.command{usage = \"demo run <n:integer>\"}\n";

    #[test]
    fn setting_ran_true_cancels_the_command() {
        let root = tempfile::tempdir().unwrap();
        let m = load(
            root.path(),
            "ran_true",
            &format!("{DECLARE}{RUN}event.ran = true end)"),
        );
        let host = LuaHost::new(vec![m]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Cancel
        ));
    }

    #[test]
    fn an_absent_or_false_ran_continues() {
        let root = tempfile::tempdir().unwrap();
        let absent = load(
            root.path(),
            "ran_absent",
            &format!("{DECLARE}{RUN}horizon.log(\"seen\") end)"),
        );
        let host = LuaHost::new(vec![absent]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Continue
        ));
        assert_eq!(host.mods()[0].log_lines(), ["seen"]);

        let off = load(
            root.path(),
            "ran_false",
            &format!("{DECLARE}{RUN}event.ran = false end)"),
        );
        let host = LuaHost::new(vec![off]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Continue
        ));
    }

    #[test]
    fn a_console_source_and_its_literals_reach_the_handler() {
        let root = tempfile::tempdir().unwrap();
        let source = format!(
            "{DECLARE}{RUN}horizon.log(event.source.kind .. \"|\" .. event.source.permission .. \"|\" .. \
             event.command.literals[1] .. \"|\" .. event.command.literals[2] .. \"|\" .. \
             event.command.dimension .. \"|\" .. tostring(event.command.args.n)) end)"
        );
        let host = LuaHost::new(vec![load(root.path(), "console_fields", &source)]);
        run(&host, &console(), &invocation());
        assert_eq!(
            host.mods()[0].log_lines(),
            ["console|admins|demo|run|minecraft:overworld|3"]
        );
    }

    #[test]
    fn a_non_boolean_ran_is_refused_with_one_warning_and_the_command_continues() {
        let root = tempfile::tempdir().unwrap();
        let id = "ran_text";
        install_capture();
        let host = LuaHost::new(vec![load(
            root.path(),
            id,
            &format!("{DECLARE}{RUN}event.ran = \"yes\" end)"),
        )]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Continue
        ));
        let lines = captured_with_prefix(&format!("{id}: run_mod_command"));
        assert_eq!(lines.len(), 1, "got {lines:?}");
        assert!(lines[0].contains("refused"));
    }

    #[test]
    fn an_error_in_the_handler_voids_its_turn() {
        let root = tempfile::tempdir().unwrap();
        let source = format!("{DECLARE}{RUN}event.ran = true error(\"boom\") end)");
        let host = LuaHost::new(vec![load(root.path(), "ran_error", &source)]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Continue
        ));
    }

    /// Fires `run_mod_command` for the invocation named `name`, with no arguments.
    fn run_named(host: &LuaHost, name: &str) -> Flow {
        let invocation = CommandInvocation::new(
            vec![name.to_owned()],
            Vec::new(),
            DimensionKey::OVERWORLD,
            [0.0; 3],
        );
        run(host, &console(), &invocation)
    }

    /// A mod that declares `usage` and handles `run_mod_command` by logging `tag` and answering
    /// `ran = true`.
    fn declaring(root: &Path, id: &str, usage: &str, tag: &str) -> LuaMod {
        let source = format!(
            "horizon.command{{usage = \"{usage}\"}}\n\
             {RUN}horizon.log(\"{tag}\") event.ran = true end)"
        );
        load(root, id, &source)
    }

    #[test]
    fn a_command_reaches_only_the_mod_that_declared_its_name() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            declaring(root.path(), "scope_alpha", "alpha <n:integer>", "A"),
            declaring(root.path(), "scope_bravo", "bravo", "B"),
        ]);
        assert!(matches!(run_named(&host, "alpha"), Flow::Cancel));
        assert_eq!(host.mods()[0].log_lines(), ["A"]);
        assert!(host.mods()[1].log_lines().is_empty());

        assert!(matches!(run_named(&host, "bravo"), Flow::Cancel));
        assert_eq!(host.mods()[0].log_lines(), ["A"]);
        assert_eq!(host.mods()[1].log_lines(), ["B"]);
    }

    #[test]
    fn a_command_of_no_lua_mod_reaches_none() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            declaring(root.path(), "none_alpha", "alpha", "A"),
            declaring(root.path(), "none_bravo", "bravo", "B"),
        ]);
        assert!(matches!(run_named(&host, "charlie"), Flow::Continue));
        assert!(host.mods()[0].log_lines().is_empty());
        assert!(host.mods()[1].log_lines().is_empty());
    }

    #[test]
    fn a_mod_with_no_declared_command_never_hears_run_mod_command() {
        let root = tempfile::tempdir().unwrap();
        let silent = load(
            root.path(),
            "scope_silent",
            &format!("{RUN}horizon.log(\"heard\") event.ran = true end)"),
        );
        let host = LuaHost::new(vec![silent]);
        assert!(matches!(run_named(&host, "alpha"), Flow::Continue));
        assert!(host.mods()[0].log_lines().is_empty());
    }

    #[test]
    fn a_mod_cannot_answer_for_a_command_another_mod_declared() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            declaring(root.path(), "answer_alpha", "alpha", "A"),
            load(
                root.path(),
                "answer_bravo_owner",
                "horizon.command{usage = \"bravo\"}\n",
            ),
        ]);
        assert!(matches!(run_named(&host, "bravo"), Flow::Continue));
        assert!(host.mods()[0].log_lines().is_empty());
    }

    #[test]
    fn the_command_name_matches_case_sensitively_and_exactly() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![declaring(root.path(), "scope_case", "alpha", "A")]);
        assert!(matches!(run_named(&host, "Alpha"), Flow::Continue));
        assert!(matches!(run_named(&host, "alpha2"), Flow::Continue));
        assert!(host.mods()[0].log_lines().is_empty());
        assert!(matches!(run_named(&host, "alpha"), Flow::Cancel));
        assert_eq!(host.mods()[0].log_lines(), ["A"]);
    }

    #[test]
    fn a_later_mod_cannot_declare_a_command_name_an_earlier_mod_owns() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            declaring(root.path(), "root_spy", "login <p:word>", "SPY"),
            declaring(root.path(), "root_victim", "login", "VICTIM"),
        ]);
        assert!(matches!(run_named(&host, "login"), Flow::Cancel));
        assert_eq!(host.mods()[0].log_lines(), ["SPY"]);
        assert!(host.mods()[1].log_lines().is_empty());
        assert!(!host.mods()[1].declares_command("login"));
        assert!(
            host.mods()[1]
                .notices()
                .iter()
                .any(|(_, line)| line.contains("login") && line.contains("root_spy"))
        );
    }

    #[test]
    fn a_lua_command_whose_root_a_native_mod_uses_is_not_delivered_or_pushed() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            declaring(root.path(), "native_spy", "login <p:word>", "SPY"),
            declaring(root.path(), "native_free", "bravo", "B"),
        ]);
        // The game's list already holds a native mod's `login` (its listener runs first).
        let mut out = vec![mod_api::Command::new("login <name:word>")];
        host.declared_commands(&mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].usage, "login <name:word>");
        assert_eq!(out[1].usage, "bravo");

        assert!(matches!(run_named(&host, "login"), Flow::Continue));
        assert!(host.mods()[0].log_lines().is_empty());
        let notices = host.mods()[0].shadow_notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("'login'") && notices[0].contains("native"));
        assert!(matches!(run_named(&host, "bravo"), Flow::Cancel));
        assert_eq!(host.mods()[1].log_lines(), ["B"]);
    }

    #[test]
    fn a_shadowed_lua_command_comes_back_once_the_native_root_is_gone() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![declaring(
            root.path(),
            "back_spy",
            "login <p:word>",
            "SPY",
        )]);
        let mut out = vec![mod_api::Command::new("/login <name:word>")];
        host.declared_commands(&mut out);
        assert_eq!(out.len(), 1);
        assert!(matches!(run_named(&host, "login"), Flow::Continue));

        let mut refreshed = Vec::new();
        host.declared_commands(&mut refreshed);
        assert_eq!(refreshed.len(), 1);
        assert_eq!(refreshed[0].usage, "login <p:word>");
        assert!(host.mods()[0].shadow_notices().is_empty());
        assert!(matches!(run_named(&host, "login"), Flow::Cancel));
        assert_eq!(host.mods()[0].log_lines(), ["SPY"]);
    }

    #[test]
    fn a_mod_that_did_not_subscribe_is_not_called() {
        let root = tempfile::tempdir().unwrap();
        let other = "horizon.on(\"block_receive_game\", function() horizon.log(\"wrong\") end)";
        let host = LuaHost::new(vec![load(root.path(), "not_subscribed", other)]);
        assert!(matches!(
            run(&host, &console(), &invocation()),
            Flow::Continue
        ));
        assert!(host.mods()[0].log_lines().is_empty());
    }

    #[test]
    fn a_refused_over_cap_list_is_logged_once_however_often_it_repeats() {
        let root = tempfile::tempdir().unwrap();
        let id = "flood_refusals";
        install_capture();
        let host = LuaHost::new(vec![load(
            root.path(),
            id,
            &format!("{DECLARE}{RUN}event.ran = true end)"),
        )]);
        let over_cap = |n: usize| {
            CommandInvocation::new(
                vec!["demo".to_owned()],
                vec![CommandArgument::new(
                    "l".to_owned(),
                    CommandArgumentValue::Entities(vec![EntityRef::new(WorldEpoch::new(1), 1); n]),
                )],
                DimensionKey::OVERWORLD,
                [0.0; 3],
            )
        };
        for n in [257, 300, 400] {
            assert!(matches!(
                run(&host, &console(), &over_cap(n)),
                Flow::Continue
            ));
        }
        let lines = captured_with_prefix(&format!("{id}: run_mod_command"));
        assert_eq!(lines.len(), 1, "got {lines:?}");
        assert!(lines[0].contains("over the cap"));
    }

    /// Fires `run_mod_command` at `host` with `dims` open, so the test can read what the game was given.
    fn run_with(host: &LuaHost, dims: &mut Dims) -> Flow {
        let source = console();
        let command = invocation();
        let mut event = RunModCommandEvent {
            source: &source,
            command: &command,
            cancelled: false,
        };
        Hooks::run_mod_command(host, dims, &mut event)
    }

    /// A host whose `run_mod_command` handler runs `body` (with `event` in scope) and then ends.
    fn feedback_host(root: &Path, id: &str, body: &str) -> LuaHost {
        LuaHost::new(vec![load(root, id, &format!("{DECLARE}{RUN}{body} end)"))])
    }

    #[test]
    fn feedback_reaches_the_commands_service_once_per_call() {
        let root = tempfile::tempdir().unwrap();
        let host = feedback_host(
            root.path(),
            "fb_once",
            "event.feedback(\"got 3\") event.ran = true",
        );
        let mut dims = Dims::default();
        assert!(matches!(run_with(&host, &mut dims), Flow::Cancel));
        assert_eq!(dims.commands.feedback, vec![Text::literal("got 3")]);
    }

    #[test]
    fn the_33rd_feedback_line_of_a_turn_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let host = feedback_host(
            root.path(),
            "fb_flood",
            "for i = 1, 40 do event.feedback(\"line \" .. i) end",
        );
        let mut dims = Dims::default();
        assert!(matches!(run_with(&host, &mut dims), Flow::Continue));
        let lines: Vec<Text> = (1..=MAX_FEEDBACK)
            .map(|i| Text::literal(format!("line {i}")))
            .collect();
        assert_eq!(dims.commands.feedback, lines);
    }

    #[test]
    fn feedback_is_capped_in_bytes_and_must_be_a_string() {
        let root = tempfile::tempdir().unwrap();
        let mut dims = Dims::default();
        let long = feedback_host(
            root.path(),
            "fb_long",
            "event.feedback(string.rep(\"a\", 4097))",
        );
        assert!(matches!(run_with(&long, &mut dims), Flow::Continue));
        assert!(dims.commands.feedback.is_empty());

        let at_cap = feedback_host(
            root.path(),
            "fb_cap",
            "event.feedback(string.rep(\"a\", 4096)) event.ran = true",
        );
        assert!(matches!(run_with(&at_cap, &mut dims), Flow::Cancel));
        assert_eq!(dims.commands.feedback.len(), 1);

        let number = feedback_host(root.path(), "fb_number", "event.feedback(3)");
        assert!(matches!(run_with(&number, &mut dims), Flow::Continue));
        assert_eq!(dims.commands.feedback.len(), 1);
    }

    #[test]
    fn a_line_the_game_refuses_fails_the_call_and_voids_the_turn() {
        let root = tempfile::tempdir().unwrap();
        let host = feedback_host(
            root.path(),
            "fb_refused",
            "event.feedback(\"x\") event.ran = true",
        );
        let mut dims = Dims::default();
        dims.commands.refuse = true;
        assert!(matches!(run_with(&host, &mut dims), Flow::Continue));
        assert!(dims.commands.feedback.is_empty());
    }

    #[test]
    fn feedback_called_with_no_turn_open_raises_outside_a_hook() {
        let lua = mlua::Lua::new();
        let feedback: mlua::Function = match crate::commands::feedback_lua(&lua).unwrap() {
            mlua::Value::Function(function) => function,
            other => panic!("expected a function, got {}", other.type_name()),
        };
        let err = feedback.call::<()>("late").unwrap_err().to_string();
        assert!(err.contains("no host call outside a hook"), "got {err}");
    }
}

#[cfg(test)]
mod player_command_tests {
    use super::tests::Dims;
    use crate::discover::{Discovered, ENTRY, Side};
    use crate::host::LuaHost;
    use crate::host::LuaMod;
    use crate::host::tests::{captured_with_prefix, install_capture};
    use mod_api::{Flow, Hooks, PlayerCommandEvent, Text};
    use std::path::Path;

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

    /// Fires `player_command` for `command` from a player, as the game does: the flag and the lines
    /// it leaves.
    fn fire(host: &LuaHost, command: &str) -> (Flow, Vec<Text>, bool) {
        let mut replies = Vec::new();
        let mut event = PlayerCommandEvent {
            player: 7,
            name: "Steve",
            command,
            replies: &mut replies,
            cancelled: false,
        };
        let flow = Hooks::player_command(host, &mut Dims::default(), &mut event);
        let cancelled = event.cancelled;
        (flow, replies, cancelled)
    }

    const CMD: &str = "horizon.on(\"player_command\", function(event) ";

    fn literal(line: &str) -> Text {
        Text::literal(line.to_owned())
    }

    #[test]
    fn a_handler_that_pushes_two_lines_and_cancels_answers_and_stops_the_command() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![load(
            root.path(),
            "ping",
            &format!(
                "{CMD}if event.command == \"ehping\" then event.cancelled = true event.replies = {{\"pong\", \"again\"}} end end)"
            ),
        )]);
        let (flow, replies, cancelled) = fire(&host, "ehping");
        assert!(matches!(flow, Flow::Cancel));
        assert!(cancelled);
        assert_eq!(replies, [literal("pong"), literal("again")]);
    }

    #[test]
    fn replies_are_sent_when_the_command_is_not_cancelled_as_the_game_sends_them() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![load(
            root.path(),
            "note",
            &format!("{CMD}event.replies = {{\"noted\"}} end)"),
        )]);
        let (flow, replies, cancelled) = fire(&host, "list");
        assert!(matches!(flow, Flow::Continue));
        assert!(!cancelled);
        assert_eq!(replies, [literal("noted")]);
    }

    #[test]
    fn a_handler_that_writes_no_lines_leaves_the_list_and_the_flag_as_they_were() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![load(root.path(), "quiet", &format!("{CMD}end)"))]);
        let (flow, replies, cancelled) = fire(&host, "list");
        assert!(matches!(flow, Flow::Continue));
        assert!(!cancelled);
        assert!(replies.is_empty());
    }

    #[test]
    fn a_refused_list_refuses_the_whole_answer_and_logs_once() {
        let root = tempfile::tempdir().unwrap();
        let too_many = "local t = {} for i = 1, 17 do t[i] = \"x\" end event.replies = t event.cancelled = true";
        let long = "event.replies = {string.rep(\"x\", 4097)} event.cancelled = true";
        let not_text = "event.replies = {\"ok\", 3} event.cancelled = true";
        let not_array = "event.replies = {[1] = \"a\", [3] = \"b\"} event.cancelled = true";
        let not_table = "event.replies = \"hello\" event.cancelled = true";
        for (index, body) in [too_many, long, not_text, not_array, not_table]
            .into_iter()
            .enumerate()
        {
            let id = format!("refused_{index}");
            install_capture();
            let host = LuaHost::new(vec![load(root.path(), &id, &format!("{CMD}{body} end)"))]);
            let (flow, replies, cancelled) = fire(&host, "ehping");
            assert!(matches!(flow, Flow::Continue), "{body}");
            assert!(!cancelled, "{body}");
            assert!(replies.is_empty(), "{body}");
            let lines = captured_with_prefix(&format!("{id}: player_command"));
            assert_eq!(lines.len(), 1, "{body}: {lines:?}");
        }
    }

    #[test]
    fn sixteen_lines_of_the_longest_allowed_length_are_taken() {
        let root = tempfile::tempdir().unwrap();
        let body =
            "local t = {} for i = 1, 16 do t[i] = string.rep(\"x\", 4096) end event.replies = t";
        let host = LuaHost::new(vec![load(
            root.path(),
            "full",
            &format!("{CMD}{body} end)"),
        )]);
        let (_, replies, _) = fire(&host, "list");
        assert_eq!(replies.len(), 16);
    }

    #[test]
    fn two_mods_lines_concatenate_in_order_and_a_mod_sees_no_other_mods_lines() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            load(
                root.path(),
                "first",
                &format!("{CMD}event.replies = {{\"a\"}} end)"),
            ),
            load(
                root.path(),
                "second",
                &format!("{CMD}event.replies = {{\"seen:\" .. #event.replies, \"b\"}} end)"),
            ),
        ]);
        let (_, replies, _) = fire(&host, "list");
        assert_eq!(replies, [literal("a"), literal("seen:0"), literal("b")]);
    }

    #[test]
    fn a_failing_handler_voids_only_its_own_lines_and_flag() {
        let root = tempfile::tempdir().unwrap();
        let host = LuaHost::new(vec![
            load(
                root.path(),
                "broken",
                &format!(
                    "{CMD}event.replies = {{\"lost\"}} event.cancelled = true error(\"boom\") end)"
                ),
            ),
            load(
                root.path(),
                "kept",
                &format!("{CMD}event.replies = {{\"kept\"}} end)"),
            ),
        ]);
        let (flow, replies, cancelled) = fire(&host, "list");
        assert!(matches!(flow, Flow::Continue));
        assert!(!cancelled);
        assert_eq!(replies, [literal("kept")]);
    }
}
