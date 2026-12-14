"""tools/release_paths.py: which changed paths ship to players, and that the launcher's list follows its manifest."""
import tempfile
import textwrap
import tomllib
import unittest
from pathlib import Path

from tools import release_paths as paths



def owning_workspace(folder):
    """The manifest of the workspace a package belongs to: the nearest Cargo.toml at or above it with [workspace]."""
    for candidate in (folder, *folder.parents):
        manifest = candidate / "Cargo.toml"
        if manifest.exists() and "workspace" in tomllib.loads(manifest.read_text(encoding="utf-8")):
            return manifest
    return None


def path_closure(start):
    """The package folders `start` reaches through `path`: every dependency kind of `start` (its tests build there
    too), then normal and build dependencies (what Cargo builds of a dependency). An entry with `workspace = true`
    takes its `path` from the owning workspace's [workspace.dependencies], relative to that manifest."""
    start = start.resolve()
    seen, todo = set(), [start]
    while todo:
        folder = todo.pop()
        if folder in seen:
            continue
        seen.add(folder)
        manifest = tomllib.loads((folder / "Cargo.toml").read_text(encoding="utf-8"))
        kinds = ["dependencies", "build-dependencies"] + (["dev-dependencies"] if folder == start else [])
        tables = [manifest.get(kind, {}) for kind in kinds]
        tables += [target.get(kind, {}) for target in manifest.get("target", {}).values() for kind in kinds]
        for table in tables:
            for name, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if spec.get("workspace") is True:
                    workspace = owning_workspace(folder)
                    inherited = tomllib.loads(workspace.read_text(encoding="utf-8")).get("workspace", {})
                    spec = inherited.get("dependencies", {}).get(name)
                    if isinstance(spec, dict) and "path" in spec:
                        todo.append((workspace.parent / spec["path"]).resolve())
                elif "path" in spec:
                    todo.append((folder / spec["path"]).resolve())
    return seen


def launcher_path_crates():
    """The crates/ folders the launcher's manifest reaches through `path`."""
    folders = {folder.relative_to(paths.ROOT.resolve()).as_posix() + "/" for folder in path_closure(paths.ROOT / "launcher")}
    outside = {folder for folder in folders if not folder.startswith(("crates/", "launcher/"))}
    assert not outside, f"the launcher builds path crates outside crates/: {sorted(outside)}"
    return {folder for folder in folders if folder.startswith("crates/")}


class ReleasePathsTests(unittest.TestCase):
    def test_the_launcher_paths_are_every_crate_the_launcher_builds_in(self):
        listed = {path for path in paths.LAUNCHER_PATHS if path.startswith("crates/")}
        self.assertEqual(listed, launcher_path_crates(),
                         "LAUNCHER_PATHS in tools/release_paths.py must list launcher/Cargo.toml's path crates")

    def test_the_launcher_release_paths_are_a_deliberate_choice(self):
        # Changing what counts toward a launcher release is a decision, not a sync with LAUNCHER_PATHS (see its comment).
        self.assertEqual(paths.LAUNCHER_RELEASE_PATHS, [
            "launcher/",
            "crates/horizon-bench/",
            "crates/horizon-friends/",
            "crates/horizon-mcp/",
            "crates/horizon-mod-api-gen/",
            "crates/horizon-mod-package/",
            "crates/horizon-port-pack/",
            "crates/horizon-prepare/",
            "crates/horizon-release-sign/",
            "crates/horizon-system/",
            "crates/horizon-theme/",
            "packaging/icons/",
            "packaging/linux/",
        ])
        self.assertFalse(paths.player_facing("crates/horizon-world/src/lib.rs", "launcher"))

    def test_every_launcher_release_path_runs_the_launcher_checks(self):
        self.assertLessEqual(set(paths.LAUNCHER_RELEASE_PATHS), set(paths.LAUNCHER_PATHS))

    def test_the_closure_follows_inline_and_workspace_inherited_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()

            def write(folder, text):
                (root / folder).mkdir(parents=True, exist_ok=True)
                (root / folder / "Cargo.toml").write_text(textwrap.dedent(text))

            write(".", """
                [workspace]
                members = ["crates/*"]
                [workspace.dependencies]
                inherited = { path = "crates/inherited" }
            """)
            write("app", """
                [package]
                name = "app"
                [workspace]
                [dependencies]
                middle = { path = "../crates/middle" }
                [dev-dependencies]
                test-only = { path = "../crates/test-only" }
            """)
            write("crates/middle", """
                [package]
                name = "middle"
                [dependencies]
                inherited = { workspace = true }
                [dev-dependencies]
                not-built = { path = "../not-built" }
            """)
            for name in ("inherited", "test-only", "not-built"):
                write(f"crates/{name}", f'[package]\nname = "{name}"\n')
            self.assertEqual({folder.relative_to(root).as_posix() for folder in path_closure(root / "app")},
                             {"app", "crates/middle", "crates/inherited", "crates/test-only"})



    def test_player_facing_paths(self):
        exporters = {"mods/horizon/src/test/java/dev/horizonlab/parity/VanillaMobDataExporter.java"}
        self.assertTrue(paths.player_facing("crates/horizon-client/src/game.rs", "game"))
        self.assertTrue(paths.player_facing("Cargo.lock", "game"))
        self.assertTrue(paths.player_facing("xtask/src/main.rs", "game"))
        self.assertTrue(paths.player_facing(next(iter(exporters)), "game", exporters))
        self.assertFalse(paths.player_facing("mods/horizon/src/test/java/dev/horizonlab/parity/VanillaFoodOracle.java", "game", exporters))
        self.assertFalse(paths.player_facing("crates/horizon-world/examples/probe.rs", "game"))
        self.assertFalse(paths.player_facing("crates/horizon-client/README.md", "game"))
        self.assertFalse(paths.player_facing("tools/test_food_parity.py", "game"))
        self.assertFalse(paths.player_facing("launcher/src/main.rs", "game"))
        self.assertTrue(paths.player_facing("launcher/src/main.rs", "launcher"))
        self.assertTrue(paths.player_facing("crates/horizon-prepare/src/lib.rs", "launcher"))
        self.assertFalse(paths.player_facing("launcher/links.json", "launcher"))
        self.assertFalse(paths.player_facing("crates/horizon-client/src/game.rs", "launcher"))
        self.assertFalse(paths.player_facing("crates/horizon-mod-api-gen/dispatch-tests/src/fixtures/api/DragonPhase.rs", "launcher"))
        self.assertFalse(paths.player_facing("crates/horizon-mod-api-gen/dispatch-tests/src/fixtures/api/DragonPhase.rs", "game"))
        self.assertTrue(paths.player_facing("crates/horizon-mod-api-gen/src/build.rs", "launcher"))

    def test_the_exporters_are_those_horizon_prepare_names(self):
        found = paths.exporters()
        self.assertIn(paths.EXPORTERS + "VanillaMobDataExporter.java", found)
        self.assertTrue(all(path.endswith(".java") for path in found))
