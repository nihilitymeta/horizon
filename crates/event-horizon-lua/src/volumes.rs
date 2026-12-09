//! Volumes (EVE-74): a Lua mod's drives of files in the world save, as ComputerCraft keeps a computer's
//! files in `computercraft/computer/<id>/`. `horizon.volume(id)` gives a `VolumeRef` with `list`, `read`,
//! `write`, `append`, `delete`, `exists`, `is_dir`, `mkdir`, `move`, `copy`, `size` and `free`;
//! `horizon.copy_volume(from, to)` copies one volume's files into an empty one. Lua strings are binary
//! safe, so a file holds any bytes. Files are server only and never synced: a client turn has no volume.
//!
//! Where: the platform's per-save file service (`ConfigServerHost::world_data_files`), which is bound to
//! the native mod running, the Lua host, so its root is `<world>/horizon-mod-data/event_horizon_lua/`.
//! A volume is the folder `volumes/<lua mod id>/<volume id>/` there. A mod names only volume ids, so it
//! reaches only its own folder and needs no power, as with attachments. The service opens no link,
//! writes each file atomically (a temp file, then a rename) and goes with the save when it is copied,
//! backed up or deleted.
//!
//! Paths are relative and `/`-separated. Empty and `.` parts are dropped, so `""`, `"/"` and `"."` all
//! name the volume's root; `..` is refused. A name is 1 to [`MAX_NAME_BYTES`] bytes of ASCII letters,
//! digits, space, `_`, `-`, `.` and `+`, not ending in `.` or a space, and not a Windows device name; a
//! path has at most [`MAX_DEPTH`] parts and [`MAX_PATH_BYTES`] bytes.
//!
//! Folders: the file service keeps files only, and a delete leaves the folder behind. A folder made
//! with `mkdir` holds the empty marker file [`MARKER`]; `#` is outside a name's characters, so no Lua
//! path can reach it (as attachments' `#index`). A folder exists while it holds the marker or anything
//! that exists; an empty folder left by deletes does not.
//!
//! Quotas, the owner's (`[limits]`, see `powers::Limits`): the bytes of a volume's files
//! (`volume_bytes`, ComputerCraft's 1 MiB by default), its entries, files and folders alike
//! (`volume_entries`), and the volumes one mod may have (`volumes_per_mod`). A call that would go over
//! one is refused, with the reason, and changes nothing. Usage is counted by walking the volume, at most
//! [`MAX_SCAN`] entries; one walk serves a whole turn until it writes (`Void::volume_scans`), so a
//! terminal listing its tree walks once.
//!
//! Costs: a read (`list`, `read`, `exists`, `is_dir`, `size`, `free`) 2 units of the turn's budget, a
//! write 10, `copy_volume` 50. Every call needs the server host of a server turn: a client turn or a
//! turn with no host raises `not available in this hook`. A refused call raises a Lua error naming the
//! method and the reason.

use std::collections::{BTreeMap, BTreeSet};

use mlua::{AnyUserData, Error, Lua, MultiValue, Table, UserData, UserDataMethods, Value};
use mod_api::{ConfigEntryKind, ConfigFileError, ConfigFiles, ConfigPath};

use crate::handles::{Args, refusal_text, server_of};
use crate::host::warn_once;
use crate::hostcall::{TurnHost, Void, host_call};

/// The longest volume id, in bytes: `[a-z0-9_-]`, as a circuit's 32 hex digits or a uuid fits.
pub const MAX_ID_BYTES: usize = 64;
/// The longest name in a path, in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// The most parts a path may have.
pub const MAX_DEPTH: usize = 8;
/// The longest path, in bytes, after its empty and `.` parts are dropped.
pub const MAX_PATH_BYTES: usize = 255;
/// The most entries a walk of one volume visits before it gives up: more than any quota allows, so
/// only a folder filled by hand reaches it.
pub const MAX_SCAN: usize = 16_384;
/// The marker file of a folder `mkdir` made. Outside a name's characters, so no Lua path names it.
pub const MARKER: &str = "#dir";
/// The folder of every mod's volumes, in the Lua host's per-save folder.
const VOLUMES: &str = "volumes";
/// A page of the file service's listing.
const PAGE: u32 = 1024;

const READ_COST: u32 = 2;
const WRITE_COST: u32 = 10;
const COPY_VOLUME_COST: u32 = 50;

/// A `VolumeRef` method or `horizon.copy_volume`: its op, its Lua name and its argument count.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    List,
    Read,
    Write,
    Append,
    Delete,
    Exists,
    IsDir,
    Mkdir,
    Move,
    Copy,
    Size,
    Free,
    CopyVolume,
}

const METHODS: &[(&str, Op)] = &[
    ("list", Op::List),
    ("read", Op::Read),
    ("write", Op::Write),
    ("append", Op::Append),
    ("delete", Op::Delete),
    ("exists", Op::Exists),
    ("is_dir", Op::IsDir),
    ("mkdir", Op::Mkdir),
    ("move", Op::Move),
    ("copy", Op::Copy),
    ("size", Op::Size),
    ("free", Op::Free),
];

impl Op {
    fn of(op: &str) -> Option<Op> {
        if op == COPY_VOLUME_OP {
            return Some(Op::CopyVolume);
        }
        let name = op.strip_prefix("VolumeRef::")?;
        METHODS.iter().find(|(n, _)| *n == name).map(|(_, op)| *op)
    }

    /// The op string `host_call` carries.
    fn op(self) -> &'static str {
        match self {
            Op::List => "VolumeRef::list",
            Op::Read => "VolumeRef::read",
            Op::Write => "VolumeRef::write",
            Op::Append => "VolumeRef::append",
            Op::Delete => "VolumeRef::delete",
            Op::Exists => "VolumeRef::exists",
            Op::IsDir => "VolumeRef::is_dir",
            Op::Mkdir => "VolumeRef::mkdir",
            Op::Move => "VolumeRef::move",
            Op::Copy => "VolumeRef::copy",
            Op::Size => "VolumeRef::size",
            Op::Free => "VolumeRef::free",
            Op::CopyVolume => COPY_VOLUME_OP,
        }
    }

    /// The name a refusal gives.
    fn method(self) -> &'static str {
        match self {
            Op::List => "VolumeRef:list",
            Op::Read => "VolumeRef:read",
            Op::Write => "VolumeRef:write",
            Op::Append => "VolumeRef:append",
            Op::Delete => "VolumeRef:delete",
            Op::Exists => "VolumeRef:exists",
            Op::IsDir => "VolumeRef:is_dir",
            Op::Mkdir => "VolumeRef:mkdir",
            Op::Move => "VolumeRef:move",
            Op::Copy => "VolumeRef:copy",
            Op::Size => "VolumeRef:size",
            Op::Free => "VolumeRef:free",
            Op::CopyVolume => "horizon.copy_volume",
        }
    }

    fn args(self) -> usize {
        match self {
            Op::Free => 0,
            Op::Write | Op::Append | Op::Move | Op::Copy | Op::CopyVolume => 2,
            _ => 1,
        }
    }

    fn cost(self) -> u32 {
        match self {
            Op::List | Op::Read | Op::Exists | Op::IsDir | Op::Size | Op::Free => READ_COST,
            Op::CopyVolume => COPY_VOLUME_COST,
            _ => WRITE_COST,
        }
    }
}

const COPY_VOLUME_OP: &str = "copy_volume";

/// A volume handle: its id. The mod it belongs to is the turn's (`TurnScope::owner`), so a handle
/// passed to another mod names that mod's volume of the same id, never this one's.
pub(crate) struct VolumeRef(String);

impl UserData for VolumeRef {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        for (name, op) in METHODS {
            let op = op.op();
            methods.add_function(
                *name,
                move |lua, (this, args): (AnyUserData, MultiValue)| host_call(lua, op, this, args),
            );
        }
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, this, ()| {
            Ok(format!("VolumeRef({})", this.0))
        });
    }
}

/// The receiver of `horizon.copy_volume`, which has no volume of its own.
struct Library;

impl UserData for Library {}

/// Installs `horizon.volume` and `horizon.copy_volume`.
pub(crate) fn install(lua: &Lua, horizon: &Table) -> mlua::Result<()> {
    let volume = lua.create_function(|lua, id: Value| {
        let id = id_of(&id).map_err(|why| Error::runtime(format!("horizon.volume: {why}")))?;
        lua.create_userdata(VolumeRef(id))
    })?;
    horizon.raw_set("volume", volume)?;
    let library = lua.create_userdata(Library)?;
    let copy = lua.create_function(move |lua, args: MultiValue| {
        host_call(lua, COPY_VOLUME_OP, library.clone(), args)
    })?;
    horizon.raw_set("copy_volume", copy)?;
    Ok(())
}

/// What a volume operation costs, or `None` when `op` is not one.
pub(crate) fn cost(op: &str) -> Option<u32> {
    Op::of(op).map(Op::cost)
}

/// A volume id: 1 to [`MAX_ID_BYTES`] of `a-z`, `0-9`, `_` and `-`.
fn id_of(value: &Value) -> Result<String, String> {
    let Value::String(text) = value else {
        return Err(format!(
            "a volume id is a string, not {}",
            value.type_name()
        ));
    };
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ID_BYTES {
        return Err(format!("a volume id is 1 to {MAX_ID_BYTES} bytes"));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    {
        return Err("a volume id holds only a-z, 0-9, _ and -".to_owned());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A volume id from a `VolumeRef` or a string.
fn id_or_ref(value: &Value) -> Result<String, String> {
    if let Value::UserData(data) = value
        && let Ok(volume) = data.borrow::<VolumeRef>()
    {
        return Ok(volume.0.clone());
    }
    id_of(value)
}

/// `path` checked and made canonical: its parts joined by `/`, without empty and `.` parts; `""` for
/// the root.
pub(crate) fn clean_path(path: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err("a path may not use ..".to_owned()),
            name => {
                check_name(name)?;
                parts.push(name);
            }
        }
    }
    if parts.len() > MAX_DEPTH {
        return Err(format!("a path has at most {MAX_DEPTH} parts"));
    }
    let joined = parts.join("/");
    if joined.len() > MAX_PATH_BYTES {
        return Err(format!("a path is at most {MAX_PATH_BYTES} bytes"));
    }
    Ok(joined)
}

fn check_name(name: &str) -> Result<(), String> {
    if name.len() > MAX_NAME_BYTES {
        return Err(format!("a name is at most {MAX_NAME_BYTES} bytes"));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-' | b'.' | b'+'))
    {
        return Err(format!(
            "{name:?}: a name holds only letters, digits, space, _, -, . and +"
        ));
    }
    if !ConfigPath::is_valid_name(name) {
        return Err(format!(
            "{name:?}: a name may not end in . or a space, or be a device name"
        ));
    }
    Ok(())
}

/// What is in a volume: every entry that exists, by path (the root excluded), and the bytes of its
/// files.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scan {
    entries: BTreeMap<String, Entry>,
    bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    dir: bool,
    len: u64,
}

impl Scan {
    fn get(&self, path: &str) -> Option<Entry> {
        if path.is_empty() {
            return Some(Entry { dir: true, len: 0 });
        }
        self.entries.get(path).copied()
    }

    /// The entries directly in `folder`, by name.
    fn children(&self, folder: &str) -> Vec<(&str, Entry)> {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        self.entries
            .range::<str, _>((
                std::ops::Bound::Included(prefix.as_str()),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(path, _)| path.starts_with(&prefix))
            .filter_map(|(path, entry)| {
                let name = &path[prefix.len()..];
                (!name.contains('/')).then_some((name, *entry))
            })
            .collect()
    }

    /// `path` and everything under it.
    fn subtree<'a>(&'a self, path: &'a str) -> impl Iterator<Item = (&'a String, Entry)> + 'a {
        let prefix = format!("{path}/");
        self.entries
            .iter()
            .filter(move |(p, _)| p.as_str() == path || p.starts_with(&prefix))
            .map(|(p, e)| (p, *e))
    }

    /// The folders of `path` that do not exist yet, outermost first; refused when one of them is a file.
    fn missing_parents(&self, path: &str) -> Result<Vec<String>, String> {
        let mut missing = Vec::new();
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            let parent = &path[..at + slash];
            match self.entries.get(parent) {
                Some(entry) if !entry.dir => return Err(format!("{parent} is a file")),
                Some(_) => {}
                None => missing.push(parent.to_owned()),
            }
            at += slash + 1;
        }
        Ok(missing)
    }
}

/// The file service's path of `rel` in volume `id` of mod `owner`.
fn service_path(owner: &str, id: &str, rel: &str) -> Result<ConfigPath, String> {
    let path = if rel.is_empty() {
        format!("{VOLUMES}/{owner}/{id}")
    } else {
        format!("{VOLUMES}/{owner}/{id}/{rel}")
    };
    ConfigPath::new(&path).map_err(|_| format!("{path:?} is not a path the save can hold"))
}

fn file_error(error: ConfigFileError) -> String {
    match error {
        ConfigFileError::NoWorld => "no world is open".to_owned(),
        ConfigFileError::NoCallingMod => "no mod is running".to_owned(),
        other => format!("the save's file service refused: {other:?}"),
    }
}

/// Every page of the file service's listing of `folder`; an empty list when it is missing.
fn list_all(
    files: &dyn ConfigFiles,
    folder: &ConfigPath,
) -> Result<Vec<mod_api::ConfigEntry>, String> {
    let mut out: Vec<mod_api::ConfigEntry> = Vec::new();
    loop {
        let after = out.last().map(|entry| entry.name.clone());
        let page = match files.list(folder, after.as_deref(), PAGE) {
            Ok(page) => page,
            Err(ConfigFileError::NotFound) if out.is_empty() => return Ok(Vec::new()),
            Err(error) => return Err(file_error(error)),
        };
        let full = page.len() == PAGE as usize;
        out.extend(page);
        if !full {
            return Ok(out);
        }
    }
}

/// Walks volume `id` of `owner`: its files, its marked folders and every folder above them.
fn scan(files: &dyn ConfigFiles, owner: &str, id: &str) -> Result<Scan, String> {
    let mut files_found: BTreeMap<String, u64> = BTreeMap::new();
    let mut marked: BTreeSet<String> = BTreeSet::new();
    let mut folders = vec![(String::new(), 0usize)];
    let mut visited = 0usize;
    while let Some((folder, depth)) = folders.pop() {
        for entry in list_all(files, &service_path(owner, id, &folder)?)? {
            visited += 1;
            if visited > MAX_SCAN {
                return Err(format!("the volume holds more than {MAX_SCAN} entries"));
            }
            let name = entry.name.as_str();
            let path = if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            };
            match entry.stat.kind {
                ConfigEntryKind::File if name == MARKER => {
                    marked.insert(folder.clone());
                }
                // A name a Lua path cannot hold (put there by hand) is not part of the volume.
                _ if check_name(name).is_err() => {}
                ConfigEntryKind::File => {
                    files_found.insert(path, entry.stat.len);
                }
                ConfigEntryKind::Folder if depth < MAX_DEPTH => folders.push((path, depth + 1)),
                _ => {}
            }
        }
    }
    let mut scan = Scan::default();
    // Every folder above `path` exists: it holds `path`.
    let live = |path: &str, entries: &mut BTreeMap<String, Entry>| {
        let mut at = path.len();
        while let Some(slash) = path[..at].rfind('/') {
            entries
                .entry(path[..slash].to_owned())
                .or_insert(Entry { dir: true, len: 0 });
            at = slash;
        }
    };
    for (path, len) in files_found {
        scan.bytes += len;
        live(&path, &mut scan.entries);
        scan.entries.insert(path, Entry { dir: false, len });
    }
    for folder in marked.into_iter().filter(|f| !f.is_empty()) {
        live(&folder, &mut scan.entries);
        scan.entries
            .entry(folder)
            .or_insert(Entry { dir: true, len: 0 });
    }
    Ok(scan)
}

fn refuse(owner: &str, method: &str, why: &str) -> Error {
    let reason = refusal_text(why);
    warn_once(owner, &format!("{owner}: {method} refused: {reason}"));
    Error::runtime(format!("{method}: {reason}"))
}

/// One volume operation in a server turn, with what the turn knows.
struct Call<'a> {
    files: &'a dyn ConfigFiles,
    owner: &'a str,
    limits: &'a crate::powers::Limits,
    void: &'a Void,
}

impl Call<'_> {
    /// What is in volume `id`: the turn's walk of it, or a new one.
    fn scan(&self, id: &str) -> Result<Scan, String> {
        if let Some(scan) = self.void.volume_scan(id) {
            return Ok(scan);
        }
        let scan = scan(self.files, self.owner, id)?;
        self.void.keep_volume_scan(id, scan.clone());
        Ok(scan)
    }

    fn write_file(&self, id: &str, rel: &str, bytes: &[u8]) -> Result<(), String> {
        self.void.forget_volume_scan(id);
        self.files
            .write(&service_path(self.owner, id, rel)?, bytes)
            .map_err(file_error)
    }

    fn delete_file(&self, id: &str, rel: &str) -> Result<(), String> {
        self.void.forget_volume_scan(id);
        match self.files.delete(&service_path(self.owner, id, rel)?) {
            Ok(()) | Err(ConfigFileError::NotFound) => Ok(()),
            Err(error) => Err(file_error(error)),
        }
    }

    fn read_file(&self, id: &str, rel: &str) -> Result<Vec<u8>, String> {
        self.files
            .read(&service_path(self.owner, id, rel)?)
            .map_err(file_error)
    }

    /// Refuses to start volume `id` when it has no folder yet and the mod has `volumes_per_mod`
    /// volumes already. A volume emptied by deletes keeps its folder (the file service removes files
    /// only), so it keeps its place in the count.
    fn check_new_volume(&self, id: &str, scan: &Scan) -> Result<(), String> {
        if !scan.entries.is_empty() {
            return Ok(());
        }
        let folder = ConfigPath::new(&format!("{VOLUMES}/{}", self.owner))
            .map_err(|_| "the mod's volumes folder is not a path the save can hold".to_owned())?;
        let mut count = 0usize;
        for entry in list_all(self.files, &folder)? {
            if entry.stat.kind != ConfigEntryKind::Folder {
                continue;
            }
            if entry.name == id {
                return Ok(());
            }
            count += 1;
        }
        let cap = self.limits.volumes_per_mod as usize;
        if count >= cap {
            return Err(format!("the mod has {count} volumes, the most it may have"));
        }
        Ok(())
    }

    /// Refuses a change that leaves volume `scan` with `bytes` bytes and `entries` entries over the
    /// owner's limits.
    fn check_quota(&self, bytes: u64, entries: usize) -> Result<(), String> {
        let max_bytes = self.limits.volume_bytes;
        if bytes > max_bytes {
            return Err(format!(
                "the volume would hold {bytes} bytes, more than {max_bytes}"
            ));
        }
        let max_entries = self.limits.volume_entries as usize;
        if entries > max_entries {
            return Err(format!(
                "the volume would hold {entries} entries, more than {max_entries}"
            ));
        }
        Ok(())
    }

    /// Writes `bytes` to the file `rel` of volume `id`, within the quotas.
    fn put(&self, id: &str, rel: &str, bytes: &[u8]) -> Result<(), String> {
        if rel.is_empty() {
            return Err("the root is a folder".to_owned());
        }
        let scan = self.scan(id)?;
        let old = match scan.get(rel) {
            Some(entry) if entry.dir => return Err(format!("{rel} is a folder")),
            Some(entry) => Some(entry.len),
            None => None,
        };
        let parents = scan.missing_parents(rel)?;
        let added = parents.len() + usize::from(old.is_none());
        self.check_quota(
            scan.bytes - old.unwrap_or(0) + bytes.len() as u64,
            scan.entries.len() + added,
        )?;
        self.check_new_volume(id, &scan)?;
        self.write_file(id, rel, bytes)
    }

    /// Copies the files and folders of `from` in volume `src` to `to` in volume `dst`, `to` being free.
    fn copy_tree(
        &self,
        scan: &Scan,
        src: &str,
        from: &str,
        dst: &str,
        to: &str,
    ) -> Result<(), String> {
        let entries: Vec<(String, Entry)> = scan
            .subtree(from)
            .map(|(path, entry)| (path.clone(), entry))
            .collect();
        for (path, entry) in entries {
            let rest = &path[from.len()..];
            let target = format!("{to}{rest}");
            let target = target.trim_start_matches('/');
            if entry.dir {
                // Keep empty folders: a marker in each folder costs nothing and survives the copy.
                self.write_file(dst, &format!("{target}/{MARKER}"), &[])?;
            } else {
                let bytes = self.read_file(src, &path)?;
                self.write_file(dst, target, &bytes)?;
            }
        }
        Ok(())
    }

    /// `copy_tree` into `to` of volume `dst`, `to` being free; when a write fails, what it wrote is
    /// removed again, so a refused copy leaves nothing behind.
    fn copy_or_nothing(
        &self,
        scan: &Scan,
        src: &str,
        from: &str,
        dst: &str,
        to: &str,
    ) -> Result<(), String> {
        let copied = self.copy_tree(scan, src, from, dst, to);
        if copied.is_err()
            && let Ok(after) = self.scan(dst)
        {
            // Best effort: the error the copy met is the one the mod hears.
            let _ = self.remove_tree(dst, &after, to);
        }
        copied
    }

    /// Deletes `rel` of volume `id` and everything under it, deepest first, markers included.
    fn remove_tree(&self, id: &str, scan: &Scan, rel: &str) -> Result<(), String> {
        let mut paths: Vec<(String, Entry)> = scan
            .subtree(rel)
            .map(|(path, entry)| (path.clone(), entry))
            .collect();
        paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.matches('/').count()));
        for (path, entry) in paths {
            if entry.dir {
                self.delete_file(id, &format!("{path}/{MARKER}"))?;
            } else {
                self.delete_file(id, &path)?;
            }
        }
        Ok(())
    }
}

/// Runs volume operation `op` (whose `cost` is `Some`) against the turn's host.
pub(crate) fn run(
    lua: &Lua,
    host: &mut TurnHost<'_>,
    op: &str,
    this: &AnyUserData,
    args: MultiValue,
    void: &Void,
) -> mlua::Result<Value> {
    let Some(op) = Op::of(op) else {
        return Err(Error::runtime(format!("unknown host call {op}")));
    };
    let owner = void.owner().to_owned();
    let method = op.method();
    let args = Args::new(method, args, op.args())?;
    let fail = |why: String| refuse(&owner, method, &why);
    let id = if op == Op::CopyVolume {
        String::new()
    } else {
        this.borrow::<VolumeRef>()
            .map_err(|_| Error::runtime(format!("{method}: the receiver must be a VolumeRef")))?
            .0
            .clone()
    };
    let path_arg = |index: usize| -> mlua::Result<String> {
        let path: String = args.get(index)?;
        clean_path(&path).map_err(&fail)
    };
    let server = server_of(host)?;
    let call = Call {
        files: server.world_data_files(),
        owner: &owner,
        limits: void.limits(),
        void,
    };
    match op {
        Op::List => {
            let rel = path_arg(0)?;
            let scan = call.scan(&id).map_err(fail)?;
            match scan.get(&rel) {
                Some(entry) if entry.dir => {}
                Some(_) => return Err(fail(format!("{rel} is a file"))),
                None => return Err(fail(format!("no folder {rel}"))),
            }
            let names = lua.create_table()?;
            for (i, (name, _)) in scan.children(&rel).into_iter().enumerate() {
                names.raw_set(i + 1, name)?;
            }
            Ok(Value::Table(names))
        }
        Op::Read => {
            let rel = path_arg(0)?;
            let scan = call.scan(&id).map_err(fail)?;
            match scan.get(&rel) {
                None => Ok(Value::Nil),
                Some(entry) if entry.dir => Err(fail(format!("{} is a folder", shown(&rel)))),
                Some(_) => match call.read_file(&id, &rel) {
                    Ok(bytes) => Ok(Value::String(lua.create_string(&bytes)?)),
                    Err(why) => Err(fail(why)),
                },
            }
        }
        Op::Write | Op::Append => {
            let rel = path_arg(0)?;
            let data = args.bytes(1)?;
            let bytes = if op == Op::Append {
                let scan = call.scan(&id).map_err(fail)?;
                let mut old = match scan.get(&rel) {
                    Some(entry) if !entry.dir => call.read_file(&id, &rel).map_err(fail)?,
                    _ => Vec::new(),
                };
                old.extend_from_slice(&data);
                old
            } else {
                data
            };
            call.put(&id, &rel, &bytes).map_err(fail)?;
            Ok(Value::Nil)
        }
        Op::Delete => {
            let rel = path_arg(0)?;
            if rel.is_empty() {
                return Err(fail("the root cannot be deleted".to_owned()));
            }
            let scan = call.scan(&id).map_err(fail)?;
            call.remove_tree(&id, &scan, &rel).map_err(fail)?;
            Ok(Value::Nil)
        }
        Op::Exists => {
            let rel = path_arg(0)?;
            let scan = call.scan(&id).map_err(fail)?;
            Ok(Value::Boolean(scan.get(&rel).is_some()))
        }
        Op::IsDir => {
            let rel = path_arg(0)?;
            let scan = call.scan(&id).map_err(fail)?;
            Ok(Value::Boolean(scan.get(&rel).is_some_and(|e| e.dir)))
        }
        Op::Size => {
            let rel = path_arg(0)?;
            let scan = call.scan(&id).map_err(fail)?;
            match scan.get(&rel) {
                Some(entry) => Ok(Value::Number(entry.len as f64)),
                None => Err(fail(format!("nothing at {rel}"))),
            }
        }
        Op::Free => {
            let scan = call.scan(&id).map_err(fail)?;
            Ok(Value::Number(
                call.limits.volume_bytes.saturating_sub(scan.bytes) as f64,
            ))
        }
        Op::Mkdir => {
            let rel = path_arg(0)?;
            if rel.is_empty() {
                return Ok(Value::Nil);
            }
            let scan = call.scan(&id).map_err(fail)?;
            match scan.get(&rel) {
                Some(entry) if entry.dir => return Ok(Value::Nil),
                Some(_) => return Err(fail(format!("{rel} is a file"))),
                None => {}
            }
            let parents = scan.missing_parents(&rel).map_err(fail)?;
            call.check_quota(scan.bytes, scan.entries.len() + parents.len() + 1)
                .map_err(fail)?;
            call.check_new_volume(&id, &scan).map_err(fail)?;
            call.write_file(&id, &format!("{rel}/{MARKER}"), &[])
                .map_err(fail)?;
            Ok(Value::Nil)
        }
        Op::Move | Op::Copy => {
            let from = path_arg(0)?;
            let to = path_arg(1)?;
            if from.is_empty() || to.is_empty() {
                return Err(fail("the root cannot be moved or copied".to_owned()));
            }
            if to == from || to.starts_with(&format!("{from}/")) {
                return Err(fail(format!("{to} is inside {from}")));
            }
            let scan = call.scan(&id).map_err(fail)?;
            if scan.get(&from).is_none() {
                return Err(fail(format!("nothing at {from}")));
            }
            if scan.get(&to).is_some() {
                return Err(fail(format!("{to} already exists")));
            }
            let parents = scan.missing_parents(&to).map_err(fail)?;
            let (count, bytes) = scan
                .subtree(&from)
                .fold((0usize, 0u64), |(c, b), (_, e)| (c + 1, b + e.len));
            if op == Op::Copy {
                call.check_quota(
                    scan.bytes + bytes,
                    scan.entries.len() + count + parents.len(),
                )
                .map_err(fail)?;
            } else {
                call.check_quota(scan.bytes, scan.entries.len() + parents.len())
                    .map_err(fail)?;
            }
            // The file service has no rename: a move copies, then deletes the source, so for a
            // moment the volume holds both on disk.
            call.copy_or_nothing(&scan, &id, &from, &id, &to)
                .map_err(fail)?;
            if op == Op::Move {
                call.remove_tree(&id, &scan, &from).map_err(fail)?;
            }
            Ok(Value::Nil)
        }
        Op::CopyVolume => {
            let from =
                id_or_ref(&args.value(0)).map_err(|why| fail(format!("argument 1: {why}")))?;
            let to = id_or_ref(&args.value(1)).map_err(|why| fail(format!("argument 2: {why}")))?;
            if from == to {
                return Err(fail("a volume cannot be copied into itself".to_owned()));
            }
            let source = call.scan(&from).map_err(fail)?;
            let target = call.scan(&to).map_err(fail)?;
            if !target.entries.is_empty() {
                return Err(fail(format!("volume {to} is not empty")));
            }
            call.check_quota(source.bytes, source.entries.len())
                .map_err(fail)?;
            call.check_new_volume(&to, &target).map_err(fail)?;
            let tops: Vec<String> = source
                .children("")
                .into_iter()
                .map(|(name, _)| name.to_owned())
                .collect();
            for (done, top) in tops.iter().enumerate() {
                if let Err(why) = call.copy_or_nothing(&source, &from, top, &to, top) {
                    // The target was empty: the tops copied before go too.
                    if let Ok(after) = call.scan(&to) {
                        for top in &tops[..done] {
                            let _ = call.remove_tree(&to, &after, top);
                        }
                    }
                    return Err(fail(why));
                }
            }
            Ok(Value::Nil)
        }
    }
}

/// A path as a refusal shows it: the root as `/`.
fn shown(rel: &str) -> &str {
    if rel.is_empty() { "/" } else { rel }
}

#[cfg(test)]
#[path = "volumes_tests.rs"]
mod tests;
