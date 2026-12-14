# Shared engine reference

[Back to Event Horizon](../README.md) · [Build the fork](../event-horizon/building.md)

These are subsystem references for engine contributors. Some describe other executables,
native mods or historical workflows. For the game use `cargo eh`; for scripts use the
[Luau API](../event-horizon/lua-modding.md). Follow [our checks](../../CONTRIBUTING.md#pull-requests)
when older pages mention CI.

## Code and tools

- [Architecture](../architecture.md) · [Layers](../layers.md) · [Build times](../build-times.md) · [Feature gates](../forking.md)
- [Resources and client options](../native-client.md#run-from-a-checkout) · [Control socket](../agent-control.md) · [horizon-ctl](../horizon-ctl-commands.md)
- [Launcher commands](../launcher-commands.md) · [Data location](../launcher-data-location.md) · [Mod browser](../mod-browser.md)
- [Sign-in](../microsoft-account.md) · [Security](../security.md) · [Telemetry](../telemetry.md) · [Known issues](../known-issues.md)

## Platform and rendering

- [Platform APIs](../api/README.md) · [Native mods](../native-mods.md) · [Rust examples](../modding/examples/) · [Source revisions](../mod-api/native-mod-source-revisions.md)
- [Mod host](../layering/mod-host-map.md) · [Vocabulary](../layering/mod-vocab-state.md) · [Hook implementation](../mod-api/adding-a-hook.md) · [Terrain views](../mod-api/terrain-view.md) · [Wire layouts](../engineering/wire-enum-layouts.md)
- [Graphics](../graphics.md) · [HDR](../hdr-passes.md) · [Shaders](../shaders.md) · [Shader specification](../cleanroom/README.md) · [Resource packs](../resource-packs.md)
- [Design system](../design-system.md) · [HUD](../ui-kit.md) · [Controllers](../controllers.md) · [Accessibility](narrator.md) · [Extras](../extras.md) · [Memory](../memory.md)

## Simulation and servers

- [Server](../server.md) · [Hosting](../hosting.md) · [Levels](server-levels.md) · [Pregeneration](../pregeneration.md) · [Forwarding](../velocity-forwarding.md)
- [Anticheat](../anticheat.md) · [Chat filter](../chat-filter.md) · [Spawning](../parallel-natural-spawning.md) · [Mob ticks](../mob-islands.md)
- [World generation](../world-generation.md) · [Height](../world-height.md) · [World data](../world-data.md) · [Block pick results](native-block-clone-item.md)

## Vanilla comparisons

- [Parity workflow](../parity-workflow.md) · [Port ledger](../port-ledger.md) · [Status](../status.md) · [Rust parity](../rust-parity.md)
- [Blocks](../parity/blocks.md) · [Meshing](../parity/meshing.md) · [Redstone](../parity/redstone-diff.md) · [World comparison](../parity/world-compare.md) · [Slot reads](../parity/registered-slot-source-reads.md) · [Mob discard](../validation/mob-discard-selection.md)
