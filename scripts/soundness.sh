#!/usr/bin/env bash
# Differential soundness testing (#93), long mode.
#
# Generates random fastC programs with contracts, proves them, and runs
# them compiled at V1 (every check kept) and V2 (proven checks removed)
# on boundary and random inputs. A proven check that fails, a difference
# between the two builds, undefined behaviour in a function whose
# @ensures was proven, or a counterexample that runs cleanly fails the
# run. The same programs then run in @panics(never) mode (#179): every
# function is marked @panics(never), and one whose claim is proven must
# never trap or hit undefined behaviour on inputs within its @requires.
# Failing programs are saved under target/soundness-failures/.
#
# Usage: scripts/soundness.sh [PROGRAMS] [SEED]
#   PROGRAMS  number of programs (default 2000)
#   SEED      base seed (default: the current time); print it to rerun
#
# Rerun one program: FASTC_SOUNDNESS_SEED=<seed> FASTC_SOUNDNESS_ONLY=<i>
# cargo test -p fastc --test soundness_differential -- --nocapture
# See docs/testing.md#soundness-testing.
set -euo pipefail

programs="${1:-2000}"
seed="${2:-$(date +%s)}"
cd "$(dirname "$0")/.."

if ! command -v z3 >/dev/null 2>&1; then
    echo "soundness.sh: z3 is not on PATH" >&2
    exit 2
fi

echo "soundness: ${programs} programs, seed ${seed}"
FASTC_SOUNDNESS_PROGRAMS="${programs}" FASTC_SOUNDNESS_SEED="${seed}" \
    FASTC_SOUNDNESS_INPUTS="${FASTC_SOUNDNESS_INPUTS:-48}" \
    FASTC_SOUNDNESS_RLIMIT="${FASTC_SOUNDNESS_RLIMIT:-2000000}" \
    cargo test --release -p fastc --test soundness_differential \
    proven_ -- --nocapture --test-threads=1
