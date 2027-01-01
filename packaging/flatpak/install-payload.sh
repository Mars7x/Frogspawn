#!/bin/bash
# Install the common launcher payload into a fresh Flatpak prefix.
set -euo pipefail
target=${1:?Rust release directory}
files=${2:?Application prefix}
id=io.github.Mars7x.Frogspawn
install -Dm755 -t "$files/bin" "$target/frogspawn"
install -Dm755 -t "$files/libexec" "$target/frogspawn-box"
mkdir -p "$files/libexec/game"
ln -s ../frogspawn-box "$files/libexec/game/xdg-open"
lib=$files/lib/frogspawn
install -Dm755 -t "$lib" "$target/liblwjgl.so"
for name in glfw camera alsa; do
    dest=$name
    if [[ $name = alsa ]]; then dest=asound; fi
    install -Dm755 "$target/libfrogspawn_$name.so" "$lib/lib$dest-frogspawn.so"
done
install -Dm644 -t "$lib" crates/frogspawn-alsa/sound.conf
install -Dm644 -t "$files/share/frogspawn/blocks" data/blocks/*
install -Dm644 -t "$files/share/applications" "data/$id.desktop"
install -Dm644 -t "$files/share/metainfo" "data/$id.metainfo.xml"
for size in scalable 16x16 24x24 32x32; do
    install -Dm644 -t "$files/share/icons/hicolor/$size/apps" "data/icons/hicolor/$size/apps/$id.svg"
done
