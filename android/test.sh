#!/usr/bin/env bash
# Tests the parts of Extra Display that don't need Android, on the JVM, with
# dev/fake-display.mjs as the PC. Needs a JDK (11 or newer) and Node.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
src="$here/src/io/github/tadagambura/glassdeck"
javac -nowarn --release 11 -d "$out" "$src/Wire.java" "$src/Trackpad.java" "$src/DisplayKeys.java" "$src/DisplayLink.java" \
  "$here/test/io/github/tadagambura/glassdeck/DisplayTest.java"
java -cp "$out" io.github.tadagambura.glassdeck.DisplayTest "$(dirname "$here")/dev/fake-display-cli.mjs"
