#!/bin/sh
# Compiles these classes into lwjgl2.jar, which the launcher puts into LWJGL's
# own. Only needed after a change here: the jar is kept, so that building
# Frogspawn takes no Java. The same files always make the same jar.
#
# build.sh JDK LWJGL: the folder of a JDK 8, and lwjgl-2.9.4-nightly-20150209.jar.
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d); trap 'rm -r "$out"' EXIT
# shellcheck disable=SC2046
"$1/bin/javac" -nowarn -XDignore.symbol.file -encoding UTF-8 -g:none -d "$out" -cp "$2" $(find org frogspawn -name '*.java' | sort)
cargo run -q -p frogspawn-tasks jar "$out" lwjgl2.jar
