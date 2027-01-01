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
packaging/flatpak/stage-horizon.sh "$src" "$files" "$exporters"
flatpak build-finish --command=frogspawn --socket=wayland --device=dri --filesystem=xdg-run/pipewire-0 --share=network "$work/app"
flatpak build --runtime --readonly "$work/app" /app/libexec/horizon-prepare --launch-api --root /app/share/frogspawn/horizon > "$work/prepare.json"
flatpak build --runtime --readonly "$work/app" /app/libexec/horizon-client --launch-api > "$work/client.json"
# Check the actual staged binaries. An older build can survive a checkout change.
python3 - "$work" <<'PY'
import json, pathlib, sys

def verify(name, flags):
    api = json.loads((pathlib.Path(sys.argv[1]) / (name + ".json")).read_text())
    missing = set(flags.split()) - {option["name"] for option in api["options"]}
    if api["minecraft"] != "26.4.1" or api["launch_api"] != "0.1.3" or missing:
        sys.exit(f"Incompatible Horizon {name} (missing flags: {sorted(missing)})")
    return api

prepare = verify("prepare", "--check --prepare --complete --progress --java-home --server-jar")
if prepare["schema"] != 7 or prepare["java_major"] != 25:
    sys.exit("Incompatible Horizon resource format or Java requirement")
verify("client", "--session-file --game-dir --resources --home --quickPlaySingleplayer --quickPlayMultiplayer")
print("Verified Horizon launcher API for Minecraft", prepare["minecraft"])
PY
flatpak build-export "$work/repo" "$work/app" master
flatpak build-bundle "$work/repo" "$out" "$id" master
