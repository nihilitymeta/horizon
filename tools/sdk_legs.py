"""The SDK's packing legs and the assets a published SDK holds: the one list tools/prebuilt_game.py checks a build
against and tools/modding_sdk_tables.py renders. Event Horizon builds for Windows x64 and Linux x86_64 only
(docs/event-horizon/releases.md), so another platform is another row here and in its TARGETS words."""

# Each packing leg: a target, and the Linux server's side (the game's own leg has none).
SDK_LEGS = (("x86_64-unknown-linux-gnu", ""), ("x86_64-unknown-linux-gnu", "-server"),
            ("x86_64-pc-windows-gnu", ""))
# The SDK's assets beside its index: each packing leg's three slices, one build data and surface (gathered once,
# tools/prebuilt_game.py gather) and the API source (tools/sdk_api_source.py). What a published SDK must hold, and what a
# mod tool's fetch needs.
SDK_ARCHIVES = tuple(f"{kind}-{target}{side}.tar.xz" for target, side in SDK_LEGS
                     for kind in ("runtime", "api", "engine")) + ("api-source.tar.xz", "build-data.tar.xz", "surface.json")
# Beside them in the release: the index and the signed sums (`horizon_mod_package::sdk::BESIDE_ASSETS`).
SDK_INDEX = "sdk.json"
SDK_ASSETS = SDK_ARCHIVES + (SDK_INDEX, "SHA256SUMS", "SHA256SUMS.sig")
