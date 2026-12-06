#!/usr/bin/env bash
# Runs dev/*.e2e.mjs in a real Chrome against the mock agent:
#
#   npm ci --prefix dev/e2e && dev/e2e/run.sh
#
# The tests skip themselves without playwright-core, and node counts a skipped
# run as a pass. Here that's a failure: at least one test must run, and none
# may be skipped.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

export PLAYWRIGHT_CORE="${PLAYWRIGHT_CORE-$PWD/dev/e2e/node_modules/playwright-core}"
export CHROME="${CHROME:-$(command -v google-chrome || command -v chromium || true)}"
[[ -x "$CHROME" ]] || { echo "No Chrome found. Set CHROME to its path." >&2; exit 1; }
"$CHROME" --version

out="$(mktemp)"
trap 'rm -f "$out"' EXIT
node --test --test-reporter=tap dev/*.e2e.mjs | tee "$out"

count() { awk -v k="$1" '$1 == "#" && $2 == k { n = $3 } END { print n + 0 }' "$out"; }
if (( $(count pass) == 0 || $(count skipped) > 0 || $(count todo) > 0 )); then
  echo "Browser tests didn't all run: $(count pass) passed, $(count skipped) skipped, $(count todo) todo." >&2
  exit 1
fi
