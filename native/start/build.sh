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
python3 -I - "$out" start.jar <<'E'
import sys, zipfile
folder, jar = sys.argv[1:]
name = "frogspawn/Start.class"
with zipfile.ZipFile(jar, "w", zipfile.ZIP_DEFLATED) as out:
    with open(f"{folder}/{name}", "rb") as file:
        out.writestr(zipfile.ZipInfo(name), file.read(), zipfile.ZIP_DEFLATED)
E
