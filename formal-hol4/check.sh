#!/usr/bin/env bash
# Build the HOL4 theories of formal-hol4/ and fail on any unfinished proof.
#
#   HOLDIR=/path/to/HOL formal-hol4/check.sh
#
# A `cheat` in a proof makes HOL4 save the theorem with an oracle tag and
# print "CHEAT"; both are refused, as the Rocq development refuses
# `Admitted` and axioms.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
: "${HOLDIR:?set HOLDIR to a HOL4 build (see formal-hol4/README.md)}"
if grep -n -w -i "cheat" "${here}"/*Script.sml; then
  echo "formal-hol4: a proof uses cheat" >&2
  exit 1
fi
log="$(mktemp)"
trap 'rm -f "${log}"' EXIT
(cd "${here}" && "${HOLDIR}/bin/Holmake" -j "${JOBS:-4}") 2>&1 | tee "${log}"
if grep -q "CHEAT" "${log}" "${here}"/.hol/logs/* 2>/dev/null; then
  echo "formal-hol4: a theorem was saved with a cheat" >&2
  exit 1
fi
echo "formal-hol4: every theorem proved"
