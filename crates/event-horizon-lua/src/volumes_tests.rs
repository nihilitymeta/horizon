//! Volumes (EVE-74): a Lua mod's files in the world save through `horizon.volume`. The world double's
//! per-save file service is an in-memory folder tree that, like the game's, keeps a folder after its
//! files are deleted. Each test loads its own mod, whose handler logs its results as `R <label> ...`;
//! a second host on the same store is the world saved and opened again.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use mlua::Lua;
use mod_api::prelude::ConfigServerHost;
use mod_api::{
    ClientHost, ConfigEntry, ConfigEntryKind, ConfigFileError, ConfigFiles, ConfigPath, ConfigStat,
    Host, ServerHost,
};

use crate::discover::{Discovered, ENTRY, Side};
use crate::dispatch::new_event;
use crate::host::tests::{captured_with_prefix, install_capture};
use crate::host::{LuaHost, LuaMod};
use crate::hostcall::TurnHost;
use crate::powers::Limits;

const HOOK: &str = "block_receive_game";

/// The per-save file service of the test world: files by path, and every folder a write made, kept
/// after its files go as the game's are.
#[derive(Default)]
struct Store {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    folders: RefCell<BTreeSet<String>>,
    /// Writes left before one fails (a full disk), when set.
    writes_left: std::cell::Cell<Option<usize>>,
}

fn stat(kind: ConfigEntryKind, len: u64) -> ConfigStat {
    ConfigStat::from(mod_api::__private::built::ConfigStat {
        kind,
        len,
        modified_millis: 0,
    })
}

impl ConfigFiles for Store {
    fn read(&self, file: &ConfigPath) -> Result<Vec<u8>, ConfigFileError> {
        let path = file.as_str();
        if self.folders.borrow().contains(path) {
            return Err(ConfigFileError::NotAFile);
        }
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or(ConfigFileError::NotFound)
    }

    fn write(&self, file: &ConfigPath, bytes: &[u8]) -> Result<(), ConfigFileError> {
        match self.writes_left.get() {
            Some(0) => return Err(ConfigFileError::TooLarge),
            Some(n) => self.writes_left.set(Some(n - 1)),
            None => {}
        }
        let path = file.as_str();
        if self.folders.borrow().contains(path) {
            return Err(ConfigFileError::NotAFile);
        }
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            let folder = &path[..at + slash];
            if self.files.borrow().contains_key(folder) {
                return Err(ConfigFileError::NotAFolder);
            }
            self.folders.borrow_mut().insert(folder.to_owned());
            at += slash + 1;
        }
        self.files
            .borrow_mut()
            .insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn list(
        &self,
        folder: &ConfigPath,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ConfigEntry>, ConfigFileError> {
        let folder = folder.as_str();
        if !folder.is_empty() && !self.folders.borrow().contains(folder) {
            return Err(if self.files.borrow().contains_key(folder) {
                ConfigFileError::NotAFolder
            } else {
                ConfigFileError::NotFound
            });
        }
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let direct = |path: &String| {
            path.strip_prefix(&prefix)
                .filter(|name| !name.contains('/'))
                .map(str::to_owned)
        };
        let mut entries: BTreeMap<String, ConfigStat> = BTreeMap::new();
        for (path, bytes) in self.files.borrow().iter() {
            if let Some(name) = direct(path) {
                entries.insert(name, stat(ConfigEntryKind::File, bytes.len() as u64));
            }
        }
        for path in self.folders.borrow().iter() {
            if let Some(name) = direct(path) {
                entries.insert(name, stat(ConfigEntryKind::Folder, 0));
            }
        }
        Ok(entries
            .into_iter()
            .filter(|(name, _)| after.is_none_or(|cursor| name.as_str() > cursor))
            .take(limit as usize)
            .map(|(name, stat)| {
                ConfigEntry::from(mod_api::__private::built::ConfigEntry { name, stat })
            })
            .collect())
    }

    fn stat(&self, path: &ConfigPath) -> Result<Option<ConfigStat>, ConfigFileError> {
        let path = path.as_str();
        if path.is_empty() || self.folders.borrow().contains(path) {
            return Ok(Some(stat(ConfigEntryKind::Folder, 0)));
        }
        Ok(self
            .files
            .borrow()
            .get(path)
            .map(|bytes| stat(ConfigEntryKind::File, bytes.len() as u64)))
    }

    fn delete(&self, file: &ConfigPath) -> Result<(), ConfigFileError> {
        let path = file.as_str();
        if self.folders.borrow().contains(path) {
            return Err(ConfigFileError::NotAFile);
        }
        self.files
            .borrow_mut()
            .remove(path)
            .map(|_| ())
            .ok_or(ConfigFileError::NotFound)
    }
}

/// The test world: only its per-save file service.
#[derive(Default)]
struct World {
    store: Store,
}

impl Host for World {}
mod_api::impl_host_areas!(World);

impl ServerHost for World {}
mod_api::impl_server_host_areas!(World, except(config));
impl ConfigServerHost for World {
    fn world_data_files(&self) -> &dyn ConfigFiles {
        &self.store
    }
}

impl ClientHost for World {}
mod_api::impl_client_host_areas!(World);

/// Runs `body` once as mod `id` on `world`'s server, under `limits`, and returns the mod's `R` lines
/// without the id and the `R ` marker.
fn run_limited(world: &mut World, id: &str, limits: Limits, body: &str) -> Vec<String> {
    crate::host::tests::lift_handler_budget();
    install_capture();
    let root = tempfile::tempdir().unwrap();
    let mut module = load(root.path(), id, body);
    module.set_limits(limits);
    let host = LuaHost::new(vec![module]);
    // The capture is the process's: skip what an earlier run of the same mod logged.
    let prefix = format!("{id}: R ");
    let before = captured_with_prefix(&prefix).len();
    let event = |lua: &Lua, _: &TurnHost<'_>| new_event(lua, lua.create_table()?, &["cancelled"]);
    host.dispatch_turns(
        HOOK,
        TurnHost::Server(world),
        &|| false,
        &event,
        &mut |_, _, _| true,
    )
    .unwrap();
    captured_with_prefix(&prefix)
        .iter()
        .skip(before)
        .map(|line| line[prefix.len()..].to_owned())
        .collect()
}

fn run(world: &mut World, id: &str, body: &str) -> Vec<String> {
    run_limited(world, id, Limits::default(), body)
}

fn load(root: &Path, id: &str, body: &str) -> LuaMod {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let source = format!("horizon.on(\"{HOOK}\", function(event)\n{TRY}{body}\nend)\n");
    std::fs::write(dir.join(ENTRY), source).unwrap();
    LuaMod::load(&Discovered {
        dir,
        id: id.to_owned(),
        version: "1".to_owned(),
        side: Side::Both,
    })
    .unwrap()
}

/// `try(label, f)` logs whether `f` raised and why; `show(label, value)` logs a value, a list as its
/// items joined by commas.
const TRY: &str = "local function try(label, f)\n\
    local ok, err = pcall(f)\n\
    horizon.log(\"R \" .. label .. \" \" .. tostring(ok) .. \" \" .. tostring(err))\n\
end\n\
local function show(label, value)\n\
    if type(value) == \"table\" then value = table.concat(value, \",\") end\n\
    horizon.log(\"R \" .. label .. \" \" .. tostring(value))\n\
end\n";

/// The line for `label`.
fn line<'a>(lines: &'a [String], label: &str) -> &'a str {
    let prefix = format!("{label} ");
    lines
        .iter()
        .find(|line| line.starts_with(&prefix))
        .map(|line| &line[prefix.len()..])
        .unwrap_or_else(|| panic!("no line for {label}: {lines:?}"))
}

/// What the store holds, by path, as text.
fn files(world: &World) -> Vec<(String, String)> {
    world
        .store
        .files
        .borrow()
        .iter()
        .map(|(path, bytes)| (path.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect()
}

#[test]
fn files_written_listed_copied_moved_and_deleted_read_back_after_a_reload() {
    let mut world = World::default();
    let lines = run(
        &mut world,
        "fs1",
        "local v = horizon.volume(\"c1\")\n\
         v:write(\"startup.lua\", \"print(1)\\nprint(2)\\n\")\n\
         v:append(\"startup.lua\", \"print(3)\")\n\
         v:write(\"lib/util.lua\", \"\\0bin\\255\")\n\
         v:mkdir(\"empty\")\n\
         v:copy(\"lib\", \"lib2\")\n\
         v:move(\"lib2/util.lua\", \"moved.lua\")\n\
         show(\"root\", v:list(\"/\"))\n\
         show(\"lib\", v:list(\"lib\"))\n\
         show(\"size\", v:size(\"lib/util.lua\"))\n\
         show(\"dir\", tostring(v:is_dir(\"empty\")) .. \" \" .. tostring(v:is_dir(\"moved.lua\")))\n\
         show(\"free\", v:free())\n\
         v:delete(\"lib2\")\n\
         show(\"gone\", tostring(v:exists(\"lib2\")) .. \" \" .. tostring(v:read(\"nothing\")))",
    );
    assert_eq!(line(&lines, "root"), "empty,lib,lib2,moved.lua,startup.lua");
    assert_eq!(line(&lines, "lib"), "util.lua");
    assert_eq!(line(&lines, "size"), "5");
    assert_eq!(line(&lines, "dir"), "true false");
    // 1 MiB less "print(1)\nprint(2)\nprint(3)" (26), util.lua and moved.lua (5 each).
    assert_eq!(line(&lines, "free"), (1_048_576 - 36).to_string());
    assert_eq!(line(&lines, "gone"), "false nil");

    // The world saved and opened again: a new host reads what the first one wrote.
    let lines = run(
        &mut world,
        "fs1",
        "local v = horizon.volume(\"c1\")\n\
         show(\"text\", (string.gsub(v:read(\"startup.lua\"), \"\\n\", \"|\")))\n\
         show(\"bin\", #v:read(\"moved.lua\") .. \" \" .. string.byte(v:read(\"moved.lua\"), 5))\n\
         show(\"root\", v:list(\"\"))",
    );
    assert_eq!(line(&lines, "text"), "print(1)|print(2)|print(3)");
    assert_eq!(line(&lines, "bin"), "5 255");
    // lib2 was deleted: its folder stays in the save, empty, and is not listed.
    assert_eq!(line(&lines, "root"), "empty,lib,moved.lua,startup.lua");
    assert!(world.store.folders.borrow().contains("volumes/fs1/c1/lib2"));
}

#[test]
fn paths_that_leave_the_volume_or_name_its_marker_are_refused() {
    let mut world = World::default();
    let lines = run(
        &mut world,
        "esc",
        "local v = horizon.volume(\"c1\")\n\
         v:mkdir(\"lib\")\n\
         try(\"up\", function() v:write(\"../other/x\", \"x\") end)\n\
         try(\"deep_up\", function() v:read(\"lib/../../c2/x\") end)\n\
         try(\"marker\", function() v:read(\"lib/#dir\") end)\n\
         try(\"backslash\", function() v:write(\"a\\\\b\", \"x\") end)\n\
         try(\"drive\", function() v:write(\"C:/x\", \"x\") end)\n\
         try(\"device\", function() v:write(\"con.lua\", \"x\") end)\n\
         try(\"depth\", function() v:write(\"a/b/c/d/e/f/g/h/i\", \"x\") end)\n\
         try(\"bad_id\", function() horizon.volume(\"../c2\") end)\n\
         show(\"listed\", #v:list(\"lib\"))\n\
         horizon.volume(\"c1\"):write(\"mine.lua\", \"x\")",
    );
    for label in [
        "up",
        "deep_up",
        "marker",
        "backslash",
        "drive",
        "device",
        "depth",
        "bad_id",
    ] {
        assert!(
            line(&lines, label).starts_with("false "),
            "{label}: {lines:?}"
        );
    }
    assert!(line(&lines, "up").contains("a path may not use .."));
    assert_eq!(line(&lines, "listed"), "0");
    // Another mod's volume of the same id is its own folder: it does not see this one's file.
    let lines = run(
        &mut world,
        "other",
        "show(\"seen\", tostring(horizon.volume(\"c1\"):exists(\"mine.lua\")))",
    );
    assert_eq!(line(&lines, "seen"), "false");
    assert!(
        files(&world)
            .iter()
            .all(|(path, _)| path.starts_with("volumes/esc/c1/")),
        "{:?}",
        files(&world)
    );
}

#[test]
fn a_write_over_the_owners_quota_is_refused_and_changes_nothing() {
    let mut world = World::default();
    let limits = Limits {
        volume_bytes: 10,
        volume_entries: 3,
        volumes_per_mod: 2,
        ..Limits::default()
    };
    let lines = run_limited(
        &mut world,
        "quota",
        limits,
        "local v = horizon.volume(\"c1\")\n\
         v:write(\"a\", \"12345678\")\n\
         try(\"bytes\", function() v:write(\"b\", \"1234\") end)\n\
         try(\"append\", function() v:append(\"a\", \"123\") end)\n\
         v:write(\"a\", \"1234567890\")\n\
         v:mkdir(\"d\")\n\
         try(\"entries\", function() v:write(\"d/e/f\", \"\") end)\n\
         horizon.volume(\"c2\"):write(\"x\", \"\")\n\
         try(\"volumes\", function() horizon.volume(\"c3\"):write(\"x\", \"\") end)\n\
         show(\"free\", v:free())",
    );
    assert!(
        line(&lines, "bytes").contains("the volume would hold 12 bytes, more than 10"),
        "{lines:?}"
    );
    assert!(line(&lines, "append").starts_with("false "), "{lines:?}");
    assert!(
        line(&lines, "entries").contains("the volume would hold 4 entries, more than 3"),
        "{lines:?}"
    );
    assert!(
        line(&lines, "volumes").contains("the mod has 2 volumes"),
        "{lines:?}"
    );
    assert_eq!(line(&lines, "free"), "0");
    assert_eq!(
        files(&world),
        [
            ("volumes/quota/c1/a".to_owned(), "1234567890".to_owned()),
            ("volumes/quota/c1/d/#dir".to_owned(), String::new()),
            ("volumes/quota/c2/x".to_owned(), String::new()),
        ]
    );
}

#[test]
fn a_copy_that_fails_partway_leaves_nothing_behind() {
    let mut world = World::default();
    run(
        &mut world,
        "half",
        "local a = horizon.volume(\"a\")\n\
         a:write(\"src/one.lua\", \"1\")\n\
         a:write(\"src/two.lua\", \"2\")\n\
         a:write(\"src/three.lua\", \"3\")",
    );
    let before = files(&world);
    // The disk fills after two more files: each copy below fails partway.
    for body in [
        "horizon.volume(\"a\"):copy(\"src\", \"dst\")",
        "horizon.volume(\"a\"):move(\"src\", \"dst\")",
        "horizon.copy_volume(\"a\", \"b\")",
    ] {
        world.store.writes_left.set(Some(2));
        let lines = run(
            &mut world,
            "half",
            &format!("try(\"copy\", function() {body} end)"),
        );
        assert!(
            line(&lines, "copy").starts_with("false "),
            "{body}: {lines:?}"
        );
        assert_eq!(files(&world), before, "{body}");
    }
}

#[test]
fn a_volume_copy_duplicates_a_program_set_into_an_empty_volume_only() {
    let mut world = World::default();
    let lines = run(
        &mut world,
        "cp",
        "local a = horizon.volume(\"a\")\n\
         a:write(\"startup.lua\", \"go()\")\n\
         a:write(\"lib/x.lua\", \"x\")\n\
         a:mkdir(\"lib/empty\")\n\
         horizon.copy_volume(\"a\", horizon.volume(\"b\"))\n\
         local b = horizon.volume(\"b\")\n\
         show(\"b\", b:read(\"startup.lua\") .. \" \" .. b:read(\"lib/x.lua\") .. \" \" .. tostring(b:is_dir(\"lib/empty\")))\n\
         b:write(\"startup.lua\", \"changed()\")\n\
         show(\"a\", a:read(\"startup.lua\"))\n\
         try(\"full\", function() horizon.copy_volume(\"a\", \"b\") end)",
    );
    assert_eq!(line(&lines, "b"), "go() x true");
    assert_eq!(line(&lines, "a"), "go()");
    assert!(
        line(&lines, "full").contains("volume b is not empty"),
        "{lines:?}"
    );
}
