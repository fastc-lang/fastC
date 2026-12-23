#!/usr/bin/env bash
# Reproduce the agent-bug showcase end to end, and check it.
#
#   examples/showcase/agent-bug/reproduce.sh            # run and check
#   examples/showcase/agent-bug/reproduce.sh --update   # rewrite expected.txt
#
# Every command runs in a scratch directory with a fresh HOME and
# XDG_CACHE_HOME, so no proof comes from a cache. The full transcript
# (real output, nothing edited) is written to $TRANSCRIPT if set, else to
# the scratch directory.
#
# In that transcript the checkout's path is printed as <repo> (the only
# substitution); everything else is verbatim.
#
# The script exits non-zero if any command's exit code or output differs
# from expected.txt. Z3 picks the counterexample, and another Z3 version
# may pick different numbers, so the numbers are checked by meaning rather
# than by value: they must satisfy the @requires, make `offset + len` wrap
# past 2^32, and make the result land below `offset`. The same numbers are
# then fed to the C version.
#
# Needs: z3, cc, python3. FASTC overrides the compiler binary (default:
# target/release/fastc, built if missing).
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd -P)"
EXPECTED="$HERE/expected.txt"
UPDATE=0
[ "${1:-}" = "--update" ] && UPDATE=1

die() {
    echo "reproduce.sh: $*" >&2
    exit 1
}

for tool in z3 cc python3; do
    command -v "$tool" >/dev/null || die "$tool not found on PATH"
done

FASTC="${FASTC:-$REPO/target/release/fastc}"
if [ ! -x "$FASTC" ]; then
    (cd "$REPO" && cargo build --release -p fastc) || die "cargo build failed"
fi

WORK="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$WORK"' EXIT
DEMO="$WORK/demo"
mkdir -p "$WORK/bin" "$WORK/home" "$WORK/cache" "$DEMO"
TRANSCRIPT="${TRANSCRIPT:-$WORK/transcript.txt}"
: >"$TRANSCRIPT"

# `fastc` on PATH, as a user would have it. A wrapper, not a symlink, so
# fastc still finds runtime/ next to its real binary.
printf '#!/bin/sh\nexec "%s" "$@"\n' "$FASTC" >"$WORK/bin/fastc"
# `body FILE.c`: the generated C for payload_end, without #line noise.
cat >"$WORK/bin/body" <<'EOF'
#!/bin/sh
awk '/^(FC_INTERNAL )?uint32_t payload_end\(.*\{$/,/^}$/' "$1" | grep -v '^#line'
EOF
chmod +x "$WORK/bin/fastc" "$WORK/bin/body"
cp "$HERE/before.fc" "$HERE/after.fc" "$HERE/spec.fc" "$HERE/bug.c" "$HERE/test.sh" \
    "$HERE/prove_request.jsonl" "$DEMO/"

export PATH="$WORK/bin:$PATH"
export HOME="$WORK/home" XDG_CACHE_HOME="$WORK/cache" NO_COLOR=1
export FASTC FASTC_REPO="$REPO"

FAILED=0
LAST=""
LAST_MS=0

now_ms() {
    if [ -n "${EPOCHREALTIME:-}" ]; then # bash 5: no subprocess
        local t="${EPOCHREALTIME/[.,]/}"
        echo $((t / 1000))
    else
        python3 -c 'import time; print(int(time.time() * 1000))'
    fi
}

log() { printf '%s\n' "$*" | tee -a "$TRANSCRIPT"; }

# run WANT_RC 'command' - run a command in the demo directory, record it
# and its output, and check its exit code.
run() {
    local want="$1" cmd="$2" out rc t0 t1
    log "\$ $cmd"
    t0="$(now_ms)"
    out="$(cd "$DEMO" && eval "$cmd" 2>&1)"
    rc=$?
    t1="$(now_ms)"
    LAST="$out"
    LAST_MS=$((t1 - t0))
    [ -n "$out" ] && log "$out"
    if [ "$rc" -ge 128 ]; then
        log "[exit status $rc ($(kill -l $((rc - 128)) 2>/dev/null | sed 's/^/SIG/;s/^SIGSIG/SIG/'))]"
    elif [ "$rc" -ne 0 ]; then
        log "[exit status $rc]"
    fi
    if [ "$want" = "signal" ]; then
        [ "$rc" -ge 128 ] || { echo "!! expected a crash, got exit $rc" >&2; FAILED=1; }
    elif [ "$rc" -ne "$want" ]; then
        echo "!! expected exit $want, got $rc" >&2
        FAILED=1
    fi
}

section() {
    log ""
    log "== $* =="
}

section "1. The code: contracts and capabilities"
run 0 'cat before.fc'
run 0 'fastc compile before.fc -o before.c --caps-output caps.json && cat caps.json'
case "$LAST" in
*'{"name": "payload_end", "caps": []}'*) ;;
*) echo "!! caps.json does not list payload_end with no caps" >&2; FAILED=1 ;;
esac

section "2. A normal test passes"
run 0 './test.sh before.fc'

section "3. fastc prove finds the bug"
run 1 'fastc prove before.fc --function payload_end'
log "# prove wall time: ${LAST_MS} ms"
CEX="$(printf '%s\n' "$LAST" | sed -nE 's/.*DISPROVED: (buf_len=[0-9]+ len=[0-9]+ offset=[0-9]+ result=[0-9]+).*/\1/p')"
[ -n "$CEX" ] || die "no counterexample in the prove output"
B="$(printf '%s' "$CEX" | sed -E 's/.*buf_len=([0-9]+).*/\1/')"
L="$(printf '%s' "$CEX" | sed -E 's/.* len=([0-9]+).*/\1/')"
O="$(printf '%s' "$CEX" | sed -E 's/.*offset=([0-9]+).*/\1/')"
R="$(printf '%s' "$CEX" | sed -E 's/.*result=([0-9]+).*/\1/')"
# The counterexample must be the wraparound, not just any numbers.
if ! python3 - "$B" "$L" "$O" "$R" <<'EOF'; then
import sys
b, l, o, r = map(int, sys.argv[1:])
ok = (b <= 65535 and o <= b            # satisfies both @requires
      and o + l >= 2**32                # offset + len wraps
      and r == (o + l) % 2**32 and r <= b
      and r < o)                        # result lands below offset
sys.exit(0 if ok else 1)
EOF
    echo "!! counterexample $CEX is not the u32 wraparound" >&2
    FAILED=1
fi
N=$(((R - O + 4294967296) % 4294967296)) # what C computes as end - offset

section "4. What an agent gets from the MCP prove tool"
run 0 'cat prove_request.jsonl'
run 0 "fastc mcp < prove_request.jsonl | python3 -c 'import json, sys; r = json.load(sys.stdin); print(json.dumps(json.loads(r[\"result\"][\"content\"][0][\"text\"]), indent=2))'"
SUGGESTION="$(printf '%s\n' "$LAST" | sed -nE 's/^ *"requires": "(.*)"$/\1/p')"
[ -n "$SUGGESTION" ] || die "no suggestion in the MCP response"

section "4b. The suggested @requires really is verified"
run 0 "sed 's/^@ensures(result >= offset)/@requires($SUGGESTION)\\
&/' before.fc > suggested.fc && grep -n '^@' suggested.fc"
run 0 'fastc prove suggested.fc --function payload_end'

section "5. Fix the body instead, and prove it"
run 1 'diff before.fc after.fc'
run 0 'fastc prove after.fc --function payload_end'
log "# prove wall time: ${LAST_MS} ms"
run 0 './test.sh after.fc'
run 0 'mkdir -p frame/src && printf "[package]\nname = \"frame\"\nversion = \"0.1.0\"\n" > frame/fastc.toml'
run 1 'cp before.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc'
run 0 'cp after.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc && ./build/main && echo "V3 build OK, tests pass"'
run 0 'fastc compile after.fc -o after_v1.c --level V1 && body after_v1.c > v1.txt && body frame/build/main.c > v3.txt && grep -c fc_contract_fail v1.txt v3.txt'
run 1 "diff -u --label 'after.fc at V1 (all checks)' --label 'after.fc at V3 (proven)' v1.txt v3.txt"

section "6. The same function in C, on the counterexample input"
run 0 'cc -std=c11 -Wall -Wextra -Werror -o bug bug.c && echo "compiled, no warnings"'
run 0 './bug 16 4 8'
run signal "./bug $B $O $L"
run 0 'cc -std=c11 -g -fsanitize=address,undefined -o bug_asan bug.c && echo "compiled with ASan + UBSan"'
# macOS ASan aborts on the first error by default (SIGABRT); Linux exits 1.
# Ask for exit 1 everywhere so the transcript is the same on every OS.
export ASAN_OPTIONS="abort_on_error=0:exitcode=1${ASAN_OPTIONS:+:$ASAN_OPTIONS}"
run 1 "./bug_asan $B $O $L 2>&1 | grep -E 'payload_end|ERROR: AddressSanitizer|READ of size|is located'"
case "$LAST" in
*"AddressSanitizer: heap-buffer-overflow"*) ;;
*) echo "!! ASan did not report a heap-buffer-overflow" >&2; FAILED=1 ;;
esac

section "7. Is the spec strong enough? Mutation testing"
run 0 'fastc mutate after.fc'
case "$LAST" in
*"SURVIVED payload_end#"*"return \`offset\` instead of \`offset + len\`"*) ;;
*) echo "!! fastc mutate did not report the return-offset survivor" >&2; FAILED=1 ;;
esac
run 1 'diff after.fc spec.fc'
run 0 'fastc prove spec.fc --function payload_end'
run 0 'fastc mutate spec.fc --fail-on-survivors'
case "$LAST" in
*"0 survived; mutation score 100%"*) ;;
*) echo "!! spec.fc does not kill every mutant" >&2; FAILED=1 ;;
esac

# Compare with expected.txt, with Z3's numbers, addresses, PIDs, paths and
# timings normalized. The numbers were already checked above by meaning.
normalize() {
    sed -E \
        -e "s#$WORK#<work>#g" \
        -e "s#$REPO#<repo>#g" \
        -e "s/buf_len=$B len=$L offset=$O result=$R/buf_len=B len=L offset=O result=R/g" \
        -e "s/\"(buf_len|len|offset|result)\": [0-9]+/\"\\1\": N/g" \
        -e "s#\./(bug|bug_asan) $B $O $L#./\\1 B O L#" \
        -e "s/payload_end\\($B, $O, $L\\) = $R, copying $N bytes/payload_end(B, O, L) = R, copying N bytes/" \
        -e "s/READ of size $N /READ of size N /" \
        -e "s/ $B-byte region/ B-byte region/" \
        -e 's/0x[0-9a-f]+/0xADDR/g' \
        -e 's/==[0-9]+==/==PID==/g' \
        -e 's/^# prove wall time: [0-9]+ ms$/# prove wall time: N ms/' \
        -e 's/^\[exit status [0-9]+ \(SIG[A-Z0-9]+\)\]$/[killed by a signal]/'
}

normalize <"$TRANSCRIPT" >"$WORK/actual.txt"
sed "s#$REPO#<repo>#g" "$TRANSCRIPT" >"$WORK/transcript.tmp" && cat "$WORK/transcript.tmp" >"$TRANSCRIPT"
if [ "$UPDATE" = 1 ]; then
    cp "$WORK/actual.txt" "$EXPECTED"
    echo "reproduce.sh: wrote $EXPECTED"
elif ! diff -u "$EXPECTED" "$WORK/actual.txt" >&2; then
    echo "!! output differs from expected.txt (diff above)" >&2
    FAILED=1
fi

echo
if [ "$FAILED" = 0 ]; then
    echo "reproduce.sh: OK (counterexample $CEX)"
else
    die "FAILED"
fi
