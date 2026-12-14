//! Mob goals (#74, B1): what a mod declares in the `goals` table of an entity part, what the game's
//! registration gets, what each goal call answers, and the shared time budget. The budget tests move a
//! clock by hand, so they never sleep; the one real-time test runs 1000 goals on the system clock.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mod_api::testing::FakeHost;
use mod_api::{
    EntityRef, Goal, GoalContext, GoalCxBackend, GoalFlags, GoalRegistrar, GoalRegistrarBackend,
    LegacyRandom, LivingRef, MobRef, MoveToPathError, PathNode, WorldEpoch,
};

use crate::declare::{self, GoalRecord};
use crate::discover::{Discovered, ENTRY, Side};
use crate::goal::add_declared_on;
use crate::goal_budget::{
    Budget, Clock, GOAL_RESERVE, GOAL_STRIKES, GOAL_WINDOW, GOAL_WINDOW_BUDGET,
};
use crate::host::tests::HANG_GUARD;
use crate::host::{LuaEntityPart, LuaMod, LuaPart};
use crate::state::new_state;

/// A clock the test moves by hand.
struct ManualClock(Mutex<Instant>);

impl ManualClock {
    fn new() -> Arc<ManualClock> {
        Arc::new(ManualClock(Mutex::new(Instant::now())))
    }
    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
}

/// The budget on a clock the test moves.
fn budget_on(clock: &Arc<ManualClock>) -> Arc<Budget> {
    Arc::new(Budget::new(clock.clone()))
}

/// Loads one mod `id` whose main.luau is `source`, from its own folder under `root`. The source's
/// `mymod:` names are the mod's own, so they are read in the namespace `id`.
fn load_one(root: &Path, id: &str, source: &str) -> LuaMod {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let source = source.replace("mymod:", &format!("{id}:"));
    std::fs::write(dir.join(ENTRY), source).unwrap();
    LuaMod::load(&Discovered {
        dir,
        id: id.to_owned(),
        version: "1".to_owned(),
        side: Side::Server,
    })
    .unwrap()
}

/// The declaration of `source` as the mod `mymod`, or the refusal.
fn declared(source: &str) -> Result<declare::Declaration, String> {
    let lua = new_state().unwrap();
    declare::declare(&lua, "mymod", source, "@lua-mods/test/main.luau", &|_| true)
}

/// One goal table: `name`, `priority`, and the handler bodies as `(name, body)` pairs.
fn goal(name: &str, priority: u8, handlers: &[(&str, &str)]) -> String {
    let mut out = format!("{{name = \"{name}\", priority = {priority}");
    for (hook, body) in handlers {
        out.push_str(&format!(", {hook} = function(e) {body} end"));
    }
    out.push('}');
    out
}

/// The mod `mymod`'s goal records, from its declaration.
fn records(source: &str) -> Vec<GoalRecord> {
    declared(source).unwrap().goals
}

/// The game's view of a mob being built: the goal selector's backend, which keeps what was added.
#[derive(Default)]
struct Registrar {
    goals: Vec<(i32, Box<dyn Goal>)>,
    clears: usize,
}

impl GoalRegistrarBackend for Registrar {
    fn add_goal(&mut self, priority: i32, goal: Box<dyn Goal>) {
        self.goals.push((priority, goal));
    }
    fn add_target_goal(&mut self, _priority: i32, _goal: Box<dyn Goal>) {}
    fn clear_goals(&mut self) {
        self.clears += 1;
        self.goals.clear();
    }
    fn clear_target_goals(&mut self) {}
    fn mob_id(&self) -> &str {
        "minecraft:zombie"
    }
}

/// The game's view of a goal's tick: one mob, the fake host, and no writes (every write is refused
/// here, and the Lua goal's own writes raise before they reach it).
struct Cx {
    host: FakeHost,
    mob: MobRef,
    random: LegacyRandom,
    /// The `GoalContext` operations the backend received, in order.
    calls: Vec<String>,
    /// Whether `move_to` panics (a backend that breaks).
    panics: bool,
}

impl Cx {
    fn new() -> Cx {
        Cx {
            host: FakeHost::new(),
            mob: MobRef::new(EntityRef::new(WorldEpoch::new(1), 7)),
            random: LegacyRandom::new(1),
            calls: Vec::new(),
            panics: false,
        }
    }

    /// A backend whose `move_to` panics.
    fn panicking() -> Cx {
        Cx {
            panics: true,
            ..Cx::new()
        }
    }
}

impl GoalCxBackend for Cx {
    fn host(&self) -> &dyn mod_api::Host {
        &self.host
    }
    fn mob(&self) -> MobRef {
        self.mob
    }
    fn random(&mut self) -> &mut LegacyRandom {
        &mut self.random
    }
    fn move_to(&mut self, at: [f64; 3], speed: f64) -> bool {
        if self.panics {
            panic!("the backend broke");
        }
        self.calls.push(format!("move_to {at:?} {speed}"));
        false
    }
    fn move_toward(&mut self, at: [f64; 3], speed: f64) -> bool {
        self.calls.push(format!("move_toward {at:?} {speed}"));
        true
    }
    fn move_to_path(&mut self, _path: Vec<PathNode>, _speed: f64) -> Result<(), MoveToPathError> {
        Err(MoveToPathError::Empty)
    }
    fn stop_navigation(&mut self) {
        self.calls.push("stop_navigation".to_owned());
    }
    fn look_at(&mut self, at: [f64; 3]) {
        self.calls.push(format!("look_at {at:?}"));
    }
    fn set_target(&mut self, target: Option<LivingRef>) -> bool {
        self.calls
            .push(format!("set_target {:?}", target.map(EntityRef::from)));
        false
    }
    fn jump(&mut self) {
        self.calls.push("jump".to_owned());
    }
}

/// The deadline of a turn that loops on purpose, for the tests that count its strikes. A turn is stopped
/// by the earlier of its own deadline and the call's 50 ms handler budget; a strike needs the turn's own
/// deadline to be the one that stops it, so this is shorter than the 50 ms. It is long enough for a
/// handler that answers at once to finish, even on a loaded machine (the real 1 ms is not).
const STRIKE_TURN: Duration = Duration::from_millis(10);

/// Sets this test's goal turn deadline (`None`: the real `GOAL_TURN_BUDGET`). Tests that check what a
/// turn answers or applies use a generous one, so a loaded machine cannot time them out; the deadline
/// tests and the tests that loop on purpose use the real one.
fn turn_deadline(limit: Option<Duration>) {
    crate::mob_turn::TURN_BUDGET_OVERRIDE.with(|cell| cell.set(limit));
}

/// The goals of one mob, built from the mod's entity part `index` (the part's `register_goals`).
/// Its turns get a generous deadline (see `turn_deadline`).
fn mob_goals(mods: &Arc<[LuaMod]>, budget: Arc<Budget>) -> Registrar {
    turn_deadline(Some(Duration::from_secs(2)));
    let mut registrar = Registrar::default();
    let mut goals = GoalRegistrar::new(&mut registrar);
    add_declared_on(mods, 0, "minecraft:zombie", &mut goals, budget);
    registrar
}

/// Asks goal `index` of `registrar` for `can_use` on `cx`.
fn can_use(registrar: &mut Registrar, index: usize, cx: &mut Cx) -> bool {
    let mut context = GoalContext::new(cx);
    registrar.goals[index].1.can_use(&mut context)
}

/// Asks goal `index` of `registrar` for `can_continue` on `cx`.
fn can_continue(registrar: &mut Registrar, index: usize, cx: &mut Cx) -> bool {
    let mut context = GoalContext::new(cx);
    registrar.goals[index].1.can_continue(&mut context)
}

/// Runs goal `index` of `registrar`'s `hook` (`start`, `tick` or `stop`) on `cx`.
fn run(registrar: &mut Registrar, index: usize, cx: &mut Cx, hook: &str) {
    let mut context = GoalContext::new(cx);
    let goal = &mut registrar.goals[index].1;
    match hook {
        "start" => goal.start(&mut context),
        "tick" => goal.tick(&mut context),
        "stop" => goal.stop(&mut context),
        other => panic!("no hook {other}"),
    }
}

/// The mod's log lines, as its goals wrote them.
fn lines(mods: &Arc<[LuaMod]>) -> Vec<String> {
    mods[0].log_lines()
}

/// A mod `id` with one goal `mymod:g` on `minecraft:zombie`, at priority 5, whose handlers are
/// `handlers`.
fn one_goal_mod(root: &Path, id: &str, handlers: &[(&str, &str)]) -> LuaMod {
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}}}}})",
        goal("mymod:g", 5, handlers)
    );
    load_one(root, id, &source)
}

/// `one_goal_mod`, shared as the game shares a mod's records.
fn one_goal(root: &Path, id: &str, handlers: &[(&str, &str)]) -> Arc<[LuaMod]> {
    Arc::from(vec![one_goal_mod(root, id, handlers)])
}

// --- Declaration -----------------------------------------------------------------------------

#[test]
fn a_goal_declaration_keeps_its_name_priority_flags_and_handlers() {
    let found = records(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {\
         {name = \"mymod:chase\", priority = 5, flags = {\"move\", \"look\"}, can_use = function() return true end, tick = function() end},\
         {name = \"mymod:wait\", priority = 0, can_use = function() return false end}}})",
    );
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].entity, "minecraft:zombie");
    assert_eq!(found[0].name, "mymod:chase");
    assert_eq!(found[0].priority, 5);
    assert_eq!(found[0].flags, GoalFlags::MOVE.union(GoalFlags::LOOK));
    assert_eq!(found[0].hooks, ["can_use", "tick"]);
    assert_eq!(found[1].flags, GoalFlags::NONE);
    assert_eq!(found[1].hooks, ["can_use"]);
}

#[test]
fn a_part_with_only_goals_is_a_part() {
    let decl = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, can_use = function() return true end}}})",
    )
    .unwrap();
    assert_eq!(decl.entity_parts.len(), 1);
    assert_eq!(decl.entity_parts[0].id, "minecraft:zombie");
}

#[test]
fn a_part_with_no_handler_and_no_goal_is_refused() {
    let err = declared("horizon.entity_part(\"minecraft:zombie\", {goals = {}})").unwrap_err();
    assert!(
        err.contains("needs at least one handler or goal"),
        "got {err}"
    );
}

#[test]
fn nine_goals_are_refused_naming_the_limit() {
    let goals: Vec<String> = (0..9)
        .map(|i| goal(&format!("mymod:g{i}"), 1, &[("can_use", "return true")]))
        .collect();
    let err = declared(&format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}}}}})",
        goals.join(",")
    ))
    .unwrap_err();
    assert!(err.contains("at most 8 goals"), "got {err}");
}

#[test]
fn eight_goals_are_the_most_a_part_may_declare() {
    let goals: Vec<String> = (0..8)
        .map(|i| goal(&format!("mymod:g{i}"), 1, &[("can_use", "return true")]))
        .collect();
    let decl = declared(&format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}}}}})",
        goals.join(",")
    ))
    .unwrap();
    assert_eq!(decl.goals.len(), 8);
}

#[test]
fn an_unknown_flag_is_refused_by_name() {
    let err = declared(&format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}}}}})",
        goal("mymod:g", 1, &[("can_use", "return true")])
            .replace("priority = 1", "priority = 1, flags = {\"fly\"}")
    ))
    .unwrap_err();
    assert!(err.contains("unknown goal flag 'fly'"), "got {err}");
}

#[test]
fn a_priority_out_of_range_or_not_whole_is_refused() {
    for bad in ["21", "-1", "1.5", "\"five\""] {
        let source = format!(
            "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{{name = \"mymod:g\", priority = {bad}, can_use = function() return true end}}}}}})"
        );
        assert!(declared(&source).is_err(), "priority {bad} must be refused");
    }
    let err = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 21, can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(err.contains("from 0 to 20"), "got {err}");
}

#[test]
fn an_unknown_goal_key_is_refused_by_name() {
    let err = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, speed = 2, can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(err.contains("unknown goal key 'speed'"), "got {err}");
}

#[test]
fn register_goals_as_a_handler_is_refused_naming_the_goals_table() {
    let err =
        declared("horizon.entity_part(\"minecraft:zombie\", {register_goals = function() end})")
            .unwrap_err();
    assert!(
        err.contains("'register_goals'") && err.contains("goals table"),
        "got {err}"
    );
}

#[test]
fn a_goal_name_must_be_in_the_mods_namespace_and_short_enough() {
    let bare = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"chase\", priority = 1, can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(bare.contains("needs a namespaced id"), "got {bare}");
    let foreign = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"other:chase\", priority = 1, can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(
        foreign.contains("outside this mod's namespace"),
        "got {foreign}"
    );
    let long = format!("mymod:{}", "a".repeat(60));
    let err = declared(&format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{{name = \"{long}\", priority = 1, can_use = function() return true end}}}}}})"
    ))
    .unwrap_err();
    assert!(err.contains("longer than 64 bytes"), "got {err}");
}

#[test]
fn a_goal_needs_a_name_a_priority_and_can_use() {
    let no_can_use = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, tick = function() end}}})",
    )
    .unwrap_err();
    assert!(no_can_use.contains("needs can_use"), "got {no_can_use}");
    let no_priority = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(
        no_priority.contains("needs a priority"),
        "got {no_priority}"
    );
}

#[test]
fn a_goal_name_is_declared_once_per_mod() {
    let err = declared(
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, can_use = function() return true end}}})\n\
         horizon.entity_part(\"minecraft:sheep\", {goals = {{name = \"mymod:g\", priority = 1, can_use = function() return true end}}})",
    )
    .unwrap_err();
    assert!(err.contains("declared twice"), "got {err}");
}

// --- Registration and answers ----------------------------------------------------------------

#[test]
fn register_goals_adds_each_declared_goal_with_its_priority_and_flags() {
    let root = tempfile::tempdir().unwrap();
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}, {}}}}})",
        goal("mymod:a", 7, &[("can_use", "return true")])
            .replace("priority = 7", "priority = 7, flags = {\"look\"}"),
        goal("mymod:b", 2, &[("can_use", "return true")])
            .replace("priority = 2", "priority = 2, flags = {\"move\", \"jump\"}"),
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "mymod", &source)]);
    let registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let seen: Vec<(i32, GoalFlags)> = registrar
        .goals
        .iter()
        .map(|(priority, goal)| (*priority, goal.flags()))
        .collect();
    assert_eq!(
        seen,
        [
            (7, GoalFlags::LOOK),
            (2, GoalFlags::MOVE.union(GoalFlags::JUMP))
        ]
    );
}

#[test]
fn a_mob_of_another_type_gets_none_of_the_goals() {
    let root = tempfile::tempdir().unwrap();
    let mods: Arc<[LuaMod]> = Arc::from(vec![one_goal_mod(
        root.path(),
        "mymod",
        &[("can_use", "return true")],
    )]);
    let mut registrar = Registrar::default();
    let mut goals = GoalRegistrar::new(&mut registrar);
    add_declared_on(
        &mods,
        0,
        "minecraft:sheep",
        &mut goals,
        budget_on(&ManualClock::new()),
    );
    assert!(registrar.goals.is_empty());
}

#[test]
fn can_use_starts_only_on_a_true_answer() {
    let root = tempfile::tempdir().unwrap();
    crate::host::tests::install_capture();
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}, {}, {}, {}}}}})",
        goal("mymod:yes", 1, &[("can_use", "return true")]),
        goal("mymod:no", 1, &[("can_use", "return false")]),
        goal("mymod:silent", 1, &[("can_use", "")]),
        goal("mymod:number", 1, &[("can_use", "return 1")]),
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "answers", &source)]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    let answers: Vec<bool> = (0..4)
        .map(|i| can_use(&mut registrar, i, &mut cx))
        .collect();
    assert_eq!(answers, [true, false, false, false]);
    assert!(
        !crate::host::tests::captured_with_prefix("answers: can_use").is_empty(),
        "a non-boolean answer is refused with a line"
    );
}

#[test]
fn can_continue_nil_keeps_running_and_false_stops() {
    let root = tempfile::tempdir().unwrap();
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}, {}}}}})",
        goal(
            "mymod:silent",
            1,
            &[("can_use", "return true"), ("can_continue", "")]
        ),
        goal(
            "mymod:stop",
            1,
            &[("can_use", "return true"), ("can_continue", "return false")]
        ),
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "cont", &source)]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    assert!(can_use(&mut registrar, 1, &mut cx));
    assert!(
        can_continue(&mut registrar, 0, &mut cx),
        "nil keeps running"
    );
    assert!(!can_continue(&mut registrar, 1, &mut cx), "false stops");
}

#[test]
fn a_goal_without_can_continue_keeps_the_can_use_answer() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(root.path(), "plain", &[("can_use", "return false")]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(!can_continue(&mut registrar, 0, &mut cx));
}

#[test]
fn the_handlers_get_e_mob_and_start_tick_and_stop_run() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "hooks",
        &[
            (
                "can_use",
                "horizon.log(\"use \" .. type(e.mob)) return true",
            ),
            ("start", "horizon.log(\"start \" .. type(e.mob))"),
            ("tick", "horizon.log(\"tick \" .. type(e.mob))"),
            ("stop", "horizon.log(\"stop \" .. type(e.mob))"),
        ],
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    run(&mut registrar, 0, &mut cx, "start");
    run(&mut registrar, 0, &mut cx, "tick");
    run(&mut registrar, 0, &mut cx, "stop");
    assert_eq!(
        lines(&mods),
        [
            "use userdata",
            "start userdata",
            "tick userdata",
            "stop userdata"
        ]
    );
}

#[test]
fn a_failing_can_use_is_false_and_a_failing_can_continue_stops() {
    let root = tempfile::tempdir().unwrap();
    crate::host::tests::install_capture();
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}, {}}}}})",
        goal("mymod:bad_use", 1, &[("can_use", "error(\"boom\")")]),
        goal(
            "mymod:bad_cont",
            1,
            &[
                ("can_use", "return true"),
                ("can_continue", "error(\"boom\")")
            ]
        ),
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "failing", &source)]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert!(can_use(&mut registrar, 1, &mut cx));
    assert!(!can_continue(&mut registrar, 1, &mut cx));
}

#[test]
fn a_quarantined_goal_answers_no_and_stops_and_runs_nothing() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "quarantined_goal",
        &[
            ("can_use", "horizon.log(\"use\") return true"),
            ("can_continue", "horizon.log(\"cont\") return true"),
            ("tick", "horizon.log(\"tick\")"),
        ],
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    // Retried: a turn on a loaded machine can miss its 1 ms deadline once (see the deadline tests).
    let mut answered = false;
    for _ in 0..5 {
        answered = can_use(&mut registrar, 0, &mut cx);
        if answered {
            break;
        }
    }
    assert!(answered);
    crate::quarantine::quarantine("quarantined_goal", "can_use");
    crate::quarantine::quarantine("quarantined_goal", "can_continue");
    crate::quarantine::quarantine("quarantined_goal", "tick");
    let before = lines(&mods).len();
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert!(!can_continue(&mut registrar, 0, &mut cx));
    run(&mut registrar, 0, &mut cx, "tick");
    assert_eq!(
        lines(&mods).len(),
        before,
        "no quarantined handler runs again"
    );
}

#[test]
fn a_write_from_a_goal_turn_is_refused() {
    let root = tempfile::tempdir().unwrap();
    crate::host::tests::install_capture();
    let mods = one_goal(
        root.path(),
        "writer",
        &[("can_use", "e.mob:jump() return true")],
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(
        !can_use(&mut registrar, 0, &mut cx),
        "the write raises, so the turn fails"
    );
}

// --- Reads through the goal host -------------------------------------------------------------

#[test]
fn a_goal_reads_clip_line_of_sight_and_heights_through_its_host() {
    let root = tempfile::tempdir().unwrap();
    let mut cx = Cx::new();
    // The mob's own entity stands in the level, so `EntityRef:level()` finds the fake overworld.
    cx.host.level.entity(7, "minecraft:zombie");
    let hit = mod_api::ClipHit {
        miss: false,
        block: [0, 64, 0],
        face: mod_api::BlockFace::Up,
        location: [0.5, 65.0, 0.5],
        inside: false,
        world_border: false,
    };
    let miss = mod_api::ClipHit {
        miss: true,
        block: [0, 0, 0],
        face: mod_api::BlockFace::Up,
        location: [8.5, 60.0, 8.5],
        inside: false,
        world_border: false,
    };
    cx.host.reads = mod_api::testing::FakeReads {
        clip: vec![
            ([0.5, 70.0, 0.5], [0.5, 60.0, 0.5], hit),
            ([8.5, 70.0, 8.5], [8.5, 60.0, 8.5], miss),
        ],
        heights: Some(vec![
            mod_api::ColumnHeight {
                available: true,
                y: 64,
            },
            mod_api::ColumnHeight {
                available: false,
                y: 0,
            },
            mod_api::ColumnHeight {
                available: true,
                y: 64,
            },
        ]),
        line_of_sight: Some(true),
    };
    let mods = one_goal(
        root.path(),
        "reads",
        &[(
            "can_use",
            "local entity = e.mob:entity()\n\
             local level = entity:level()\n\
             local hit = level:clip({x = 0.5, y = 70, z = 0.5}, {x = 0.5, y = 60, z = 0.5}, \"collider\", \"none\")\n\
             local miss = level:clip({x = 8.5, y = 70, z = 8.5}, {x = 8.5, y = 60, z = 8.5}, \"collider\", \"none\")\n\
             horizon.log(\"ray 1 miss=\" .. tostring(hit.miss))\n\
             horizon.log(\"ray 2 miss=\" .. tostring(miss.miss))\n\
             horizon.log(\"los \" .. tostring(e.mob:living():has_line_of_sight(entity)))\n\
             local columns = level:heights({{x = 0, y = 0}, {x = 1, y = 3}, {x = 2, y = 0}}, \"motion_blocking\")\n\
             for i, column in ipairs(columns) do\n\
                 horizon.log(\"height \" .. i .. \" available=\" .. tostring(column.available) .. \" y=\" .. column.y)\n\
             end\n\
             return true",
        )],
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    assert!(
        can_use(&mut registrar, 0, &mut cx),
        "the reads raise, so the turn fails"
    );
    assert_eq!(
        lines(&mods),
        [
            "ray 1 miss=false",
            "ray 2 miss=true",
            "los true",
            "height 1 available=true y=64",
            "height 2 available=false y=0",
            "height 3 available=true y=64",
        ]
    );
}

// --- The shared time budget ------------------------------------------------------------------

#[test]
fn a_spent_budget_stops_can_use_without_running_lua() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "spent",
        &[("can_use", "horizon.log(\"ran\") return true")],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    let mut cx = Cx::new();
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert!(lines(&mods).is_empty(), "no Lua ran");
}

#[test]
fn a_spent_budget_keeps_can_continue_at_its_last_answer_and_never_stops_a_running_goal() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "continuing",
        &[
            ("can_use", "return true"),
            ("can_continue", "horizon.log(\"ran\") return false"),
        ],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    assert!(
        can_continue(&mut registrar, 0, &mut cx),
        "the last answer, true"
    );
    assert!(lines(&mods).is_empty());
}

#[test]
fn a_spent_budget_skips_tick_and_stop() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "release",
        &[
            ("can_use", "return true"),
            ("tick", "horizon.log(\"tick\")"),
            ("stop", "horizon.log(\"stop\")"),
        ],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    let spent = budget.spent();
    run(&mut registrar, 0, &mut cx, "tick");
    run(&mut registrar, 0, &mut cx, "stop");
    assert!(
        lines(&mods).is_empty(),
        "the spent window runs no tick or stop"
    );
    assert_eq!(budget.spent(), spent, "the skipped turns charge nothing");
}

#[test]
fn the_next_window_gives_the_budget_back() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(root.path(), "next_window", &[("can_use", "return true")]);
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    assert!(!can_use(&mut registrar, 0, &mut cx));
    clock.advance(GOAL_WINDOW);
    assert!(can_use(&mut registrar, 0, &mut cx));
}

#[test]
fn a_goal_skipped_before_gets_the_reserve_first_in_the_next_window() {
    let root = tempfile::tempdir().unwrap();
    let source = format!(
        "horizon.entity_part(\"minecraft:zombie\", {{goals = {{{}, {}}}}})",
        goal(
            "mymod:fresh",
            1,
            &[("can_use", "horizon.log(\"fresh\") return true")]
        ),
        goal(
            "mymod:late",
            1,
            &[("can_use", "horizon.log(\"late\") return true")]
        ),
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "fair", &source)]);
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut fresh_mob = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    // Window one: the budget is spent, so the late goal (index 1) is skipped and remembers it.
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    assert!(!can_use(&mut fresh_mob, 1, &mut cx));
    // Window two: less than the reserve is left. A goal never skipped waits; the skipped one runs.
    clock.advance(GOAL_WINDOW);
    budget.charge(
        "charged",
        GOAL_WINDOW_BUDGET - GOAL_RESERVE + Duration::from_micros(1),
    );
    assert!(
        !can_use(&mut fresh_mob, 0, &mut cx),
        "never skipped: waits for the reserve"
    );
    assert!(
        can_use(&mut fresh_mob, 1, &mut cx),
        "skipped before: uses the reserve"
    );
    assert_eq!(lines(&mods), ["late"]);
}

#[test]
fn an_overrun_is_warned_once_per_mod_not_per_skip() {
    let root = tempfile::tempdir().unwrap();
    crate::host::tests::install_capture();
    let mods = one_goal(root.path(), "warned_budget", &[("can_use", "return true")]);
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    for _ in 0..5 {
        assert!(!can_use(&mut registrar, 0, &mut cx));
    }
    assert_eq!(
        crate::host::tests::captured_with_prefix(
            "warned_budget: goals: over the shared time budget"
        ),
        ["warned_budget: goals: over the shared time budget; some goals were skipped"]
    );
}

#[test]
fn each_can_use_the_spent_budget_skips_is_counted_by_the_profiler_and_runs_no_lua() {
    let _profile = crate::profile::tests::guard();
    crate::profile::profile_reset();
    crate::profile::profile_enable(true);
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "skip_counted",
        &[("can_use", "horizon.log(\"ran\") return true")],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    let mut cx = Cx::new();
    for _ in 0..7 {
        assert!(!can_use(&mut registrar, 0, &mut cx));
    }
    let row = crate::profile::profile_snapshot()
        .into_iter()
        .find(|row| row.mod_id == "skip_counted" && row.hook == "can_use");
    crate::profile::profile_enable(false);
    let row = row.expect("the skipped calls have a row");
    assert_eq!(row.skipped, 7, "each skipped call is counted");
    assert_eq!(row.calls, 0, "no handler call ran");
    assert!(lines(&mods).is_empty(), "no Lua ran");
}

#[test]
fn a_thousand_goals_in_one_window_stay_within_the_budget_on_the_real_clock() {
    let root = tempfile::tempdir().unwrap();
    // Some tens of microseconds of Lua per turn, so the window's budget runs out part way.
    let mods = one_goal(
        root.path(),
        "thousand",
        &[(
            "can_use",
            "local s = 0 for i = 1, 2000 do s = s + i end return s > 0",
        )],
    );
    // The shared budget may hold spend from other tests in this process, so the real-clock check
    // runs on its own budget, on the system clock.
    let own = Arc::new(Budget::new(Arc::new(crate::goal_budget::SystemClock)));
    let mut worst_spent = Duration::ZERO;
    let mut worst_turn = Duration::ZERO;
    let mut admitted = 0_usize;
    let mut refused = 0_usize;
    let mut cx = Cx::new();
    for _ in 0..1000 {
        let mut registrar = mob_goals(&mods, own.clone());
        let started = Instant::now();
        if can_use(&mut registrar, 0, &mut cx) {
            admitted += 1;
            worst_turn = worst_turn.max(started.elapsed());
        } else {
            refused += 1;
        }
        worst_spent = worst_spent.max(own.spent());
    }
    let bound = GOAL_WINDOW_BUDGET + worst_turn + Duration::from_millis(1);
    eprintln!(
        "goal budget, real clock: admitted {admitted}, refused {refused}, worst window spend {worst_spent:?}, worst turn {worst_turn:?}, bound {bound:?}"
    );
    assert!(
        admitted > 0 && refused > 0,
        "the loop should both run and hit the budget"
    );
    assert!(
        worst_spent <= bound,
        "spent {worst_spent:?} in one window, over the bound {bound:?}"
    );
}

/// The fixed work of one empty Lua goal call, with empty and crowded hosts. The current goal event
/// carries only the mob handle; the host's entity set must not be traversed to build the call.
///
/// This is a measurement probe, not a timing assertion. Run it in release mode with
/// `--ignored --nocapture`.
#[test]
#[ignore = "cost probe"]
fn empty_goal_call_cost_does_not_follow_host_entity_count() {
    fn measure(mut call: impl FnMut() -> bool, rounds: usize) -> f64 {
        for _ in 0..rounds / 10 {
            std::hint::black_box(call());
        }
        (0..5)
            .map(|_| {
                let started = Instant::now();
                for _ in 0..rounds {
                    std::hint::black_box(call());
                }
                started.elapsed().as_nanos() as f64 / rounds as f64
            })
            .fold(f64::INFINITY, f64::min)
    }

    struct EmptyNative;
    impl Goal for EmptyNative {
        fn flags(&self) -> GoalFlags {
            GoalFlags::NONE
        }
        fn can_use(&mut self, _cx: &mut GoalContext<'_>) -> bool {
            false
        }
    }

    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(root.path(), "empty_cost", &[("can_use", "return false")]);
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let rounds = 10_000;
    for entities in [0, 114, 4096] {
        let mut registrar = mob_goals(&mods, budget.clone());
        let mut cx = Cx::new();
        for id in 0..entities {
            cx.host.level.entity(10_000 + id, "minecraft:cow");
        }
        let lua_ns = measure(|| can_use(&mut registrar, 0, &mut cx), rounds);
        let mut native = EmptyNative;
        let native_ns = measure(
            || {
                let mut context = GoalContext::new(&mut cx);
                native.can_use(&mut context)
            },
            rounds,
        );
        println!(
            "{entities} other entities: {lua_ns:.1} ns per empty Lua can_use, \
             {native_ns:.1} ns per empty native can_use"
        );
    }
}

// --- Quarantine on a panic, at the dispatch level --------------------------------------------

#[test]
fn a_panicking_goal_build_fails_the_turn_and_quarantines_the_hook() {
    let root = tempfile::tempdir().unwrap();
    crate::host::tests::install_capture();
    let mods = one_goal(root.path(), "panic_goal", &[("can_use", "return true")]);
    let failed = std::cell::Cell::new(false);
    let build = |_: &mlua::Lua,
                 _: &crate::hostcall::TurnHost<'_>|
     -> mlua::Result<crate::dispatch::Event> { panic!("the goal build broke") };
    crate::dispatch::replace_in_reporting(
        &mods,
        &[0],
        "can_use",
        &declare::goal_handler_key("panic_goal:g", "can_use"),
        crate::hostcall::TurnHost::None,
        &build,
        &mut |_, _, _| true,
        &failed,
    )
    .unwrap();
    assert!(
        failed.get(),
        "the turn failed, so a can_continue would stop"
    );
    assert!(crate::quarantine::is_quarantined("panic_goal", "can_use"));
}

/// The part of a loaded entity part, for the generated `register_goals` route: the part's
/// `declared_goals` adds the goals of its type.
#[test]
fn the_entity_part_registers_its_declared_goals() {
    let root = tempfile::tempdir().unwrap();
    let mods: Arc<[LuaMod]> = Arc::from(vec![one_goal_mod(
        root.path(),
        "part_goals",
        &[("can_use", "return true")],
    )]);
    let part: LuaEntityPart = LuaPart::new(mods.clone(), 0, 0).unwrap();
    let mut registrar = Registrar::default();
    let mut goals = GoalRegistrar::new(&mut registrar);
    mod_api::EntityPart::register_goals(&part, &mut goals);
    assert_eq!(registrar.goals.len(), 1);
    assert_eq!(registrar.goals[0].0, 5);
}

struct DummyVanillaGoal;
impl Goal for DummyVanillaGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE
    }
    fn can_use(&mut self, _: &mut GoalContext<'_>) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "VanillaDummy"
    }
}

#[test]
fn entity_part_replace_goals_and_body_rotation_reach_entity_part() {
    let root = tempfile::tempdir().unwrap();
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(
        root.path(),
        "mymod",
        "horizon.entity_part(\"minecraft:pig\", {\n\
           replace_goals = true,\n\
           body_rotation = \"frozen\",\n\
           goals = {{ name = \"mymod:custom\", priority = 2, can_use = function() return false end }},\n\
         })\n\
         horizon.entity_part(\"minecraft:cow\", {\n\
           body_rotation = { mode = \"smooth\", degrees_per_tick = 12 },\n\
         })\n\
         horizon.entity_part(\"minecraft:sheep\", {\n\
           replace_goals = true,\n\
         })",
    )]);

    let pig_part: LuaEntityPart = LuaPart::new(Arc::clone(&mods), 0, 0).unwrap();
    let mut registrar = Registrar {
        goals: vec![(0, Box::new(DummyVanillaGoal))],
        clears: 0,
    };
    {
        let mut goals = GoalRegistrar::new(&mut registrar);
        mod_api::EntityPart::register_goals(&pig_part, &mut goals);
    }
    assert_eq!(registrar.clears, 1);
    assert_eq!(registrar.goals.len(), 1);
    assert_eq!(registrar.goals[0].1.name(), "mymod:custom");
    assert_eq!(
        mod_api::EntityPart::body_rotation(&pig_part),
        Some(mod_api::BodyRotation::Frozen)
    );

    let cow_part: LuaEntityPart = LuaPart::new(Arc::clone(&mods), 0, 1).unwrap();
    assert_eq!(
        mod_api::EntityPart::body_rotation(&cow_part),
        Some(mod_api::BodyRotation::Smooth {
            degrees_per_tick: 12.0,
        })
    );

    let sheep_part: LuaEntityPart = LuaPart::new(Arc::clone(&mods), 0, 2).unwrap();
    let mut sheep_reg = Registrar {
        goals: vec![(0, Box::new(DummyVanillaGoal))],
        clears: 0,
    };
    {
        let mut goals = GoalRegistrar::new(&mut sheep_reg);
        mod_api::EntityPart::register_goals(&sheep_part, &mut goals);
    }
    assert_eq!(sheep_reg.clears, 1);
    assert!(sheep_reg.goals.is_empty());
    assert_eq!(mod_api::EntityPart::body_rotation(&sheep_part), None);
}

#[test]
fn entity_part_rejects_invalid_replace_goals_and_body_rotation() {
    assert!(
        declared("horizon.entity_part(\"minecraft:pig\", { replace_goals = \"yes\" })").is_err()
    );
    assert!(
        declared("horizon.entity_part(\"minecraft:pig\", { body_rotation = \"spinning\" })")
            .is_err()
    );
    assert!(
        declared(
            "horizon.entity_part(\"minecraft:pig\", { body_rotation = { mode = \"frozen\", degrees_per_tick = 5 } })"
        )
        .is_err()
    );
    assert!(
        declared(
            "horizon.entity_part(\"minecraft:pig\", { body_rotation = { mode = \"smooth\", degrees_per_tick = 0.05 } })"
        )
        .is_err()
    );
    assert!(
        declared(
            "horizon.entity_part(\"minecraft:pig\", { body_rotation = { mode = \"smooth\", degrees_per_tick = 91 } })"
        )
        .is_err()
    );
}

// --- The goal actions (e.ctx) ----------------------------------------------------------------

/// A goal `mymod:g` on the zombie, with `can_use` = `body` (its last statement returns the answer).
fn acting(root: &Path, id: &str, body: &str) -> Arc<[LuaMod]> {
    one_goal(root, id, &[("can_use", body)])
}

#[test]
fn each_action_reaches_the_backend_with_its_converted_arguments() {
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "acts",
        "e.ctx:move_to(1, 2, 3, 0.5) e.ctx:move_toward(2, 3, 4, 0.75) e.ctx:look_at(4, 5, 6) e.ctx:stop_navigation() \
         e.ctx:set_target(e.mob) e.ctx:set_target(nil) e.ctx:jump() return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    assert_eq!(
        cx.calls,
        [
            "move_to [1.0, 2.0, 3.0] 0.5",
            "move_toward [2.0, 3.0, 4.0] 0.75",
            "look_at [4.0, 5.0, 6.0]",
            "stop_navigation",
            "set_target Some(EntityRef { epoch: WorldEpoch(1), id: 7 })",
            "set_target None",
            "jump",
        ]
    );
}

#[test]
fn move_toward_refuses_non_finite_position_or_out_of_range_speed() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "move_toward_refuse",
        "local function try(f) local ok, err = pcall(f) if not ok then horizon.log(tostring(err)) end end \
         try(function() e.ctx:move_toward(0/0, 0, 0, 1) end) \
         try(function() e.ctx:move_toward(0, 0, 0, 3.5) end) \
         try(function() e.ctx:move_toward(0, 0, 0, -0.1) end) \
         e.ctx:move_toward(2, 3, 4, 0.65) return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    let logged = lines(&mods);
    assert_eq!(logged.len(), 3, "got {logged:?}");
    assert!(logged[0].contains("expected finite number, got NaN"));
    assert!(logged[1].contains("outside 0.0 to 3"));
    assert!(logged[2].contains("outside 0.0 to 3"));
    assert_eq!(cx.calls, ["move_toward [2.0, 3.0, 4.0] 0.65"]);
}

#[test]
fn an_action_is_refused_when_it_is_not_a_valid_number_or_target() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "refuse",
        "local function try(f) local ok, err = pcall(f) if not ok then horizon.log(tostring(err)) end end \
         try(function() e.ctx:move_to(0/0, 0, 0, 1) end) \
         try(function() e.ctx:move_to(0, math.huge, 0, 1) end) \
         try(function() e.ctx:move_to(0, 0, 0, 0/0) end) \
         try(function() e.ctx:move_to(0, 0, 0, 3.5) end) \
         try(function() e.ctx:move_to(0, 0, 0, -1) end) \
         try(function() e.ctx:look_at(0, 0, -math.huge) end) \
         try(function() e.ctx:set_target(\"a mob\") end) \
         e.ctx:move_to(1, 1, 1, 3.0) return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    let logged = lines(&mods);
    assert_eq!(logged.len(), 7, "got {logged:?}");
    assert!(
        logged[0].contains("argument 1: expected finite number, got NaN"),
        "got {}",
        logged[0]
    );
    assert!(
        logged[1].contains("argument 2: expected finite number, got inf"),
        "got {}",
        logged[1]
    );
    assert!(
        logged[2].contains("argument 4: expected finite number, got NaN"),
        "got {}",
        logged[2]
    );
    assert!(
        logged[3].contains("speed 3.5 is outside 0.0 to 3"),
        "got {}",
        logged[3]
    );
    assert!(
        logged[4].contains("speed -1 is outside 0.0 to 3"),
        "got {}",
        logged[4]
    );
    assert!(
        logged[5].contains("argument 3: expected finite number, got -inf"),
        "got {}",
        logged[5]
    );
    assert!(
        logged[6].contains("argument 1: must be a MobRef, an EntityRef or nil"),
        "got {}",
        logged[6]
    );
    assert_eq!(
        cx.calls,
        ["move_to [1.0, 1.0, 1.0] 3"],
        "only the valid action reaches the backend"
    );
}

#[test]
fn the_65th_action_of_a_call_is_refused_and_the_64_before_it_stay_applied() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "many",
        "for i = 1, 65 do e.ctx:jump() end return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(
        !can_use(&mut registrar, 0, &mut cx),
        "the error fails the turn"
    );
    assert_eq!(cx.calls.len(), 64);
    assert_eq!(
        crate::host::tests::captured_with_prefix("many: can_use: a handler failed"),
        ["many: can_use: a handler failed, so this mod gives no answer"]
    );
    assert!(!crate::host::tests::captured_with_prefix("many: can_use").is_empty());
}

#[test]
fn a_kept_ctx_used_in_a_later_call_raises() {
    let root = tempfile::tempdir().unwrap();
    let source = "local saved\n\
         horizon.entity_part(\"minecraft:zombie\", {goals = {\
         {name = \"mymod:keep\", priority = 1, can_use = function(e) saved = e.ctx return true end},\
         {name = \"mymod:use\", priority = 2, can_use = function(e) local ok, err = pcall(function() saved:jump() end) horizon.log(tostring(ok) .. \" \" .. tostring(err)) return true end}}})";
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "kept", source)]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    assert!(can_use(&mut registrar, 1, &mut cx));
    assert!(cx.calls.is_empty(), "the stale ctx applies nothing");
    let logged = lines(&mods);
    assert_eq!(logged.len(), 1);
    assert!(logged[0].starts_with("false "), "got {}", logged[0]);
    assert!(
        logged[0].contains("not available outside this goal call"),
        "got {}",
        logged[0]
    );
}

#[test]
fn a_ctx_used_by_a_hook_that_is_not_a_goal_raises() {
    let root = tempfile::tempdir().unwrap();
    let source = "local saved\n\
         horizon.entity_part(\"minecraft:zombie\", {goals = {\
         {name = \"mymod:keep\", priority = 1, can_use = function(e) saved = e.ctx return true end}},\
         is_shearable = function(e) local ok, err = pcall(function() saved:jump() end) horizon.log(tostring(ok) .. \" \" .. tostring(err)) return nil end})";
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "hooked", source)]);
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    // Each turn is timed against GOAL_TURN_BUDGET in wall clock, so a turn on a loaded machine can miss
    // it once: retry until one turn answers, so the test checks the hook, not the scheduler.
    let mut answered = false;
    for _ in 0..5 {
        answered = can_use(&mut registrar, 0, &mut cx);
        if answered {
            break;
        }
    }
    assert!(answered);
    // The is_shearable hook runs in a turn that is not a goal call, with the same mod's state.
    let key = declare::part_handler_key(
        crate::declare::PartKind::Entity,
        "minecraft:zombie",
        "is_shearable",
    );
    let host = FakeHost::new();
    let build = |lua: &mlua::Lua, _: &crate::hostcall::TurnHost<'_>| {
        crate::dispatch::new_event(lua, lua.create_table()?, &[])
    };
    crate::dispatch::replace_in(
        &mods,
        &[0],
        "is_shearable",
        &key,
        crate::hostcall::TurnHost::Read(&host),
        &build,
        &mut |_, _, _| true,
    )
    .unwrap();
    assert!(cx.calls.is_empty());
    let logged = lines(&mods);
    assert_eq!(logged.len(), 1, "got {logged:?}");
    assert!(
        logged[0].contains("not available outside this goal call"),
        "got {}",
        logged[0]
    );
}

#[test]
fn a_handler_error_keeps_the_actions_already_made() {
    let root = tempfile::tempdir().unwrap();
    let mods = acting(root.path(), "errs", "e.ctx:jump() error(\"boom\")");
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::new();
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert_eq!(
        cx.calls,
        ["jump"],
        "the action made before the error stays applied"
    );
}

#[test]
fn a_panicking_backend_is_contained_and_quarantines_the_hook() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "panic_actions",
        "e.ctx:move_to(0, 0, 0, 1) e.ctx:jump() return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    let mut cx = Cx::panicking();
    let _ = can_use(&mut registrar, 0, &mut cx);
    assert!(
        cx.calls.is_empty(),
        "the panicking action ends the call's actions"
    );
    assert!(crate::quarantine::is_quarantined(
        "panic_actions",
        "can_use"
    ));
    assert_eq!(
        crate::host::tests::captured_with_prefix(
            "panic_actions: can_use: the game's host panicked"
        )
        .len(),
        1
    );
}

#[test]
fn an_exhausted_budget_stops_a_tick_and_its_actions_with_it() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "budget_acts",
        &[("can_use", "return true"), ("tick", "e.ctx:jump()")],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    let mut cx = Cx::new();
    assert!(can_use(&mut registrar, 0, &mut cx));
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    run(&mut registrar, 0, &mut cx, "tick");
    assert!(
        cx.calls.is_empty(),
        "the tick is skipped, so its action is never made"
    );
}

#[test]
fn a_goal_reports_its_namespaced_name() {
    let root = tempfile::tempdir().unwrap();
    let mods = acting(root.path(), "named", "return true");
    let registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    assert_eq!(registrar.goals[0].1.name(), "named:g");
}

// --- Goal turn deadlines (real interrupts: the fake clock cannot stop Lua) -------------------

#[test]
fn an_infinite_loop_in_can_use_is_stopped_at_the_goal_turn_deadline() {
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "spin",
        "e.ctx:jump() while true do end return true",
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    turn_deadline(None);
    let mut cx = Cx::new();
    let started = Instant::now();
    let answer = can_use(&mut registrar, 0, &mut cx);
    let elapsed = started.elapsed();
    eprintln!("goal turn deadline: an infinite can_use returned after {elapsed:?}");
    assert!(!answer, "the stopped turn answers no");
    assert!(elapsed < HANG_GUARD, "took {elapsed:?}");
    assert!(
        cx.calls.is_empty(),
        "the stopped turn's action is dropped, not applied"
    );
}

#[test]
fn three_budget_failures_in_a_row_quarantine_the_goal_handler() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = acting(
        root.path(),
        "strike",
        "horizon.log(\"run\") while true do end return true",
    );
    let clock = ManualClock::new();
    let mut registrar = mob_goals(&mods, budget_on(&clock));
    turn_deadline(Some(STRIKE_TURN));
    let mut cx = Cx::new();
    for _ in 0..3 {
        clock.advance(GOAL_WINDOW);
        assert!(!can_use(&mut registrar, 0, &mut cx));
    }
    assert!(crate::quarantine::is_quarantined(
        "strike",
        "goal strike:g can_use"
    ));
    let before = lines(&mods).len();
    clock.advance(GOAL_WINDOW);
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert_eq!(lines(&mods).len(), before, "a quarantined goal runs no Lua");
    assert_eq!(
        crate::host::tests::captured_with_prefix("strike: strike:g: can_use went over").len(),
        1,
        "one warning, when the goal is quarantined"
    );
}

#[test]
fn a_success_between_budget_failures_resets_the_strikes() {
    let root = tempfile::tempdir().unwrap();
    let source = "local n = 0\n\
        horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"reset:g\", priority = 1, \
        can_use = function(e) n = n + 1 if n == 1 or n == 2 or n == 4 or n == 5 then while true do end end return true end}}})";
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "reset", source)]);
    let clock = ManualClock::new();
    let mut registrar = mob_goals(&mods, budget_on(&clock));
    turn_deadline(Some(STRIKE_TURN));
    let mut cx = Cx::new();
    let mut answers = Vec::new();
    for _ in 0..6 {
        clock.advance(GOAL_WINDOW);
        answers.push(can_use(&mut registrar, 0, &mut cx));
    }
    assert_eq!(answers, [false, false, true, false, false, true]);
    assert!(!crate::quarantine::is_quarantined(
        "reset",
        "goal reset:g can_use"
    ));
}

#[test]
fn a_quarantined_can_use_does_not_silence_the_stop_handler() {
    crate::host::tests::install_capture();
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "stopq",
        &[
            (
                "can_use",
                "horizon.log(\"use\") while true do end return true",
            ),
            ("stop", "horizon.log(\"stop\")"),
        ],
    );
    let clock = ManualClock::new();
    let mut registrar = mob_goals(&mods, budget_on(&clock));
    turn_deadline(Some(STRIKE_TURN));
    let mut cx = Cx::new();
    for _ in 0..3 {
        clock.advance(GOAL_WINDOW);
        assert!(!can_use(&mut registrar, 0, &mut cx));
    }
    let uses_before = lines(&mods).iter().filter(|line| *line == "use").count();
    assert!(
        !can_continue(&mut registrar, 0, &mut cx),
        "the quarantined goal stops"
    );
    run(&mut registrar, 0, &mut cx, "stop");
    let logged = lines(&mods);
    assert_eq!(
        logged.iter().filter(|line| *line == "stop").count(),
        1,
        "quarantine is per handler: the stop handler still runs once; got {logged:?}"
    );
    let uses = logged.iter().filter(|line| *line == "use").count();
    assert_eq!(
        uses, uses_before,
        "a quarantined goal runs no more turns; got {logged:?}"
    );
}

#[test]
fn a_stop_that_runs_over_the_goal_deadline_is_dropped_and_counts_one_strike() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "stopt",
        &[
            ("can_use", "return true"),
            ("stop", "e.ctx:jump() while true do end"),
        ],
    );
    let mut registrar = mob_goals(&mods, budget_on(&ManualClock::new()));
    turn_deadline(None);
    let mut cx = Cx::new();
    let started = Instant::now();
    run(&mut registrar, 0, &mut cx, "stop");
    let elapsed = started.elapsed();
    assert!(
        elapsed < HANG_GUARD,
        "stopped by the goal deadline: {elapsed:?}"
    );
    assert!(
        cx.calls.is_empty(),
        "a stop stopped by its deadline drops its actions"
    );
    assert!(
        !crate::quarantine::is_quarantined("stopt", "goal stopt:g stop"),
        "one strike does not quarantine"
    );
}

/// The time one goal turn costs in the two-mod test: a `StepClock` moves this much on every read, and a
/// turn reads it twice, so the turn is measured as this long (a loaded machine does not change it).
const TURN_COST: Duration = Duration::from_micros(900);

/// A clock that moves `TURN_COST` on every read: a goal turn costs `TURN_COST` of the window.
struct StepClock(Mutex<Instant>);

impl Clock for StepClock {
    fn now(&self) -> Instant {
        let mut at = self.0.lock().unwrap();
        let now = *at;
        *at += TURN_COST;
        now
    }
}

#[test]
fn a_stop_over_the_goal_deadline_counts_strikes_and_is_quarantined_like_a_tick() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "stopstrike",
        &[
            ("can_use", "return true"),
            ("stop", "horizon.log(\"stop\") while true do end"),
        ],
    );
    let clock = ManualClock::new();
    let mut registrar = mob_goals(&mods, budget_on(&clock));
    turn_deadline(Some(STRIKE_TURN));
    let mut cx = Cx::new();
    for strike in 1..=GOAL_STRIKES {
        clock.advance(GOAL_WINDOW);
        run(&mut registrar, 0, &mut cx, "stop");
        assert_eq!(
            crate::quarantine::is_quarantined("stopstrike", "goal stopstrike:g stop"),
            strike == GOAL_STRIKES,
            "after stop number {strike}"
        );
    }
    let before = lines(&mods).len();
    clock.advance(GOAL_WINDOW);
    run(&mut registrar, 0, &mut cx, "stop");
    assert_eq!(lines(&mods).len(), before, "a quarantined stop runs no Lua");
}

#[test]
fn a_spent_window_skips_the_stops_and_charges_nothing_for_them() {
    let root = tempfile::tempdir().unwrap();
    let mods = one_goal(
        root.path(),
        "stopspent",
        &[
            ("can_use", "return true"),
            ("stop", "horizon.log(\"stop\")"),
        ],
    );
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let mut registrar = mob_goals(&mods, budget.clone());
    budget.charge("charged", GOAL_WINDOW_BUDGET);
    let mut cx = Cx::new();
    for _ in 0..100 {
        run(&mut registrar, 0, &mut cx, "stop");
    }
    assert!(lines(&mods).is_empty(), "no stop ran in a spent window");
    assert_eq!(
        budget.spent(),
        GOAL_WINDOW_BUDGET,
        "the skipped stops charge nothing"
    );
}

#[test]
fn a_mod_that_spends_half_the_window_leaves_another_mods_goal_its_turns() {
    let root = tempfile::tempdir().unwrap();
    let spender = load_one(
        root.path(),
        "share_a",
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, \
         can_use = function(e) return true end}}})",
    );
    let other = load_one(
        root.path(),
        "share_b",
        "horizon.entity_part(\"minecraft:zombie\", {goals = {{name = \"mymod:g\", priority = 1, \
         can_use = function(e) horizon.log(\"other\") return true end}}})",
    );
    let mods: Arc<[LuaMod]> = Arc::from(vec![spender, other]);
    let clock = Arc::new(StepClock(Mutex::new(Instant::now())));
    let budget = Arc::new(Budget::new(clock));
    turn_deadline(Some(Duration::from_secs(2)));
    let mut registrar = Registrar::default();
    let mut goals = GoalRegistrar::new(&mut registrar);
    add_declared_on(&mods, 0, "minecraft:zombie", &mut goals, budget.clone());
    add_declared_on(&mods, 1, "minecraft:zombie", &mut goals, budget);
    let mut cx = Cx::new();
    // Each of the spender's turns costs TURN_COST: it may take the window up to its share, then it is
    // refused, and the other mod's goal still starts in the same window.
    for turn in 0..4 {
        let answer = can_use(&mut registrar, 0, &mut cx);
        assert_eq!(answer, turn < 3, "spender turn {turn}");
    }
    assert!(
        can_use(&mut registrar, 1, &mut cx),
        "the other mod's goal starts"
    );
    assert_eq!(mods[1].log_lines(), ["other"]);
}

#[test]
fn a_looping_goal_over_many_mobs_is_quarantined_after_its_strikes() {
    let root = tempfile::tempdir().unwrap();
    let mods = acting(root.path(), "loopers", "while true do end");
    let clock = ManualClock::new();
    let budget = budget_on(&clock);
    let started = Instant::now();
    let mut answered_true = 0;
    for _ in 0..50 {
        let mut registrar = mob_goals(&mods, budget.clone());
        turn_deadline(None);
        let mut cx = Cx::new();
        if can_use(&mut registrar, 0, &mut cx) {
            answered_true += 1;
        }
    }
    let elapsed = started.elapsed();
    eprintln!("goal turn deadline: 50 mobs, one looping goal: {elapsed:?}");
    assert_eq!(answered_true, 0);
    assert!(crate::quarantine::is_quarantined(
        "loopers",
        "goal loopers:g can_use"
    ));
    assert!(elapsed < HANG_GUARD, "took {elapsed:?}");
}

#[test]
fn a_normal_goal_beside_a_looping_one_keeps_working() {
    let root = tempfile::tempdir().unwrap();
    let source = "horizon.entity_part(\"minecraft:zombie\", {goals = {\
        {name = \"sib:bad\", priority = 1, can_use = function(e) while true do end end},\
        {name = \"sib:good\", priority = 2, can_use = function(e) return true end}}})";
    let mods: Arc<[LuaMod]> = Arc::from(vec![load_one(root.path(), "sib", source)]);
    let clock = ManualClock::new();
    let mut registrar = mob_goals(&mods, budget_on(&clock));
    turn_deadline(Some(STRIKE_TURN));
    let mut cx = Cx::new();
    assert!(!can_use(&mut registrar, 0, &mut cx));
    assert!(
        can_use(&mut registrar, 1, &mut cx),
        "the good goal still starts in the same window"
    );
    assert!(!crate::quarantine::is_quarantined(
        "sib",
        "goal sib:good can_use"
    ));
}
