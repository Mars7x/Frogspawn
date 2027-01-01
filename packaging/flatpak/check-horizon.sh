#!/bin/bash
# Check the installed binaries inside the actual runtime on both architectures.
set -euo pipefail
app=${1:?Flatpak build directory}
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
test -s "$app/files/share/frogspawn/horizon/mods/horizon/src/test/java/dev/horizonlab/parity/PrepareWorker.java"
flatpak build --runtime --readonly "$app" /app/libexec/horizon-prepare --launch-api --root /app/share/frogspawn/horizon > "$work/prepare.json"
flatpak build --runtime --readonly "$app" /app/libexec/horizon-client --launch-api > "$work/client.json"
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
