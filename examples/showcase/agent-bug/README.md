# An agent wrote a packet parser. It compiles, its test passes, and it overflows the heap.

This is a one-minute fastC demo. An AI agent writes a small, realistic function with a bug that ships in C every year. The compiler finds the exact input that triggers it, and only accepts the build once the fix is proven.

> **Status:** this uses the verification features that shipped in [fastC 1.1](https://github.com/fastc-lang/fastC/releases/tag/v1.1) (`fastc prove`, bit-precise counterexamples, verification levels V0 to V3) and, since 1.6 (unreleased), checked unsigned arithmetic ([RFC 0033](../../../docs/rfcs/0033-checked-unsigned.md)): `offset + len` on `u32` traps instead of wrapping, so the bug is an overflow check V3 can't prove, with the input that fires it. Before 1.6 the sum wrapped, as in C, and `fastc prove` disproved the `@ensures` with the same input instead. fastC 1.0 has contracts as runtime checks and capability-typed I/O, but not `fastc prove`.

Every output below is pasted verbatim from [`transcript.txt`](transcript.txt), written by [`reproduce.sh`](reproduce.sh) (the only substitution: the checkout path is shown as `<repo>`). The run used Z3 5.5.0, gcc 13.3 and x86_64 Linux, with an empty proof cache.

The recorded transcript predates the [prelude proof suite](../../../benchmarks/prelude-v3/README.md).
Current verdicts and `expected.txt` describe the selected build-time V3 proofs
and the remaining assumptions about raw memory and allocation.

## The function

The task is to parse a length-prefixed frame. The payload starts at `offset`, and the header claims it is `len` bytes long. The function returns where the payload ends. The agent wrote this ([`before.fc`](before.fc)):

```fastc
@requires(buf_len <= 65535)
@requires(offset <= buf_len)
@ensures(result >= offset)
@ensures(result <= buf_len)
fn payload_end(buf_len: u32, offset: u32, len: u32) -> u32 {
    let end: u32 = offset + len;
    if (end > buf_len) {
        return offset;
    }
    return end;
}
```

The signature tells you two things before you read the body:

- **Contracts.** The caller promises the buffer is at most 64 KiB and the cursor is inside it. The function promises that the payload `[offset, result)` lies inside the buffer.
- **Capabilities.** It takes no `Cap*` parameter, so it cannot open a socket, read a file, or read the clock. The build's capability report says so:

```text
$ fastc compile before.fc -o before.c --caps-output caps.json && cat caps.json
Caps report: caps.json
{
  "schema": "fastc.caps.v1",
  "functions": [
    {"name": "payload_end", "caps": []},
    {"name": "main", "caps": []}
  ],
  "summary": {
    "total_functions": 2,
    "capability_using": 0,
    "capabilities_seen": []
  }
}
```

## 1. The test passes

```text
$ ./test.sh before.fc
PASS: before.fc happy-path test (payload_end(16, 4, 8) == 12, payload_end(16, 12, 8) == 12)
```

`main()` in `before.fc` checks one frame that fits and one that runs past the end. Both behave correctly.

## 2. `fastc prove` finds the bug

```text
$ fastc prove before.fc --function payload_end --level V3
PO-341458c5e4  payload_end                  requires  buf_len <= 65535                 proven at every call site (entry check removed)  [V3]
PO-167c6c7e44  payload_end                  requires  offset <= buf_len                proven at every call site (entry check removed)  [V3]
PO-08fd54d0c5  payload_end                  ensures   result >= offset                 proven (smt)  [V3]
PO-9b260baab2  payload_end                  ensures   result <= buf_len                proven (smt)  [V3]
4 obligations: 2 proven (0 syntactic, 0 interval, 2 smt), 2 runtime, 0 unknown, 0 disproved
1 safety checks (overflow, division, bounds, shifts): 0 removed as proven, 1 kept
What this run guarantees (V3, verification fails):
  - Contracts: 2 of 2 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 2 (no caller passes bad input; `fastc build` keeps the entry check, as it emits a C header).
  - Removed from the C as proven (can't fire): 2 contract.
  - Runtime checks left: 1 safety; each aborts the program if it fails.
  - Assumptions: none listed; the trusted base still applies.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
error: 1 obligation(s) not proven at V3:
  PO-e384ec5f07 fn `payload_end` overflow `offset + len`: runtime (it may fire on some path that reaches it (for example buf_len=1 len=4294967295 offset=1), so it stays in)
    help: the unsigned arithmetic may overflow (or, `-`, go below zero), which traps (RFC 0033): guard the operation (`if (a <= MAX - b)`, `if (a >= b)`), prove a bound with @requires or a refined type, or compute in a wider type; if wrapping is intended (a hash, a checksum), say so with `math::add_wrap_u32(a, b)` (and `sub_wrap` / `mul_wrap`, for each unsigned type) or mark the function `@overflow(wrap)`. V3 keeps no runtime trap (RFC 0014). Whether to accept kept checks (`allow_runtime_checks`, an approved setting) is the project owner's decision, not a fix
[exit status 1]
# prove wall time: 1346 ms
```

Here is the counterexample: `buf_len=1 len=4294967295 offset=1`. The header claims a payload of `0xFFFFFFFF` bytes, and `1 + 4294967295` doesn't fit a `u32`. In C the sum wraps to `0`, which passes the `end > buf_len` check, so the function would return an end that is *before* the start. fastC's `+` traps instead (since 1.6, unsigned arithmetic is checked like signed arithmetic), so the `@ensures` hold on every run that returns, and both are proven. What V3 refuses is the check itself: it may fire, and V3 keeps no runtime trap. The help line lists the ways out; wrapping is not what this function means, so the fix is a guard.

## 3. The same input against C

[`bug.c`](bug.c) is the same function, line for line, plus the caller you would write next: `memcpy(payload, buf + offset, end - offset)`. It compiles cleanly under `-Wall -Wextra -Werror`, and the happy-path input works:

```text
$ cc -std=c11 -Wall -Wextra -Werror -o bug bug.c && echo "compiled, no warnings"
compiled, no warnings
$ ./bug 16 4 8
payload_end(16, 4, 8) = 12, copying 8 bytes
copied
```

The prover's input crashes it:

```text
$ ./bug 1 1 4294967295
payload_end(1, 1, 4294967295) = 0, copying 4294967295 bytes
[exit status 139 (SIGSEGV)]
$ cc -std=c11 -g -fsanitize=address,undefined -o bug_asan bug.c && echo "compiled with ASan + UBSan"
compiled with ASan + UBSan
$ ./bug_asan 1 1 4294967295 2>&1 | grep -E 'payload_end|ERROR: AddressSanitizer|READ of size|is located'
payload_end(1, 1, 4294967295) = 0, copying 4294967295 bytes
==544107==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x502000000011 at pc 0x7541478fb42e bp 0x7ffdbb4007e0 sp 0x7ffdbb3fff88
READ of size 4294967295 at 0x502000000011 thread T0
0x502000000011 is located 0 bytes after 1-byte region [0x502000000010,0x502000000011)
[exit status 1]
```

`end - offset` is `0 - 1`, which as a `u32` is a 4 GiB copy out of a 64 KiB buffer. Unsigned wraparound is defined behaviour in C, so `-fsanitize=undefined` does not flag the addition. ASan catches only the copy it feeds, and only if a test happens to use this input. This is a classic bug class: an integer wraparound in a bounds check (CWE-190) that turns into an out-of-bounds read (CWE-125).

## 4. The repair

The overflow check names the operation, `offset + len`, and the input that overflows it. A `@requires` that bounds `len` would push the check onto every caller, and callers get `len` straight from the wire. Fixing the body is better. Compare `len` against the room that is left, which cannot go below zero because `offset <= buf_len` ([`after.fc`](after.fc)):

```text
$ diff before.fc after.fc
13,14c13,14
<     let end: u32 = offset + len;
<     if (end > buf_len) {
---
>     // Compare against the room left: `buf_len - offset` cannot wrap.
>     if (len > (buf_len - offset)) {
17c17
<     return end;
---
>     return offset + len;
[exit status 1]
```

## 5. Proven, and the checks are gone

```text
$ fastc prove after.fc --function payload_end
PO-341458c5e4  payload_end                  requires  buf_len <= 65535                 proven at every call site (entry check removed)
PO-167c6c7e44  payload_end                  requires  offset <= buf_len                proven at every call site (entry check removed)
PO-08fd54d0c5  payload_end                  ensures   result >= offset                 proven (smt)
PO-9b260baab2  payload_end                  ensures   result <= buf_len                proven (smt)
4 obligations: 2 proven (0 syntactic, 0 interval, 2 smt), 2 runtime, 0 unknown, 0 disproved
# prove wall time: 147 ms
```

At level V3, every obligation and every safety check must be proven, or the build fails. The buggy version is refused, with the counterexample and the ways out in the error:

```text
$ cp before.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc
No dependencies to fetch.
Compiling: /tmp/tmp.k1LcsYsYQk/demo/frame/src/main.fc (verification V3)
Error: fastc::verify

  × Verification error: not proven at V3: PO-e384ec5f07 fn `payload_end`
  │ overflow `offset + len`: runtime (it may fire on some path that reaches it
  │ (for example buf_len=1 len=4294967295 offset=1), so it stays in)
    ╭─[/tmp/tmp.k1LcsYsYQk/demo/frame/src/main.fc:13:20]
 12 │ fn payload_end(buf_len: u32, offset: u32, len: u32) -> u32 {
 13 │     let end: u32 = offset + len;
    ·                    ──────┬─────
    ·                          ╰── here
 14 │     if (end > buf_len) {
    ╰────
  help: the unsigned arithmetic may overflow (or, `-`, go below zero), which
        traps (RFC 0033): guard the operation (`if (a <= MAX - b)`, `if (a >=
        b)`), prove a bound with @requires or a refined type, or compute in a
        wider type; if wrapping is intended (a hash, a checksum), say so with
        `math::add_wrap_u32(a, b)` (and `sub_wrap` / `mul_wrap`, for each
        unsigned type) or mark the function `@overflow(wrap)`. V3 keeps no
        runtime trap (RFC 0014). Whether to accept kept checks
        (`allow_runtime_checks`, an approved setting) is the project owner's
        decision, not a fix
[exit status 1]
```

The fixed version builds, and its tests pass:

```text
$ cp after.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc && ./build/main && echo "V3 build OK, tests pass"
No dependencies to fetch.
Compiling: /tmp/tmp.k1LcsYsYQk/demo/frame/src/main.fc (verification V3)
  Contracts: 6 proven, 2 runtime, 0 unknown, 0 disproved
  Wrote: build/main.c
  Wrote: build/main.units (2 units)
  Wrote: build/main.h
FastC compilation complete.
Compiling C code with cc: 2 of 2 unit(s)...
  cc -c -g -O0 -ffp-contract=off build/main.units/fc_data.c
  cc -c -g -O0 -ffp-contract=off build/main.units/u_main.c
  Linking 2 object(s)
  cc [2 objects] -o build/main -g -ffp-contract=off -lm
  Wrote: build/main
C compilation complete.
V3 build OK, tests pass
```

Because the postconditions and the two arithmetic checks are proven, their runtime checks are removed from the generated C. The two `@requires` entry checks stay, because they guard against callers, and callers here see untrusted input. (`fastc prove` above reports them as proven at every call site, since the file's only caller is its own test in `main`; since 1.3 `fastc compile` then drops them. `fastc build` emits a C header, so any C code could call `payload_end`, and it keeps both checks.)

```text
$ fastc compile after.fc -o after_v1.c --level V1 && body after_v1.c > v1.txt && body frame/build/main.c > v3.txt && grep -c fc_contract_fail v1.txt v3.txt
v1.txt:6
v3.txt:2
$ diff -u --label 'after.fc at V1 (all checks)' --label 'after.fc at V3 (proven)' v1.txt v3.txt
--- after.fc at V1 (all checks)
+++ after.fc at V3 (proven)
@@ -5,30 +5,10 @@
     if (!(offset <= buf_len)) {
         fc_contract_fail("PO-167c6c7e44: @requires(offset <= buf_len) in payload_end");
     }
-    uint32_t __tmp1172;
-    if (__builtin_sub_overflow(buf_len, offset, (&__tmp1172))) {
-        fc_trap();
-    }
-    if (len > (__tmp1172)) {
+    if (len > ((buf_len - offset))) {
         uint32_t __ensures_result = offset;
-        if (!(__ensures_result >= offset)) {
-            fc_contract_fail("PO-08fd54d0c5: @ensures(result >= offset) in payload_end");
-        }
-        if (!(__ensures_result <= buf_len)) {
-            fc_contract_fail("PO-9b260baab2: @ensures(result <= buf_len) in payload_end");
-        }
         return __ensures_result;
     }
-    uint32_t __tmp1173;
-    if (__builtin_add_overflow(offset, len, (&__tmp1173))) {
-        fc_trap();
-    }
-    uint32_t __ensures_result = __tmp1173;
-    if (!(__ensures_result >= offset)) {
-        fc_contract_fail("PO-08fd54d0c5: @ensures(result >= offset) in payload_end");
-    }
-    if (!(__ensures_result <= buf_len)) {
-        fc_contract_fail("PO-9b260baab2: @ensures(result <= buf_len) in payload_end");
-    }
+    uint32_t __ensures_result = (offset + len);
     return __ensures_result;
 }
[exit status 1]
```

## 6. The same loop, driven by an agent over MCP

An agent calls the `prove` tool on `fastc mcp` with `level: "V3"` and receives the same report as JSON. It gets stable obligation IDs, and the overflow check that blocks V3 under `verdict.blocking` (the text output above carries the input that fires it):

```text
$ cat prove_request.jsonl
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"prove","arguments":{"path":"before.fc","function":"payload_end","unresolved":true,"level":"V3"}}}
$ fastc mcp < prove_request.jsonl | python3 -c 'import json, sys; r = json.load(sys.stdin); print(json.dumps(json.loads(r["result"]["content"][0]["text"]), indent=2))'
{
  "proven": 0,
  "runtime": 2,
  "unknown": 0,
  "disproved": 0,
  "tiers": {
    "syntactic": 0,
    "interval": 0,
    "smt": 0
  },
  "safety_checks": {
    "removed": 0,
    "kept": 1
  },
  "obligations": [
    {
      "id": "PO-341458c5e4",
      "function": "payload_end",
      "clause": "requires",
      "index": 0,
      "status": "runtime",
      "level": "V3",
      "runtime_check": false,
      "proven_at_call_sites": true,
      "goal": "buf_len <= 65535",
      "reason": "precondition: proven at every call site, and the function is only called directly, so its entry check is removed"
    },
    {
      "id": "PO-167c6c7e44",
      "function": "payload_end",
      "clause": "requires",
      "index": 1,
      "status": "runtime",
      "level": "V3",
      "runtime_check": false,
      "proven_at_call_sites": true,
      "goal": "offset <= buf_len",
      "reason": "precondition: proven at every call site, and the function is only called directly, so its entry check is removed"
    }
  ],
  "checks": [
    {
      "id": "PO-e384ec5f07",
      "function": "payload_end",
      "kind": "overflow",
      "status": "runtime",
      "check_removed": false,
      "level": "V3",
      "goal": "offset + len"
    }
  ],
  "verdict": {
    "allow_runtime_checks": false,
    "allow_unknown": false,
    "assumptions": [],
    "blocking": [
      {
        "clause": "overflow",
        "function": "payload_end",
        "goal": "offset + len",
        "id": "PO-e384ec5f07",
        "status": "runtime"
      }
    ],
    "level": "V3",
    "level_source": "argument",
    "passes": false,
    "rule": "At V3 every obligation other than a `requires` clause must be `proven` (a `requires` keeps its entry check), and so must every safety check (overflow, division, shift, bounds) and every call into the prelude: no runtime trap may remain in V3 code. `runtime` and `disproved` block, so does `unknown` unless allow_unknown is true, and so does a V3 function whose generated C still traps (`residual_trap`). allow_runtime_checks accepts unproven safety checks, prelude calls and residual traps, and lists them under runtime_checks_allowed. Below V3 only functions marked @verify(V3) are held to that.",
    "trusted": [
      {
        "component": "compiler",
        "detail": "the fastC compiler: parsing, checking, verification-condition generation, lowering and C emission are not verified"
      },
      {
        "component": "prelude",
        "detail": "the built-in prelude: its own contracts are checked at runtime, never proven"
      },
      {
        "component": "runtime",
        "detail": "runtime/fastc_runtime.h: hand-written C (I/O, traps, allocation)"
      },
      {
        "component": "c_compiler",
        "detail": "the C compiler and libc that build the generated C"
      }
    ]
  },
  "guarantees": {
    "assumptions": 0,
    "checks_removed": {
      "contract": 0,
      "entry": 2,
      "safety": 0,
      "total": 2
    },
    "contracts": {
      "proven": 0,
      "total": 0,
      "unchecked": 0
    },
    "doc": "https://docs.fastc-lang.com/language/what-proofs-guarantee/",
    "examples": {
      "entailed": 0,
      "not_entailed": 0
    },
    "level": "V3",
    "level_reached": null,
    "meets_v3": false,
    "not_covered": [
      "termination",
      "allocation failure",
      "stack depth",
      "FFI and unsafe code",
      "the trusted base (compiler, prelude, runtime, C compiler, solver)",
      "whether the contract says what you meant"
    ],
    "panics_never": {
      "not_proven": 0,
      "proven": 0
    },
    "passes": false,
    "requires": {
      "proven_at_call_sites": 2,
      "total": 2
    },
    "runtime_checks_allowed": 0,
    "runtime_checks_kept": {
      "contract": 0,
      "entry": 0,
      "safety": 1,
      "total": 1
    },
    "schema": "fastc.guarantees.v1"
  }
}
```

The tool description tells the agent to fix the code or add a guard, and not to weaken the contract without asking.

## 7. Is the spec strong enough?

`after.fc` is proven, but a proof is only as good as its contract. The contract says the result lies in `[offset, buf_len]`, and nothing more. `fastc mutate` checks how much that pins down. It makes small changes to the body (flip a comparison, return a parameter, replace an operand, and so on) and re-proves each one. A changed body that still verifies is a *spec gap*:

```text
$ fastc mutate after.fc
payload_end: 22 mutants: 16 killed, 6 survived, 0 inconclusive, 0 stillborn; score 73% (16/22)
  SURVIVED payload_end#5 flip-comparison (line 14): `>` to `>=`
    @@ -14 +14 @@
    -    if (len > (buf_len - offset)) {
    +    if (len >= (buf_len - offset)) {
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
  SURVIVED payload_end#7 replace-operand (line 14): operand `buf_len` to `offset`
    @@ -14 +14 @@
    -    if (len > (buf_len - offset)) {
    +    if (len > (offset - offset)) {
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
  SURVIVED payload_end#9 replace-operand (line 14): operand `offset` to `buf_len`
    @@ -14 +14 @@
    -    if (len > (buf_len - offset)) {
    +    if (len > (buf_len - buf_len)) {
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
  SURVIVED payload_end#12 replace-operand (line 15): operand `offset` to `buf_len`
    @@ -15 +15 @@
    -        return offset;
    +        return buf_len;
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
  SURVIVED payload_end#17 return-parameter (line 17): return `buf_len` instead of `offset + len`
    @@ -17 +17 @@
    -    return offset + len;
    +    return buf_len;
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
  SURVIVED payload_end#19 return-parameter (line 17): return `offset` instead of `offset + len`
    @@ -17 +17 @@
    -    return offset + len;
    +    return offset;
    still proven: @ensures(result >= offset) [PO-08fd54d0c5], @ensures(result <= buf_len) [PO-9b260baab2]
1 function(s) mutated: 16 killed, 6 survived; mutation score 73%
Each survivor is a change to the body that the contract does not rule out. Strengthen the @ensures (ask before changing a contract), or confirm the behaviour really is unspecified.
```

Six wrong bodies still verify. The worst is `payload_end#19`: a parser that always returns `offset`, so it drops every payload, satisfies the contract. The contract needs to say which of the two values the function returns ([`spec.fc`](spec.fc)):

```text
$ diff after.fc spec.fc
5a6,8
> // spec.fc: after.fc with a contract that says which of the two it returns
> // (step 7 of the showcase: `fastc mutate`).
> //
11a15,16
> @ensures((len > (buf_len - offset)) || (result == (offset + len)))
> @ensures((len <= (buf_len - offset)) || (result == offset))
[exit status 1]
```

The stronger contract is proven, and every mutant is now killed:

```text
$ fastc mutate spec.fc --fail-on-survivors
payload_end: 22 mutants: 22 killed, 0 survived, 0 inconclusive, 0 stillborn; score 100% (22/22)
1 function(s) mutated: 22 killed, 0 survived; mutation score 100%
```

`--fail-on-survivors` makes the score a CI gate. The same check is available to agents as the MCP `mutate` tool. A survivor is a question for whoever owns the spec: strengthen the `@ensures`, or confirm that the behaviour really is unspecified.

## Reproduce it

From a checkout of the `phase-3/verification-ir` stack (or later), with `z3`, `cc` and `python3` on PATH:

```sh
cargo build --release -p fastc
examples/showcase/agent-bug/reproduce.sh      # the whole demo; exits non-zero if anything changes
examples/showcase/agent-bug/test.sh           # just the happy-path test
```

`reproduce.sh` runs every command above in a scratch directory with a fresh `HOME` and `XDG_CACHE_HOME`. It checks each exit code and compares the output with [`expected.txt`](expected.txt). Z3 chooses the counterexample, so another Z3 version may print different numbers. The script therefore checks them by meaning rather than by value: they must satisfy the `@requires`, make `offset + len` wrap, and land `result` below `offset`. It then feeds those numbers to the C binary. `cargo test` runs it through `crates/fastc/tests/showcase_agent_bug.rs` whenever z3 is installed, so the demo can't drift silently. `reproduce.sh --update` regenerates `expected.txt`, and `TRANSCRIPT=path reproduce.sh` saves the raw transcript.

[`demo.tape`](demo.tape) is the [VHS](https://github.com/charmbracelet/vhs) script for the GIF. To render it, run `vhs examples/showcase/agent-bug/demo.tape` from the repository root.

The GIF has not been rendered yet: `vhs` was not installed on the machine that produced this transcript. The tape is committed so anyone with `vhs` can render it.
