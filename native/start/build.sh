#!/bin/sh
# Compiles Start.java into start.jar, for games that run on Java 8. Only needed
# after a change here: the jar is kept, so that building Frogspawn takes no Java.
# The same file always makes the same jar.
#
# build.sh JDK: the folder of a JDK 8.
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d); trap 'rm -r "$out"' EXIT
"$1/bin/javac" -encoding UTF-8 -g:none -d "$out" frogspawn/Start.java
cargo run -q -p frogspawn-tasks jar "$out" start.jar
