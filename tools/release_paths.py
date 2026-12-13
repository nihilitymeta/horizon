"""Which changed paths ship to players: what tools/pr_ready.py labels a pull request by and what
tools/ci/rust_changes.py runs the launcher's checks for. All that is left of upstream's release train, which Event
Horizon replaced with one workflow that builds on a tag (docs/event-horizon/releases.md)."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
EXPORTERS = "mods/horizon/src/test/java/dev/horizonlab/parity/"

# What players run. Documentation (*.md), tests, benchmarks and harness probes (examples/) never count.
GAME_PATHS = ["crates/", "xtask/", "packaging/", "Cargo.toml", "Cargo.lock", "research-lock.json"]
# Every crate the launcher builds in: the path packages its manifest reaches, through dependencies of any kind of the
# launcher and normal and build dependencies of each crate after it (tests/test_release_paths.py fails when they differ).
# It decides whether the launcher's checks and build run (tools/ci/rust_changes.py); LAUNCHER_RELEASE_PATHS below
# decides which changes players see (tools/pr_ready.py).
LAUNCHER_PATHS = [
    "launcher/",
    "crates/horizon-addresses/",
    "crates/horizon-anticheat/",
    "crates/horizon-assets/",
    "crates/horizon-bench/",
    "crates/horizon-chat-filter/",
    "crates/horizon-core/",
    "crates/horizon-friends/",
    "crates/horizon-game-discovery/",
    "crates/horizon-guest-stack/",
    "crates/horizon-hooks/",
    "crates/horizon-java-properties/",
    "crates/horizon-mcp/",
    "crates/horizon-mod-api-gen/",
    "crates/horizon-mod-api-macros/",
    "crates/horizon-mod-package/",
    "crates/horizon-mod-runtime/",
    "crates/horizon-mod-source/",
    "crates/horizon-mod-surface/",
    "crates/horizon-mod-vocab/",
    "crates/horizon-perf-format/",
    "crates/horizon-platform/",
    "crates/horizon-port-pack/",
    "crates/horizon-prepare/",
    "crates/horizon-protocol/",
    "crates/horizon-release-sign/",
    "crates/horizon-server-files/",
    "crates/horizon-server-launch/",
    "crates/horizon-shader-api/",
    "crates/horizon-system/",
    "crates/horizon-telemetry/",
    "crates/horizon-theme/",
    "crates/horizon-threads/",
    "crates/horizon-world/",
    # Its icon, its menu entries and its AppImage are compiled or packaged into a release
    # (launcher/build.rs, src/desktop.rs, packaging/linux/appimage.sh).
    "packaging/icons/",
    "packaging/linux/",
]
# What counts as player-facing for the launcher (player_facing). Deliberately narrower than LAUNCHER_PATHS: the checks
# must see every crate the launcher compiles, but a change to the other crates (horizon-world, horizon-core...) reaches
# players through the game, not through a launcher release. Don't widen it to match.
LAUNCHER_RELEASE_PATHS = [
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
    # Its icon, its menu entries and its AppImage are compiled or packaged into a release
    # (launcher/build.rs, src/desktop.rs, packaging/linux/appimage.sh).
    "packaging/icons/",
    "packaging/linux/",
]
LAUNCHER_IGNORED = ["launcher/links.json", "launcher/docs/", "launcher/tests/"]


def exporters():
    """The exporter and oracle sources horizon-prepare compiles: those its sources name."""
    names = set()
    for source in (ROOT / "crates" / "horizon-prepare" / "src").glob("*.rs"):
        names.update(re.findall(r'"([A-Z]\w+\.java)"', source.read_text()))
    return {EXPORTERS + name for name in names}


def player_facing(path, kind, exporter_paths=frozenset()):
    """Whether a change to path ships to players in a release of this kind."""
    if path.endswith(".md") or re.match(r"(crates|launcher)/([\w-]+/)?(examples|tests|[\w-]+-tests|benches)/", path):
        return False
    if kind == "launcher":
        return any(path.startswith(p) for p in LAUNCHER_RELEASE_PATHS) and not any(path.startswith(p) for p in LAUNCHER_IGNORED)
    return any(path == p or path.startswith(p) for p in GAME_PATHS) or path in exporter_paths
