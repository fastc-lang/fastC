#!/usr/bin/env bash
# Differential soundness testing (#93, #187), long mode.
#
# Generates random fastC programs with contracts, proves them, and runs
# them compiled at V1 (every check kept) and V2 (proven checks removed)
# on boundary and random inputs. A proven check that fails, a difference
# between the two builds, undefined behaviour in a function whose
# @ensures was proven, or a counterexample that runs cleanly fails the
# run. Each program is also built with every other C compiler and
# optimisation level given, which must behave identically, and run
# through the VIR reference evaluator, which must agree with the C. The
# same programs then run in @panics(never) mode (#179): every function is
# marked @panics(never), and one whose claim is proven must never trap or
# hit undefined behaviour on inputs within its @requires.
# Failing programs are saved under target/soundness-failures/.
#
# Usage: scripts/soundness.sh [PROGRAMS] [SEED] [--compilers LIST] [--opt LIST]
#   PROGRAMS     number of programs (default 2000)
#   SEED         base seed (default: the current time); print it to rerun
#   --compilers  comma-separated C compilers: cc (default, $CC), gcc,
#                clang, zigcc, tcc; ones not installed are skipped
#   --opt        comma-separated optimisation levels (default O0), e.g. O0,O2
#
# Rerun one program: FASTC_SOUNDNESS_SEED=<seed> FASTC_SOUNDNESS_ONLY=<i>
# cargo test -p fastc --test soundness_differential -- --nocapture
# See docs/testing.md#soundness-testing.
set -euo pipefail

positional=()
compilers="${FASTC_SOUNDNESS_COMPILERS:-cc}"
opt="${FASTC_SOUNDNESS_OPT:-O0}"
while [ $# -gt 0 ]; do
    case "$1" in
        --compilers) compilers="$2"; shift 2 ;;
        --compilers=*) compilers="${1#*=}"; shift ;;
        --opt) opt="$2"; shift 2 ;;
        --opt=*) opt="${1#*=}"; shift ;;
        -h|--help) sed -n '2,26p' "$0"; exit 0 ;;
        *) positional+=("$1"); shift ;;
    esac
done
programs="${positional[0]:-2000}"
seed="${positional[1]:-$(date +%s)}"
cd "$(dirname "$0")/.."

if ! command -v z3 >/dev/null 2>&1; then
    echo "soundness.sh: z3 is not on PATH" >&2
    exit 2
fi

echo "soundness: ${programs} programs, seed ${seed}, compilers ${compilers}, opt ${opt}"
runner=(cargo test --locked --release -p fastc --test soundness_differential proven_ --)
if [[ -n "${FASTC_SOUNDNESS_HARNESS:-}" ]]; then
    # CI verified the exact artifact against the producer job. Match Cargo's
    # test cwd, manifest directory, filters and libtest arguments.
    cd crates/fastc
    export CARGO_MANIFEST_DIR="$PWD"
    runner=("$FASTC_SOUNDNESS_HARNESS" proven_)
fi
FASTC_SOUNDNESS_PROGRAMS="${programs}" FASTC_SOUNDNESS_SEED="${seed}" \
    FASTC_SOUNDNESS_COMPILERS="${compilers}" FASTC_SOUNDNESS_OPT="${opt}" \
    FASTC_SOUNDNESS_INPUTS="${FASTC_SOUNDNESS_INPUTS:-48}" \
    FASTC_SOUNDNESS_RLIMIT="${FASTC_SOUNDNESS_RLIMIT:-2000000}" \
    "${runner[@]}" --nocapture --test-threads=1
