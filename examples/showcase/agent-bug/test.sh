#!/usr/bin/env bash
# Happy-path test: compile a .fc file to C, build it with cc, and run its
# main(), which checks one frame that fits and one that runs past the end.
#
#   ./test.sh            # tests before.fc
#   ./test.sh after.fc
#
# FASTC overrides the compiler binary (default: target/release/fastc);
# FASTC_REPO overrides the checkout used to find runtime/.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="${FASTC_REPO:-$(cd "$HERE/../../.." && pwd)}"
FASTC="${FASTC:-$REPO/target/release/fastc}"
SRC="${1:-$HERE/before.fc}"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

"$FASTC" compile "$SRC" -o "$work/test.c"
cc -std=c11 -I "$REPO/runtime" "$work/test.c" -o "$work/test" -lm
if "$work/test"; then
    echo "PASS: $(basename "$SRC") happy-path test (payload_end(16, 4, 8) == 12, payload_end(16, 12, 8) == 12)"
else
    echo "FAIL: $(basename "$SRC") happy-path test (exit $?)"
    exit 1
fi
