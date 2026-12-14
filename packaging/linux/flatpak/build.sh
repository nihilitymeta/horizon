#!/usr/bin/env bash
# Builds Event Horizon's Flatpak bundle from the release's Linux archive (docs/event-horizon/releases.md).
#
#   packaging/linux/flatpak/build.sh ARCHIVE VERSION OUTDIR
#
# ARCHIVE is event-horizon-linux-x86_64.tar.gz, VERSION the release's (0.1.0, or the tag eh-v0.1.0) and OUTDIR where
# event-horizon-linux-x86_64.flatpak goes. Needs flatpak and flatpak-builder, and the freedesktop 25.08 runtime and
# SDK (`flatpak-builder --install-deps-from=flathub` installs them; the workflow passes it as $FLATPAK_BUILDER_ARGS).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
archive=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
version=${2#eh-v}
out=$(mkdir -p "$3" && cd "$3" && pwd)
id=io.github.nihilitymeta.EventHorizon
bundle=event-horizon-linux-x86_64.flatpak

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The manifest's inputs, side by side: its own files, the icons and the archive's contents.
cp "$here/$id".* "$work/"
sed -i "s/@VERSION@/$version/; s/@DATE@/$(date -u +%Y-%m-%d)/" "$work/$id.metainfo.xml"
cp -R "$here/../../icons/hicolor" "$work/icons"
mkdir "$work/payload"
tar -xzf "$archive" -C "$work/payload" --strip-components=1
for needed in horizon-launcher horizon-client horizon-ctl horizon-native-mods THIRD_PARTY_NOTICES.md; do
  [[ -e "$work/payload/$needed" ]] || { echo "build.sh: $archive has no $needed" >&2; exit 1; }
done
# Artifact transfers can drop the executable bit; set it before copying into the read-only app.
chmod 755 "$work/payload/horizon-launcher" "$work/payload/horizon-client" "$work/payload/horizon-ctl"

cd "$work"
# shellcheck disable=SC2086 # the arguments are a list
flatpak-builder --force-clean --user --disable-rofiles-fuse ${FLATPAK_BUILDER_ARGS:-} \
  --repo=repo --state-dir=state build "$id.yml"

# Every library the programs link, and every glibc symbol version they need, must be in the runtime: a missing one would
# only show when a player starts the app. (The programs are built on ubuntu-24.04, glibc 2.39; the runtime's is newer.)
missing=0
for program in horizon-launcher horizon-client horizon-ctl; do
  # ldd's own errors (a GLIBC_2.xx the runtime's glibc lacks) go to stderr, and it may exit non-zero for them.
  report=$(flatpak build build ldd "/app/lib/event-horizon/$program" 2>&1) || true
  if grep -q 'not found' <<<"$report"; then
    echo "build.sh: $program needs libraries the runtime lacks:" >&2
    grep 'not found' <<<"$report" >&2
    missing=1
  fi
done
[[ $missing -eq 0 ]]

# Installing the bundle fetches the runtime from Flathub.
flatpak build-bundle --arch=x86_64 --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  repo "$out/$bundle" "$id"
echo "built $out/$bundle"
