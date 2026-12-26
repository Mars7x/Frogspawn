#!/bin/sh
# Puts what changed since the last scripts/install-flatpak.sh into the Flatpak
# that made, for trying things out. Compiled files are kept between runs, in
# target/quick, so only what changed is compiled again. What's released always
# comes from install-flatpak.sh.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
app=io.github.Mars7x.Frogspawn
made=$root/target/flatpak-build
[ -d "$made/files" ] || { echo "Run scripts/install-flatpak.sh once first."; exit 1; }

# The same compiler and libraries as the full build's, without its last round
# of optimizing across crates. Two at a time, to be kind to a laptop's memory.
flatpak run --share=network --filesystem="$root" \
    --filesystem="$HOME/.cargo/registry:create" --filesystem="$HOME/.cargo/git:create" --command=sh \
    --env=CARGO_HOME="$HOME/.cargo" --env=CARGO_TARGET_DIR="$root/target/quick" \
    --env=CARGO_PROFILE_RELEASE_LTO=off --env=CARGO_PROFILE_RELEASE_INCREMENTAL=true \
    --env=CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 \
    --cwd="$root" org.freedesktop.Sdk//26.08 -c '
        set -e
        PATH=/usr/lib/sdk/rust-stable/bin:$PATH
        cargo build --release --locked -j 2 -p frogspawn -p frogspawn-box -p frogspawn-lwjgl
        echo | cc -shared -x c -Wl,-soname,libglfw.so -o target/quick/libglfw.so -
        cc -shared -fPIC -O2 -Wall -Wl,--no-as-needed -o target/quick/libglfw-frogspawn.so \
            native/glfw.c -Ltarget/quick -lglfw
        cc -shared -fPIC -DPIC -O2 -Wall -o target/quick/libasound-frogspawn.so \
            native/sound.c -lasound
        cc -shared -fPIC -O2 -Wall -o target/quick/libcamera-frogspawn.so native/camera.c'
# Without what's only for finding faults: target/quick still has that.
# The folder itself has to be there, for flatpak to put more in.
rm -rf "$made/files/lib/debug"
mkdir "$made/files/lib/debug"
install -s -m755 "$root/target/quick/release/frogspawn" "$made/files/bin/"
install -s -m755 "$root/target/quick/release/frogspawn-box" "$made/files/libexec/"
mkdir -p "$made/files/libexec/game"
ln -sf ../frogspawn-box "$made/files/libexec/game/xdg-open"
install -s -m755 "$root/target/quick/release/liblwjgl.so" "$made/files/lib/frogspawn/"
install -m755 "$root/target/quick/libglfw-frogspawn.so" "$root/target/quick/libasound-frogspawn.so" \
    "$root/target/quick/libcamera-frogspawn.so" "$made/files/lib/frogspawn/"
install -m644 "$root/native/sound.conf" "$made/files/lib/frogspawn/"
cp -r "$root"/data/blocks/. "$made/files/share/frogspawn/blocks/"
flatpak build-export "$root/target/quick-repo" "$made" >/dev/null
# From the folder it's in: as one file it would be packed and unpacked again.
flatpak install --user --noninteractive --reinstall "$root/target/quick-repo" $app
# It has to open too.
flatpak run --user --command=true $app
echo "Installed what changed."
