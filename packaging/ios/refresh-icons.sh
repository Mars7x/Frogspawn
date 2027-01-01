#!/bin/bash
# Regenerate the checked-in iPhone artwork with librsvg after a logo change.
set -euo pipefail
cd "$(dirname "$0")"
logo=../../data/icons/hicolor/scalable/apps/io.github.Mars7x.Frogspawn.svg
out=Assets.xcassets/AppIcon.appiconset

# Center the original 864px block on a 1024px square. iOS masks the corners
# and supplies the dark background through the transparent margin.
render() {
    rsvg-convert --width 864 --height 864 --page-width 1024 --page-height 1024 \
        --left 80 --top 80 "$@" "$logo"
}
render --background-color white --output "$out/Frogspawn.png"
render --output "$out/Frogspawn-dark.png"
