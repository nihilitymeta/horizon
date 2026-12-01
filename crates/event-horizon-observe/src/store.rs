//! The store the developer tools' windows read: the types they show, and
//! the process-wide statics that keep them. The writers (the server thread)
//! and the reader (the window's render thread) share a process in single
//! player; a dedicated server fills snapshots nobody reads, and a client of a
//! remote server sees none.
use crate::names::received_name;
use crate::wire::Wire;
use horizon_core::nbt::Tag;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// A window of the tools, by the command that opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    /// `/inspect`: the entity's data as a tree.
    Data,
    /// `/goals`: the goal selectors and their history.
    Goals,
    /// `/senses`: target, sight, nearby players.
    Senses,
    /// `/nav`: the path, drawn in the world too.
    Nav,
}

/// Ticks of goal history kept per mob (a minute at 20 a second).
pub const HISTORY_TICKS: usize = 1200;
/// Samples kept per watched path.
pub const SERIES_SAMPLES: usize = 1200;

/// A goal row as a server sends it: the name owned.
#[derive(Deserialize)]
struct GoalRowWire {
    priority: i32,
    name: String,
    running: bool,
    flags: u8,
}

impl From<GoalRowWire> for GoalRow {
    fn from(w: GoalRowWire) -> Self {
        Self {
            priority: w.priority,
            name: received_name(&w.name),
            running: w.running,
            flags: w.flags,
        }
    }
}

impl<'de> Deserialize<'de> for GoalRow {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        GoalRowWire::deserialize(d).map(Self::from)
    }
}

/// One goal of a selector, as the panel lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GoalRow {
    pub priority: i32,
    pub name: &'static str,
    pub running: bool,
    /// `Goal.getFlags`: MOVE 1, LOOK 2, JUMP 4, TARGET 8.
    pub flags: u8,
}

/// A mob's path, as far as the panel shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathSnapshot {
    pub nodes: Vec<[i32; 3]>,
    pub next: usize,
    pub target: [i32; 3],
    pub reached: bool,
}

/// What a watched mob looked like after its last AI step.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrainSnapshot {
    pub id: u32,
    /// `minecraft:zombie`.
    pub kind: String,
    pub species: String,
    pub custom_name: Option<String>,
    /// The level's game time at the step.
    pub game_time: i64,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub health: f32,
    pub max_health: f32,
    pub age: u32,
    pub alive: bool,
    pub no_ai: bool,
    pub target: Option<String>,
    pub last_hurt_by: Option<String>,
    pub last_hurt_by_time: i32,
    pub aggressive: bool,
    pub panicking: bool,
    pub no_action_time: i32,
    pub home: Option<([i32; 3], i32)>,
    /// `follow_range`: how far it looks for targets.
    pub follow_range: f64,
    /// The sight checks made this tick (`Sensing`): who, and whether seen.
    pub seen: Vec<(String, bool)>,
    /// The nearest player, and how far.
    pub nearest_player: Option<([f64; 3], f64)>,
    pub nav_kind: String,
    pub nav_target: Option<[i32; 3]>,
    pub nav_speed: f64,
    pub nav_stuck: bool,
    pub path: Option<PathSnapshot>,
    pub move_operation: String,
    pub move_wanted: [f64; 3],
    /// `xxa`, `yya`, `zza`: the step's movement input.
    pub input: [f32; 3],
    pub speed: f32,
    pub goals: Vec<GoalRow>,
    pub targets: Vec<GoalRow>,
    /// When it was taken; the panel shows a stale one as such. One a
    /// server sent was taken when it came.
    #[serde(skip, default = "Instant::now")]
    pub taken: Instant,
}

/// An entity's data as `/data get entity` prints it (`Entity.saveWithoutId`).
#[derive(Clone, Debug)]
pub struct DataSnapshot {
    pub id: u32,
    /// The entity's name, as the command's answer names it.
    pub name: String,
    pub data: Tag,
    pub taken: Instant,
}

/// The goals running at one AI step: the mob's age, and their names.
pub type HistoryTick = (u32, Vec<&'static str>);

/// A watched numeric NBT path and its samples (tick, value).
#[derive(Clone, Debug)]
pub struct Series {
    pub path: String,
    pub samples: VecDeque<(u64, f64)>,
    /// Why the last tick gave no number, if it did not.
    pub error: Option<String>,
}

/// One watched entity: what is wanted of it and what has been stored.
#[derive(Clone, Debug)]
pub struct Inspected {
    pub id: u32,
    pub views: Vec<View>,
    pub data: Option<DataSnapshot>,
    pub brain: Option<BrainSnapshot>,
    pub history: Vec<HistoryTick>,
    pub series: Vec<Series>,
    /// The file its AI log goes to, while `/mobai log` or the Goals window's
    /// log button logs it.
    pub log_file: Option<String>,
}

/// What a window asks of the game, done at its next server tick
/// ([`take_requests`]): what only the game can do, such as opening a file
/// where `/mobai log` opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Log the mob's AI, as `/mobai log` does.
    StartLog(u32),
    /// Stop that mob's log and close its file.
    StopLog(u32),
    /// The inspect stick, used by the player with this UUID on an entity or
    /// a block: the game checks who may, and opens or turns its page.
    Stick { player: u128, target: StickTarget },
}

/// What the inspect stick was used on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StickTarget {
    /// An entity, by its id (a player's too).
    Entity(u32),
    /// A block, and the face clicked (a unit vector, out of the block).
    Block {
        dimension: String,
        pos: [i32; 3],
        face: [i32; 3],
    },
}

/// A block the block window shows: where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockKey {
    pub dimension: String,
    pub pos: [i32; 3],
}

/// A block as the block window shows it, read once a server tick.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockSnapshot {
    /// `minecraft:repeater`, and its state properties.
    pub name: String,
    pub properties: Vec<(String, String)>,
    /// Its block entity's data, as `/data get block` prints it (in SNBT on
    /// the wire).
    #[serde(with = "crate::snbt")]
    pub entity: Option<Tag>,
    /// Block light and sky light at the block, and at the clicked face.
    pub light: [u8; 2],
    pub face_light: [u8; 2],
    pub biome: Option<String>,
    /// `getBestNeighborSignal`: the power it receives.
    pub power: i32,
    /// `getDirectSignal(pos, direction)`, by `Direction::ALL`: the strong
    /// signal it gives each way.
    pub strong: [i32; 6],
    pub random_ticks: bool,
    /// Its pending scheduled ticks: what, in how many ticks, and the priority.
    pub scheduled: Vec<(String, i64, i32)>,
    /// The block tags it is in, `#minecraft:mineable/pickaxe`.
    pub tags: Vec<String>,
    /// A content mod's block: the mod that declares it, and its template.
    pub declared_by: Option<(String, String)>,
    /// Its collision and outline boxes, in world coordinates (min x, y, z,
    /// max x, y, z), drawn in the world while the window is open.
    pub collision: Vec<[f64; 6]>,
    pub outline: Vec<[f64; 6]>,
    #[serde(skip, default = "Instant::now")]
    pub taken: Instant,
}

/// The window a server shows this client, a guest's (docs/event-horizon/dev-tools.md, "A
/// guest's windows"): which, and the interval the server sends it at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remote {
    Entity(u32, View),
    Block(BlockKey),
}

static REMOTE: Mutex<Option<(Remote, u32)>> = Mutex::new(None);
/// What this client's windows tell the server, sent at the client's next tick.
static OUTBOX: Mutex<Vec<Wire>> = Mutex::new(Vec::new());

/// The window the server shows this client, and its interval.
pub fn remote() -> Option<(Remote, u32)> {
    REMOTE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether the entity window of `id` is the server's.
pub fn is_remote_entity(id: u32) -> bool {
    matches!(remote(), Some((Remote::Entity(i, _), _)) if i == id)
}

/// Whether the block window at `key` is the server's.
pub fn is_remote_block(key: &BlockKey) -> bool {
    matches!(remote(), Some((Remote::Block(k), _)) if k == *key)
}

/// Tell the server, at the client's next tick.
pub fn send_to_server(wire: Wire) {
    OUTBOX.lock().unwrap_or_else(|e| e.into_inner()).push(wire);
}

/// What waits for the server.
pub fn take_outbox() -> Vec<Wire> {
    std::mem::take(&mut *OUTBOX.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What the server sent this client: its page in this client's store, in
/// place of the last one it sent, so the windows show it.
pub fn received(wire: Wire) {
    match wire {
        Wire::Entity(page) => {
            let shown = Remote::Entity(page.id, page.view);
            replace_remote(Some((shown, page.interval)));
            add(&[page.id], page.view);
            let data = page
                .data
                .and_then(|t| horizon_core::nbt::parse_snbt(&t).ok().map(|(tag, _)| tag));
            if let Some(data) = data {
                set_data(page.id, page.name, data);
            }
            let mut s = state();
            if let Some(mut brain) = page.brain {
                brain.id = page.id;
                brain.taken = Instant::now();
                match s.snapshots.iter_mut().find(|b| b.id == page.id) {
                    Some(old) => *old = brain,
                    None => s.snapshots.push(brain),
                }
            }
            let history: VecDeque<HistoryTick> = page
                .history
                .into_iter()
                .map(|(age, names)| (age, names.iter().map(|n| received_name(n)).collect()))
                .collect();
            match s.history.iter_mut().find(|(id, _)| *id == page.id) {
                Some((_, h)) => *h = history,
                None => s.history.push((page.id, history)),
            }
        }
        Wire::Block(page) => {
            replace_remote(Some((Remote::Block(page.key.clone()), page.interval)));
            add_block(page.key.clone(), page.face);
            let mut snapshot = page.snapshot;
            snapshot.taken = Instant::now();
            set_block(&page.key, snapshot);
        }
        Wire::Closed => replace_remote(None),
        Wire::Hello | Wire::Stop | Wire::Interval(_) => {}
    }
}

/// The server's window is now `new`: the one before closes.
fn replace_remote(new: Option<(Remote, u32)>) {
    let old = {
        let mut r = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
        let old = r.take();
        *r = new.clone();
        old
    };
    match old {
        Some((was, _)) if new.as_ref().map(|(n, _)| n) != Some(&was) => match was {
            Remote::Entity(id, view) => remove(id, Some(view)),
            Remote::Block(key) => remove_block(&key),
        },
        _ => {}
    }
}

/// The server's window closed here: tell the server to stop sending it.
pub fn close_remote() {
    if remote().is_some() {
        replace_remote(None);
        send_to_server(Wire::Stop);
    }
}

/// A window of this client asks the server for another interval.
pub fn set_remote_interval(ms: u32) {
    let mut r = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, interval)) = r.as_mut() {
        *interval = ms;
        drop(r);
        send_to_server(Wire::Interval(ms));
    }
}

/// One watched block: where, the face it was clicked on, and what is stored.
#[derive(Clone, Debug)]
pub struct InspectedBlock {
    pub key: BlockKey,
    pub face: [i32; 3],
    pub snapshot: Option<BlockSnapshot>,
}

/// The entities the tools' commands named, as the ids the store holds them
/// by, with the dimension each is read in: None for a player, whose record
/// names the dimension they are in. One list a process: the dev-tools mod's
/// tick reads them ([`watch_entries`]); a command that names one adds it
/// ([`remember`]). The store and this list stay in step
/// ([`forget_unwatched`]).
static WATCH: Mutex<Vec<(u32, Option<String>)>> = Mutex::new(Vec::new());
/// `/mobai log`: the mobs logged, each with its open file. The files close
/// when the list drains ([`stop_logs`]) or the world closes ([`reset`]).
static LOGS: Mutex<Vec<(u32, std::fs::File)>> = Mutex::new(Vec::new());
/// What the clients of guests told the server on the tools' channel
/// (`Wire::Hello`, `Wire::Stop`, `Wire::Interval`; the server never receives
/// pages), each with the player that sent it, waiting for the server's next
/// tick ([`take_server_commands`]).
static SERVER_COMMANDS: Mutex<Vec<(u128, Wire)>> = Mutex::new(Vec::new());

/// Where the tools keep their files, under the game folder.
pub const DIR: &str = "dev-tools";

/// Remember entities a command named, so the tick reads their data: each
/// with the dimension it is read in (None for a player, wherever they are).
/// One a process; a duplicate id is kept once.
pub fn remember(entries: &[(u32, Option<String>)]) {
    let mut watch = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    for (id, dimension) in entries {
        if !watch.iter().any(|(i, _)| *i == *id) {
            watch.push((*id, dimension.clone()));
        }
    }
}

/// The entities remembered ([`remember`]), in the order first named.
pub fn watch_entries() -> Vec<(u32, Option<String>)> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forget the remembered entities the store no longer watches or logs.
pub fn forget_unwatched() {
    let watched = watched();
    let logged: Vec<u32> = LOGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(id, _)| *id)
        .collect();
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(id, _)| watched.contains(id) || logged.contains(id));
}

/// Whether any mob's AI is logged, the tick's cheap check.
pub fn is_logging() -> bool {
    !LOGS.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// Writes `line` to mob `id`'s open log file, if it has one.
pub fn write_log_line(id: u32, line: &str) {
    use std::io::Write;
    let mut logs = LOGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, file)) = logs.iter_mut().find(|(i, _)| *i == id) {
        let _ = writeln!(file, "{line}");
    }
}

/// Closes every open log file: how many there were. The store's log marks
/// are not touched; [`clear_logs`] does that.
pub fn stop_logs() -> usize {
    LOGS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain(..)
        .count()
}

/// The time a log's file name carries.
fn log_stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// Opens mob `id`'s AI log in `dev-tools/logs/`, named after the mob, and
/// marks it logged: the file's path, or None when it is logged already. The
/// snapshots come from the AI step, which only watches what the store
/// lists: a log is a watch without a window.
pub fn open_log(name: &str, id: u32) -> Result<Option<String>, String> {
    let mut logs = LOGS.lock().unwrap_or_else(|e| e.into_inner());
    if logs.iter().any(|(i, _)| *i == id) {
        return Ok(None);
    }
    let dir = std::path::Path::new(DIR).join("logs");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(format!("mobai-{name}-{id}-{}.jsonl", log_stamp()));
    let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    logs.push((id, file));
    let shown = path.display().to_string();
    add_log(&[id]);
    set_log_file(id, &shown);
    Ok(Some(shown))
}

/// A guest's client told the server `wire` on the tools' channel, as the
/// player `uuid`'s client: it is read at the server's next tick
/// ([`take_server_commands`]).
pub fn push_server_command(uuid: u128, wire: Wire) {
    SERVER_COMMANDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((uuid, wire));
}

/// What the clients told the server since the last call, in order, each
/// with the player whose client said it.
pub fn take_server_commands() -> Vec<(u128, Wire)> {
    std::mem::take(&mut *SERVER_COMMANDS.lock().unwrap_or_else(|e| e.into_inner()))
}

static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());

/// Ask the game for `request`, at its next server tick.
pub fn request(request: Request) {
    let mut r = REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
    if !r.contains(&request) {
        r.push(request);
    }
}

/// The requests made since the last call, in order.
pub fn take_requests() -> Vec<Request> {
    std::mem::take(&mut *REQUESTS.lock().unwrap_or_else(|e| e.into_inner()))
}

struct Watch {
    id: u32,
    views: Vec<View>,
    paths: Vec<String>,
    /// `/mobai log`: snapshots wanted, no window.
    logged: bool,
    /// The file the log goes to.
    log_file: Option<String>,
    /// A guest's window shows it, on the guest's screen: snapshots and
    /// history wanted, no window here.
    remote: bool,
}

struct Observed {
    watch: Vec<Watch>,
    snapshots: Vec<BrainSnapshot>,
    data: Vec<DataSnapshot>,
    history: Vec<(u32, VecDeque<HistoryTick>)>,
    series: Vec<(u32, Series)>,
    blocks: Vec<InspectedBlock>,
}

/// The fast path for every mob's tick: whether anything is watched at all.
static WATCHING: AtomicBool = AtomicBool::new(false);
/// Whether any watch has a window (a view or a path): the tools' pointer follows it.
static SHOWING: AtomicBool = AtomicBool::new(false);
/// How many times [`reset`] has run: a client greets a world once per count (`Wire::Hello`).
static RESETS: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<Observed> = Mutex::new(Observed {
    watch: Vec::new(),
    snapshots: Vec::new(),
    data: Vec::new(),
    history: Vec::new(),
    series: Vec::new(),
    blocks: Vec::new(),
});

fn state() -> std::sync::MutexGuard<'static, Observed> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Observed {
    fn entry(&mut self, id: u32) -> &mut Watch {
        if let Some(i) = self.watch.iter().position(|w| w.id == id) {
            &mut self.watch[i]
        } else {
            self.watch.push(Watch {
                id,
                views: Vec::new(),
                paths: Vec::new(),
                logged: false,
                log_file: None,
                remote: false,
            });
            self.watch.last_mut().expect("just pushed")
        }
    }
    /// Drops what no watch asks for any more.
    fn prune(&mut self) {
        self.watch
            .retain(|w| !w.views.is_empty() || !w.paths.is_empty() || w.logged || w.remote);
        let ids: Vec<u32> = self.watch.iter().map(|w| w.id).collect();
        self.snapshots.retain(|s| ids.contains(&s.id));
        self.data.retain(|d| ids.contains(&d.id));
        self.history.retain(|(id, _)| {
            self.watch
                .iter()
                .any(|w| w.id == *id && (w.views.contains(&View::Goals) || w.remote))
        });
        self.series.retain(|(id, s)| {
            self.watch
                .iter()
                .any(|w| w.id == *id && w.paths.contains(&s.path))
        });
        WATCHING.store(
            !self.watch.is_empty() || !self.blocks.is_empty(),
            Ordering::Relaxed,
        );
        SHOWING.store(
            !self.blocks.is_empty()
                || self
                    .watch
                    .iter()
                    .any(|w| !w.views.is_empty() || !w.paths.is_empty()),
            Ordering::Relaxed,
        );
    }
}

/// Open `view` of these entities (by id), keeping what else is watched.
pub fn add(ids: &[u32], view: View) {
    let mut s = state();
    for &id in ids {
        let w = s.entry(id);
        if !w.views.contains(&view) {
            w.views.push(view);
        }
    }
    s.prune();
}

/// Watch a numeric NBT `path` of these entities.
pub fn add_path(ids: &[u32], path: &str) {
    let mut s = state();
    for &id in ids {
        let w = s.entry(id);
        if !w.paths.iter().any(|p| p == path) {
            w.paths.push(path.to_string());
        }
    }
    s.prune();
}

/// Close `view` of one entity, or every view of it with None.
pub fn remove(id: u32, view: Option<View>) {
    let mut s = state();
    if let Some(w) = s.watch.iter_mut().find(|w| w.id == id) {
        match view {
            Some(v) => w.views.retain(|x| *x != v),
            None => {
                w.views.clear();
                w.paths.clear();
            }
        }
    }
    s.prune();
}

/// Stop watching `path` of one entity.
pub fn remove_path(id: u32, path: &str) {
    let mut s = state();
    if let Some(w) = s.watch.iter_mut().find(|w| w.id == id) {
        w.paths.retain(|p| p != path);
    }
    s.prune();
}

/// Close `view` everywhere (None: every window of every entity).
pub fn clear(view: Option<View>) {
    let mut s = state();
    for w in &mut s.watch {
        match view {
            Some(v) => w.views.retain(|x| *x != v),
            None => {
                w.views.clear();
                w.paths.clear();
            }
        }
    }
    s.prune();
}

/// Snapshot these entities each tick for a log, with no window.
pub fn add_log(ids: &[u32]) {
    let mut s = state();
    for &id in ids {
        s.entry(id).logged = true;
    }
    s.prune();
}

/// A guest's window shows mob `id` (`on`), or stopped: the server keeps its
/// AI snapshots and history for it, with no window of its own.
pub fn set_remote(id: u32, on: bool) {
    let mut s = state();
    if on {
        s.entry(id).remote = true;
    } else if let Some(w) = s.watch.iter_mut().find(|w| w.id == id) {
        w.remote = false;
    }
    s.prune();
}

/// The goals history of one mob, for a guest's Goals page.
pub fn history_of(id: u32) -> Vec<HistoryTick> {
    state()
        .history
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, h)| h.iter().cloned().collect())
        .unwrap_or_default()
}

/// The file one entity's log goes to, for its Goals window.
pub fn set_log_file(id: u32, path: &str) {
    let mut s = state();
    s.entry(id).log_file = Some(path.to_string());
    s.prune();
}

/// One entity's log stopped: its window's mark goes, and its open file closes (dropped from
/// [`LOGS`]), so no further line is written to it.
pub fn stop_log(id: u32) {
    LOGS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(i, _)| *i != id);
    let mut s = state();
    if let Some(w) = s.watch.iter_mut().find(|w| w.id == id) {
        w.logged = false;
        w.log_file = None;
    }
    s.prune();
}

/// The logs stopped: what only they kept watched is dropped.
pub fn clear_logs() {
    let mut s = state();
    for w in &mut s.watch {
        w.logged = false;
        w.log_file = None;
    }
    s.prune();
}

/// The world closed: nothing of it is watched any more. Every watch, window,
/// path, log mark and stored snapshot goes, so an entity of the next world
/// that happens to have the same id is not shown under the old one's window.
pub fn reset() {
    RESETS.fetch_add(1, Ordering::Relaxed);
    REQUESTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    WATCH.lock().unwrap_or_else(|e| e.into_inner()).clear();
    LOGS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    SERVER_COMMANDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    *REMOTE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    OUTBOX.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut s = state();
    s.watch.clear();
    s.snapshots.clear();
    s.data.clear();
    s.history.clear();
    s.series.clear();
    s.blocks.clear();
    s.prune();
}

/// How many world closes ([`reset`]) this process has seen. It only grows.
pub fn resets() -> u64 {
    RESETS.load(Ordering::Relaxed)
}

/// Whether any window is wanted: a view or a path of some entity.
pub fn showing() -> bool {
    SHOWING.load(Ordering::Relaxed)
}

/// Stop watching every path.
pub fn clear_paths() {
    let mut s = state();
    for w in &mut s.watch {
        w.paths.clear();
    }
    s.prune();
}

/// The ids watched, in the order first named.
pub fn watched() -> Vec<u32> {
    state().watch.iter().map(|w| w.id).collect()
}

/// The paths watched of one entity.
pub fn paths_of(id: u32) -> Vec<String> {
    state()
        .watch
        .iter()
        .find(|w| w.id == id)
        .map(|w| w.paths.clone())
        .unwrap_or_default()
}

/// Whether anything is watched (the game's cheap check before it reads data).
pub fn watching() -> bool {
    WATCHING.load(Ordering::Relaxed)
}

/// The game stores a watched entity's data, once a server tick.
pub fn set_data(id: u32, name: String, data: Tag) {
    let mut s = state();
    if !s.watch.iter().any(|w| w.id == id) {
        return;
    }
    let snap = DataSnapshot {
        id,
        name,
        data,
        taken: Instant::now(),
    };
    match s.data.iter_mut().find(|old| old.id == id) {
        Some(old) => *old = snap,
        None => s.data.push(snap),
    }
}

/// The game stores a watched path's value at `tick`, or why there is none.
pub fn set_sample(id: u32, path: &str, tick: u64, value: Result<f64, String>) {
    let mut s = state();
    if !s
        .watch
        .iter()
        .any(|w| w.id == id && w.paths.iter().any(|p| p == path))
    {
        return;
    }
    let series = match s
        .series
        .iter_mut()
        .position(|(i, x)| *i == id && x.path == path)
    {
        Some(i) => &mut s.series[i].1,
        None => {
            s.series.push((
                id,
                Series {
                    path: path.to_string(),
                    samples: VecDeque::new(),
                    error: None,
                },
            ));
            &mut s.series.last_mut().expect("just pushed").1
        }
    };
    match value {
        Ok(v) => {
            series.error = None;
            series.samples.push_back((tick, v));
            while series.samples.len() > SERIES_SAMPLES {
                series.samples.pop_front();
            }
        }
        Err(e) => series.error = Some(e),
    }
}

/// Called by the server's AI step for every mob, after its goals ticked:
/// snapshots the mob when it is watched. The snapshot is built by `build`,
/// only for a watched mob, under the store's lock. Nothing is touched.
pub fn observe_entity<F>(id: u32, age: u32, build: F)
where
    F: FnOnce() -> BrainSnapshot,
{
    if !WATCHING.load(Ordering::Relaxed) {
        return;
    }
    let mut s = state();
    let Some(watch) = s.watch.iter().find(|x| x.id == id) else {
        return;
    };
    let goals_view = watch.views.contains(&View::Goals) || watch.remote;
    let snap = build();
    if goals_view {
        let running: Vec<&'static str> = snap
            .targets
            .iter()
            .chain(snap.goals.iter())
            .filter(|g| g.running)
            .map(|g| g.name)
            .collect();
        let history = match s.history.iter_mut().position(|(hid, _)| *hid == id) {
            Some(i) => &mut s.history[i].1,
            None => {
                s.history.push((id, VecDeque::new()));
                &mut s.history.last_mut().expect("just pushed").1
            }
        };
        history.push_back((age, running));
        while history.len() > HISTORY_TICKS {
            history.pop_front();
        }
    }
    match s.snapshots.iter_mut().find(|old| old.id == id) {
        Some(old) => *old = snap,
        None => s.snapshots.push(snap),
    }
}

/// The last snapshot of one mob, for the AI log.
pub fn brain_of(id: u32) -> Option<BrainSnapshot> {
    state().snapshots.iter().find(|b| b.id == id).cloned()
}

/// Open the block window of the block at `key`, clicked on `face`.
pub fn add_block(key: BlockKey, face: [i32; 3]) {
    let mut s = state();
    match s.blocks.iter_mut().find(|b| b.key == key) {
        Some(b) => b.face = face,
        None => s.blocks.push(InspectedBlock {
            key,
            face,
            snapshot: None,
        }),
    }
    s.prune();
}

/// Close the block window of the block at `key`.
pub fn remove_block(key: &BlockKey) {
    let mut s = state();
    s.blocks.retain(|b| b.key != *key);
    s.prune();
}

/// The game stores a watched block's facts, once a server tick.
pub fn set_block(key: &BlockKey, snapshot: BlockSnapshot) {
    let mut s = state();
    if let Some(b) = s.blocks.iter_mut().find(|b| b.key == *key) {
        b.snapshot = Some(snapshot);
    }
}

/// The watched blocks, in the order opened.
pub fn blocks() -> Vec<InspectedBlock> {
    state().blocks.clone()
}

/// Every watched entity, in the order first named, with what has been stored for it.
pub fn snapshots() -> Vec<Inspected> {
    let s = state();
    s.watch
        .iter()
        .map(|w| Inspected {
            id: w.id,
            views: w.views.clone(),
            data: s.data.iter().find(|d| d.id == w.id).cloned(),
            brain: s.snapshots.iter().find(|b| b.id == w.id).cloned(),
            history: s
                .history
                .iter()
                .find(|(id, _)| *id == w.id)
                .map(|(_, h)| h.iter().cloned().collect())
                .unwrap_or_default(),
            series: s
                .series
                .iter()
                .filter(|(id, _)| *id == w.id)
                .map(|(_, x)| x.clone())
                .collect(),
            log_file: w.log_file.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The store is one static: the tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn views_and_paths_come_and_go() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear(None);
        add(&[3, 3, 5], View::Data);
        add(&[5], View::Goals);
        add_path(&[3], "Health");
        assert_eq!(watched(), vec![3, 5]);
        assert!(watching());
        remove(3, Some(View::Data));
        // The path keeps 3 watched.
        assert_eq!(watched(), vec![3, 5]);
        remove_path(3, "Health");
        assert_eq!(watched(), vec![5]);
        // A log keeps an entity watched without a window.
        add_log(&[9]);
        assert_eq!(watched(), vec![5, 9]);
        assert!(showing());
        clear(None);
        assert_eq!(watched(), vec![9]);
        assert!(watching() && !showing());
        clear_logs();
        assert!(watched().is_empty());
        add(&[5], View::Data);
        add(&[5], View::Goals);
        clear(Some(View::Goals));
        assert_eq!(watched(), vec![5]);
        clear(Some(View::Data));
        assert!(watched().is_empty());
        assert!(!watching());
        assert!(snapshots().is_empty());
    }

    #[test]
    fn data_and_samples_are_kept_for_watched_ids_only() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear(None);
        add(&[7], View::Data);
        add_path(&[7], "Health");
        set_data(7, "Zombie".into(), Tag::Compound(Default::default()));
        set_data(8, "Cow".into(), Tag::Compound(Default::default()));
        set_sample(7, "Health", 1, Ok(20.0));
        set_sample(7, "Health", 2, Err("not a number".into()));
        set_sample(7, "Pos", 1, Ok(1.0));
        let all = snapshots();
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].data.as_ref().map(|d| d.name.as_str()),
            Some("Zombie")
        );
        assert!(all[0].brain.is_none());
        assert_eq!(all[0].series.len(), 1);
        assert_eq!(all[0].series[0].samples.len(), 1);
        assert_eq!(all[0].series[0].error.as_deref(), Some("not a number"));
        clear(None);
    }

    #[test]
    fn an_unwatched_mob_is_never_snapshotted() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let never = || -> BrainSnapshot { panic!("an unwatched mob was snapshotted") };
        // Nothing is watched: the store skips every mob.
        observe_entity(7, 0, never);
        // Another entity is watched, so the fast path is open; this one is not.
        add(&[3], View::Goals);
        assert!(watching());
        observe_entity(7, 0, never);
        reset();
    }

    #[test]
    fn a_world_close_resets_the_whole_store() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear(None);
        add(&[7], View::Data);
        add_path(&[7], "Health");
        add_log(&[8]);
        set_data(7, "Zombie".into(), Tag::Compound(Default::default()));
        set_sample(7, "Health", 1, Ok(20.0));
        assert!(watching() && showing());
        reset();
        assert!(watched().is_empty());
        assert!(!watching() && !showing());
        assert!(snapshots().is_empty());
        assert!(brain_of(8).is_none());
        // A log mark does not survive either: the next world's entity 8 is not snapshotted.
        assert!(paths_of(7).is_empty());
    }

    #[test]
    fn a_block_window_keeps_its_block_watched_until_it_closes() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let key = BlockKey {
            dimension: "minecraft:overworld".into(),
            pos: [1, 64, -2],
        };
        add_block(key.clone(), [0, 1, 0]);
        add_block(key.clone(), [1, 0, 0]);
        assert!(watching() && showing());
        let all = blocks();
        assert_eq!(all.len(), 1, "one window per block");
        assert_eq!(all[0].face, [1, 0, 0]);
        // A block nobody watches gets no snapshot.
        let other = BlockKey {
            dimension: "minecraft:the_nether".into(),
            pos: [1, 64, -2],
        };
        set_block(
            &other,
            BlockSnapshot {
                name: "minecraft:stone".into(),
                properties: Vec::new(),
                entity: None,
                light: [0, 15],
                face_light: [0, 15],
                biome: None,
                power: 0,
                strong: [0; 6],
                random_ticks: false,
                scheduled: Vec::new(),
                tags: Vec::new(),
                declared_by: None,
                collision: Vec::new(),
                outline: Vec::new(),
                taken: Instant::now(),
            },
        );
        assert!(blocks()[0].snapshot.is_none());
        remove_block(&key);
        assert!(!watching() && !showing());
        add_block(key, [0, 1, 0]);
        reset();
        assert!(blocks().is_empty());
    }

    #[test]
    fn a_page_the_server_sends_shows_here_until_it_closes() {
        use crate::wire::{EntityPage, Wire};
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let page = |id: u32, view: View| {
            Wire::Entity(EntityPage {
                id,
                view,
                name: "Pig".into(),
                data: Some("{Health:10.0f}".into()),
                brain: None,
                history: vec![(4, vec!["Float".into(), "Stroll".into()])],
                interval: 500,
            })
        };
        received(page(9, View::Goals));
        let all = snapshots();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].views, [View::Goals]);
        assert_eq!(all[0].data.as_ref().map(|d| d.name.as_str()), Some("Pig"));
        assert_eq!(all[0].history, [(4, vec!["Float", "Stroll"])]);
        assert_eq!(remote(), Some((Remote::Entity(9, View::Goals), 500)));
        assert!(is_remote_entity(9) && showing());
        // The next page replaces the window; a new interval goes to the server.
        received(page(9, View::Senses));
        assert_eq!(snapshots()[0].views, [View::Senses]);
        set_remote_interval(2000);
        assert_eq!(remote().map(|(_, ms)| ms), Some(2000));
        // Closing it here tells the server to stop.
        close_remote();
        assert!(!showing() && remote().is_none());
        let out = take_outbox();
        assert!(
            matches!(out[..], [Wire::Interval(2000), Wire::Stop]),
            "{out:?}"
        );
        // The server's own end closes it too, and sends nothing back.
        received(page(3, View::Data));
        received(Wire::Closed);
        assert!(!showing() && take_outbox().is_empty());
        reset();
    }

    #[test]
    fn a_stopped_log_closes_its_file_and_the_others_stay_open() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let dir = std::env::temp_dir().join(format!("eh-observe-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let before = std::env::current_dir().expect("a working folder");
        std::env::set_current_dir(&dir).expect("into the scratch folder");
        let opened = open_log("Cow", 4).and_then(|_| open_log("Pig", 6));
        stop_log(4);
        let still_logging = is_logging();
        let pig_mark = snapshots()
            .into_iter()
            .find(|w| w.id == 6)
            .and_then(|w| w.log_file);
        stop_log(6);
        let idle = !is_logging();
        std::env::set_current_dir(before).expect("back to the working folder");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(opened.is_ok(), "{opened:?}");
        assert!(still_logging, "pig's log stays open after cow's stops");
        assert!(pig_mark.is_some(), "pig's window keeps its log mark");
        assert!(idle, "no log is open once the last one stops");
    }

    #[test]
    fn one_log_stops_without_the_others() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        add(&[4], View::Goals);
        add_log(&[4, 6]);
        set_log_file(4, "dev-tools/logs/a.jsonl");
        set_log_file(6, "dev-tools/logs/b.jsonl");
        stop_log(4);
        // 4 keeps its window, 6 its log.
        assert_eq!(watched(), vec![4, 6]);
        let all = snapshots();
        assert_eq!(all[0].log_file, None);
        assert_eq!(all[1].log_file.as_deref(), Some("dev-tools/logs/b.jsonl"));
        stop_log(6);
        assert_eq!(watched(), vec![4]);
        // Requests come once each, in order, and a world close drops them.
        request(Request::StartLog(4));
        request(Request::StartLog(4));
        request(Request::StopLog(4));
        assert_eq!(
            take_requests(),
            vec![Request::StartLog(4), Request::StopLog(4)]
        );
        assert!(take_requests().is_empty());
        request(Request::StartLog(4));
        reset();
        assert!(take_requests().is_empty());
    }

    #[test]
    fn the_servers_inbox_holds_each_players_commands_until_read() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        // Nothing waits: taking drains.
        assert!(take_server_commands().is_empty());
        // A guest's client says it shows the windows and asks for another
        // interval; another's says its window closed. Each keeps its player.
        push_server_command(7, Wire::Hello);
        push_server_command(7, Wire::Interval(250));
        push_server_command(9, Wire::Stop);
        // A page a client sent by mistake is pushed as-is: the reader drops it.
        push_server_command(
            7,
            Wire::Entity(crate::wire::EntityPage {
                id: 1,
                view: View::Data,
                name: String::new(),
                data: None,
                brain: None,
                history: Vec::new(),
                interval: 0,
            }),
        );
        let taken = take_server_commands();
        assert!(
            matches!(
                &taken[..],
                [
                    (7, Wire::Hello),
                    (7, Wire::Interval(250)),
                    (9, Wire::Stop),
                    (7, Wire::Entity(_))
                ]
            ),
            "{taken:?}"
        );
        assert!(take_server_commands().is_empty());
        // A world close drops what waited.
        push_server_command(7, Wire::Hello);
        reset();
        assert!(take_server_commands().is_empty());
    }

    #[test]
    fn remembered_entities_come_and_go_with_the_watches() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let dim = "minecraft:overworld".to_string();
        // One a player, wherever they are; one of a dimension, kept once.
        remember(&[(7, None), (8, Some(dim.clone())), (8, Some(dim.clone()))]);
        assert_eq!(watch_entries(), vec![(7, None), (8, Some(dim.clone()))]);
        // The store watching nothing and no log open drops them; a watch or
        // a log keeps one.
        forget_unwatched();
        assert!(watch_entries().is_empty());
        remember(&[(7, None)]);
        add(&[7], View::Data);
        remember(&[(8, Some(dim.clone()))]);
        let cow = open_log("Cow", 8).unwrap().expect("a new log");
        forget_unwatched();
        assert_eq!(
            watch_entries(),
            vec![(7, None), (8, Some("minecraft:overworld".into()))]
        );
        // A world close forgets them and closes the logs.
        assert!(is_logging());
        std::fs::remove_file(&cow).unwrap();
        reset();
        assert!(watch_entries().is_empty());
        assert!(!is_logging());
        // A log opens once per mob, under the tools' folder.
        let path = open_log("Zombie", 8).unwrap().expect("a new log");
        assert!(
            path.starts_with("dev-tools/logs/mobai-Zombie-8-") && path.ends_with(".jsonl"),
            "{path}"
        );
        assert!(open_log("Zombie", 8).unwrap().is_none());
        std::fs::remove_file(&path).unwrap();
        let _ = std::fs::remove_dir(std::path::Path::new(DIR).join("logs"));
        let _ = std::fs::remove_dir(DIR);
        // Closing stops them all: how many there were.
        assert_eq!(stop_logs(), 1);
        assert!(!is_logging());
    }

    #[test]
    fn resets_counts_each_world_close_and_nothing_else() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let before = resets();
        add(&[3], View::Data);
        add_path(&[3], "Health");
        push_server_command(7, Wire::Hello);
        send_to_server(Wire::Hello);
        clear(None);
        assert_eq!(resets(), before, "only reset counts");
        reset();
        assert_eq!(resets(), before + 1);
        reset();
        assert_eq!(resets(), before + 2);
    }
}
