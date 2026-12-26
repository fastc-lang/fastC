#!/usr/bin/env bash
# Build the HOL4 theories of formal-hol4/, fail on any unfinished proof,
# and build the evaluator's driver (formal-hol4/vir_eval).
#
#   HOLDIR=/path/to/HOL formal-hol4/check.sh
#
# A `cheat` in a proof makes HOL4 save the theorem with the oracle tag
# "cheat" and print "CHEATED". check.sh refuses a `cheat` in the sources,
# that message, and (check_tags.sml) any theorem whose tags name an
# oracle or an axiom, as the Rocq development refuses `Admitted` and
# axioms. NO_EXE=1 skips the driver.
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
if ! (cd "${here}" && cat - check_tags.sml <<'SML' | "${HOLDIR}/bin/hol" --noconfig
val theories = ["virInts", "virSyntax", "virSemantics", "virTypeSafety",
                "virExec", "virExecSound"];
val required = [("virInts", "wrap_id"), ("virTypeSafety", "eval_type_safe"),
                ("virExecSound", "xrun_sound")];
SML
) > "${log}" 2>&1 || ! grep -Eq '^check_tags: [1-9][0-9]* theorems, none rests on an oracle or an axiom$' "${log}"; then
  grep -E "tainted|check_tags|rror" "${log}" >&2 || cat "${log}" >&2
  echo "formal-hol4: theorem audit failed" >&2
  exit 1
fi
grep "^check_tags:" "${log}"
echo "formal-hol4: every theorem proved"
if [ "${NO_EXE:-0}" != 1 ]; then
  # The evaluator's driver: a standalone program that answers each run
  # by EVAL in the logic (vir_eval.sml). A HOL4 built up to bin/hol has
  # no stringLib, which the driver loads, and no theory here needs it.
  (cd "${HOLDIR}/src/string" && "${HOLDIR}/bin/Holmake" stringLib.uo)
  (cd "${here}" && "${HOLDIR}/bin/hol" buildheap --exe=vir_eval.main -o vir_eval \
     intLib stringLib virExecTheory vir_eval.sml)
  echo "formal-hol4: built ${here}/vir_eval"
fi
