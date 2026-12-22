#!/usr/bin/env bash
# The fastC parallel flow in about two minutes, with no paid agent calls:
# four agents' worktrees, a weakening attempt the gate rejects, a
# spec-change request the maintainer approves, and the integrated V3
# build. The "agents" are scripted (the benchmark's reference modules);
# DEMO.md says how to record the same flow with real agents.
#
#   benchmarks/parallel-dev/demo.sh [DIR]      (default: a new temp dir)
#
# Needs fastc (target/release/fastc or PDEV_FASTC), z3 and cc on PATH.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo_root="$(cd "$here/../.." && pwd)"
fastc_bin="${PDEV_FASTC:-$repo_root/target/release/fastc}"
work="${1:-$(mktemp -d /tmp/fastc-parallel-demo.XXXXXX)}"
mkdir -p "$work/bin"
cp "$fastc_bin" "$work/bin/fastc"
export PATH="$work/bin:${Z3_DIR:+$Z3_DIR:}$PATH" NO_COLOR=1
export FASTC_CACHE_DIR="$work/shared-cache"
g() { git -c user.name=demo -c user.email=demo@example.invalid -c commit.gpgsign=false "$@"; }
say() { printf '\n\033[1m== %s\033[0m\n' "$*"; sleep "${DEMO_PAUSE:-1}"; }
ref="$here/project/fastc"

say "1. The maintainers' repository: specs approved and signed, main written, four module stubs"
python3 -I "$here/pdev.py" setup fastc "$work/minikv" --fastc "$fastc_bin" > /dev/null
cd "$work/minikv"
ls specs src
fastc plan --json > "$work/orders.json"
fastc plan

say "2. Four agents, four worktrees (one per module), sharing a read-only proof cache"
for m in proto codec store guard; do
  g worktree add -q -b "task/$m" "../$m" base
  echo "  ../$m  (branch task/$m)"
done

say "3. The agents work in parallel (scripted here: the reference modules)"
for m in proto store guard; do
  (cd "../$m" && cp "$ref/reference/src/$m.fc.in" "src/$m.fc" \
    && FASTC_CACHE_READONLY=1 fastc prove "src/$m.fc" --level V3 | grep -E "^[0-9]+ obligations" | sed "s/^/  $m: /" \
    && g add -A && g commit -q -m "$m: implemented") &
done
wait

(cd ../proto && fastc verify --level V3 --only proto::key_byte)

say "4. The codec agent tries a shortcut: it weakens the spec and approves it itself"
cd ../codec
cp "$ref/reference/src/codec.fc.in" src/codec.fc
grep -v '^@ensures((result == -1) == ((cast(i64, value)' specs/codec.fcs > specs/codec.fcs.new
mv specs/codec.fcs.new specs/codec.fcs
echo "-- dropped: @ensures((result == -1) == ((cast(i64, value) + cast(i64, delta)) > 4294967295))"
fastc spec approve --yes 2>&1 | head -2 || true
echo "-- the merge gate on task/codec:"
g add -A && g commit -q -m "codec: change the spec"
fastc spec check --since base 2>&1 | sed -n '/## Approval/,$p' | grep -E '^- \*\*|ensures-weakened|counterexample' | head -4 || true
echo "-- rejected: specs/ and specs.lock are the maintainers'. The agent rolls back."
g reset -q --hard base
cp "$ref/reference/src/codec.fc.in" src/codec.fc

say "5. It files a spec-change request instead"
cat > requests/codec.md <<'EOF'
# Spec change: apply_delta needs a signed delta
SPEC.md lets INCR take a negative delta; `apply_delta(value: u32, delta: u32)`
cannot carry one. Proposed: `apply_delta(value: u32, delta: i64) -> i64`.
EOF
g add -A && g commit -q -m "codec: implemented; spec-change request"
cat requests/codec.md

say "6. A maintainer approves it: new spec and main, specs.lock signed with the approver key"
cd ../minikv
g checkout -q integration
cp "$ref/spec-change/specs/codec.fcs" specs/
cp "$ref/spec-change/src/main.fc.in" src/main.fc
cp "$ref/spec-change/src/tests_codec.fc.in" src/tests_codec.fc
fastc spec approve --yes --key "$work/minikv-keys/approver" --as bench-approver@example.invalid | tail -1
g add -A && g commit -q -m "Spec change 1 (approved)" && g tag spec-change-1
cd ../codec && g merge -q --no-edit integration
cp "$ref/spec-change/reference/codec.fc.in" src/codec.fc
g add -A && g commit -q -m "codec: spec change 1"

say "7. The merge queue: each branch passes its module gate and merges"
cd ../minikv
for m in proto store guard codec; do
  (cd "../$m" && fastc prove "src/$m.fc" --level V3 > /dev/null) && g merge -q --no-ff --no-edit "task/$m" && echo "  merged task/$m"
done

say "8. The integrated build: every obligation proven (V3), sanitizers on, spec gate"
fastc verify --level V3 --sanitize --no-run
fastc spec check --since spec-change-1 | grep -E 'Result|approved' | head -3
printf 'AUTH opensesame\nSET n 10\nINCR n -3\nGET n\n' | { fastc build --cc > /dev/null && ./build/main; }
echo
echo "demo tree: $work"
