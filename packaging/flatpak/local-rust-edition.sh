#!/bin/bash
# Produce a local bundle, without installing it or updating any remote.
set -euo pipefail
src=$(realpath "${1:?Horizon checkout with built client and preparer}")
exporters=$(realpath "${2:?Horizon exporter bundle}")
out=$(realpath -m "${3:?Output .flatpak file}")
cd "$(dirname "$0")/../.."
id=io.github.Mars7x.Frogspawn
target=${CARGO_TARGET_DIR:-target}/release
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
flatpak build-init "$work/app" "$id" org.freedesktop.Sdk org.freedesktop.Platform 26.08
files=$work/app/files
cargo build --offline --release --locked -j 3 -p frogspawn -p frogspawn-box -p frogspawn-glfw -p frogspawn-lwjgl -p frogspawn-alsa -p frogspawn-camera
packaging/flatpak/install-payload.sh "$target" "$files"
test "$(git -C "$src" rev-parse HEAD)" = 4e159faaf5f882b33a205a520631c2f12ee1f5d9
packaging/flatpak/stage-horizon.sh "$src" "$files" "$exporters"
flatpak build-finish --command=frogspawn --socket=wayland --device=dri --filesystem=xdg-run/pipewire-0 --share=network "$work/app"
packaging/flatpak/check-horizon.sh "$work/app"
flatpak build-export "$work/repo" "$work/app" master
flatpak build-bundle "$work/repo" "$out" "$id" master
