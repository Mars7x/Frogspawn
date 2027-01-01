#!/bin/sh
# Stage a local build of Horizon into a Flatpak prefix. Never copy the
# preparer's game cache, user assets, server jar or account data.
set -eu
src=$(realpath "${1:?Horizon checkout}")
prefix=$(realpath -m "${2:?Flatpak prefix}")
bundle=${3:?Compiled exporter bundle}
test "$(git -C "$src" rev-parse HEAD)" = 4e159faaf5f882b33a205a520631c2f12ee1f5d9
root=$prefix/share/frogspawn/horizon
test -f "$bundle/manifest.json"
for tool in horizon-client horizon-prepare; do
    install -Dm755 "$src/target/release/$tool" "$prefix/libexec/$tool"
done
install -Dm644 "$src/research-lock.json" "$root/research-lock.json"
mkdir -p "$root/exporters"
parity=mods/horizon/src/test/java/dev/horizonlab/parity
(cd "$src" && find "$parity" -type f -name '*.java' -exec cp --parents -t "$root" {} +)
(cd "$bundle" && find client/dev/horizonlab/parity server/dev/horizonlab/parity -name '*.class' -type f -exec cp --parents -t "$root/exporters" {} +)
install -m644 "$bundle/manifest.json" "$root/exporters/"
install -Dm644 -t "$prefix/share/licenses/horizon" "$src/LICENSE" "$src/THIRD_PARTY_NOTICES.md"
