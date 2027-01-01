#!/bin/sh
# Stage a build of Horizon into a Flatpak prefix. Never copy the
# preparer's game cache, user assets, server jar or account data.
set -eu
src=$(realpath "${1:?Horizon checkout}")
prefix=$(realpath -m "${2:?Flatpak prefix}")
bundle=${3:-}
root=$prefix/share/frogspawn/horizon
for tool in horizon-client horizon-prepare; do
    install -Dm755 "$src/target/release/$tool" "$prefix/libexec/$tool"
done
install -Dm644 "$src/research-lock.json" "$root/research-lock.json"
parity=mods/horizon/src/test/java/dev/horizonlab/parity
(cd "$src" && find "$parity" -type f -name '*.java' -exec cp --parents -t "$root" {} +)
if [ -n "$bundle" ]; then
    mkdir -p "$root/exporters"
    (cd "$bundle" && find client/dev/horizonlab/parity server/dev/horizonlab/parity -name '*.class' -type f -exec cp --parents -t "$root/exporters" {} +)
    install -m644 "$bundle/manifest.json" "$root/exporters/"
fi
install -Dm644 -t "$prefix/share/licenses/horizon" "$src/LICENSE" "$src/THIRD_PARTY_NOTICES.md"
install -Dm644 "$src/LICENSES/GPL-3.0.txt" "$prefix/share/licenses/horizon/GPL-3.0.txt"
