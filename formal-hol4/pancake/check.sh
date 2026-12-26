#!/usr/bin/env bash
# Build the Pancake proofs of formal-hol4/pancake/ (#234, M2) against a
# CakeML checkout, and fail on any unfinished proof.
#
#   HOLDIR=/path/to/HOL CAKEMLDIR=/path/to/cakeml formal-hol4/pancake/check.sh
#
# HOL4 must be fully built (bin/build), not only up to bin/hol, and CakeML
# must be the pinned release (see ../README.md). As ../check.sh does, it
# refuses a cheat in the sources, a theorem saved with one, and any
# theorem whose tags name an oracle or an axiom: tags are inherited, so
# this also covers every CakeML theorem the proofs use.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
: "${HOLDIR:?set HOLDIR to a full HOL4 build}"
: "${CAKEMLDIR:?set CAKEMLDIR to a CakeML checkout (see ../README.md)}"
export CAKEMLDIR
if grep -n -w -i "cheat" "${here}"/*Script.sml; then
  echo "formal-hol4/pancake: a proof uses cheat" >&2
  exit 1
fi
log="$(mktemp)"
trap 'rm -f "${log}"' EXIT
(cd "${here}" && "${HOLDIR}/bin/Holmake" -j "${JOBS:-4}") 2>&1 | tee "${log}"
if grep -q "CHEAT" "${log}" "${here}"/.hol/logs/* 2>/dev/null; then
  echo "formal-hol4/pancake: a theorem was saved with a cheat" >&2
  exit 1
fi
if ! (cd "${here}" && cat - ../check_tags.sml <<'SML' | "${HOLDIR}/bin/hol" --noconfig
val theories = ["fc_udivmod", "fc_sdivmod", "vir_to_pan", "vir_to_pan_exp", "vir_qexec",
                "vir_to_pan_stmt", "vir_to_pan_fun"];
val required = [("vir_to_pan_exp", "compile_exp_correct"),
                ("vir_to_pan_stmt", "compile_stmt_correct"),
                ("vir_to_pan_fun", "compile_fun_correct"),
                ("vir_to_pan_fun", "compile_block_return")];
SML
) > "${log}" 2>&1 || ! grep -Eq '^check_tags: [1-9][0-9]* theorems, none rests on an oracle or an axiom$' "${log}"; then
  grep -E "tainted|check_tags|rror" "${log}" >&2 || cat "${log}" >&2
  echo "formal-hol4/pancake: theorem audit failed" >&2
  exit 1
fi
grep "^check_tags:" "${log}"
echo "formal-hol4/pancake: every theorem proved"
