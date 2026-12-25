# An agent wrote a packet parser. It compiles, its test passes, and it overflows the heap.

This is a one-minute fastC demo. An AI agent writes a small, realistic function with a bug that ships in C every year. The compiler finds the exact input that triggers it, proposes a repair that Z3 has checked, and only accepts the build once the fix is proven.

> **Status:** this uses the verification features that shipped in [fastC 1.1](https://github.com/fastc-lang/fastC/releases/tag/v1.1): `fastc prove`, bit-precise counterexamples, verified repair suggestions, and verification levels V0 to V3. fastC 1.0 has contracts as runtime checks and capability-typed I/O, but not `fastc prove`.

Every output below is pasted verbatim from [`transcript.txt`](transcript.txt), written by [`reproduce.sh`](reproduce.sh) (the only substitution: the checkout path is shown as `<repo>`). The run used Z3 5.5.0, gcc 13.3 and x86_64 Linux, with an empty proof cache.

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
$ fastc prove before.fc --function payload_end
PO-341458c5e4  payload_end                  requires  buf_len <= 65535                 proven at every call site (entry check removed)
PO-167c6c7e44  payload_end                  requires  offset <= buf_len                proven at every call site (entry check removed)
PO-08fd54d0c5  payload_end                  ensures   result >= offset                 DISPROVED: buf_len=1 len=4294967295 offset=1 result=0  (suggest @requires(((offset + len) > buf_len) || ((offset + len) >= offset)))
PO-9b260baab2  payload_end                  ensures   result <= buf_len                proven (smt)
4 obligations: 1 proven (0 syntactic, 0 interval, 1 smt), 2 runtime, 0 unknown, 1 disproved
[exit status 1]
# prove wall time: 315 ms
```

Here is the counterexample: `buf_len=1 len=4294967295 offset=1 result=0`. The header claims a payload of `0xFFFFFFFF` bytes. In `u32`, `1 + 4294967295` wraps to `0`. That passes the `end > buf_len` check, so the function returns an end that is *before* the start. The whole `fastc prove` run, including the search for a repair, took about a third of a second of wall time (one run on a loaded 24-core machine; the counterexample's inputs are minimised, which costs one extra solver query).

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

The prover already suggested a fix. It is a `@requires` built from the weakest precondition, which Z3 has confirmed makes the postcondition hold. Here it is applied as-is:

```text
$ fastc prove suggested.fc --function payload_end
PO-341458c5e4  payload_end                  requires  buf_len <= 65535                 proven at every call site (entry check removed)
PO-167c6c7e44  payload_end                  requires  offset <= buf_len                proven at every call site (entry check removed)
PO-b45365f6fc  payload_end                  requires  ((offset + len) > buf_len) || ((offset + len) >= offset) proven at every call site (entry check removed)
PO-08fd54d0c5  payload_end                  ensures   result >= offset                 proven (smt)
PO-9b260baab2  payload_end                  ensures   result <= buf_len                proven (smt)
5 obligations: 2 proven (0 syntactic, 0 interval, 2 smt), 3 runtime, 0 unknown, 0 disproved
```

The suggestion is verified, but here it is the wrong fix: it pushes the check onto every caller, and callers get `len` straight from the wire. Fixing the body is better. Compare `len` against the room that is left, which cannot wrap because `offset <= buf_len` ([`after.fc`](after.fc)):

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

At level V3, every obligation must be proven or the build fails. The buggy version is refused, with the counterexample and the fix in the error:

```text
$ cp before.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc
No dependencies to fetch.
Compiling: /tmp/tmp.eaDnGEXf89/demo/frame/src/main.fc (verification V3)
Error: fastc::verify

  × Verification error: not proven at V3: PO-08fd54d0c5 fn `payload_end`
  │ ensures `result >= offset`: disproved (counterexample buf_len=1
  │ len=4294967295 offset=1 result=0)
    ╭─[/tmp/tmp.eaDnGEXf89/demo/frame/src/main.fc:10:10]
  9 │ @requires(offset <= buf_len)
 10 │ @ensures(result >= offset)
    ·          ────────┬───────
    ·                  ╰── here
 11 │ @ensures(result <= buf_len)
    ╰────
  help: add `@requires(((offset + len) > buf_len) || ((offset + len) >=
        offset))` to `payload_end`; Z3 confirmed it makes the goal hold
[exit status 1]
```

The fixed version builds, and its tests pass:

```text
$ cp after.fc frame/src/main.fc && cd frame && fastc build --level V3 --cc && ./build/main && echo "V3 build OK, tests pass"
No dependencies to fetch.
Compiling: /tmp/tmp.eaDnGEXf89/demo/frame/src/main.fc (verification V3)
  Contracts: 6 proven, 2 runtime, 0 unknown, 0 disproved
  Wrote: build/main.c
  Wrote: build/main.h
FastC compilation complete.
Compiling C code with cc...
  cc build/main.c -o build/main -g -O0 -ffp-contract=off -lm
  Wrote: build/main
C compilation complete.
V3 build OK, tests pass
```

Because the postconditions are proven, their runtime checks are removed from the generated C. The two `@requires` entry checks stay, because they guard against callers, and callers here see untrusted input. (`fastc prove` above reports them as proven at every call site, since the file's only caller is its own test in `main`; since 1.3 `fastc compile` then drops them. `fastc build` emits a C header, so any C code could call `payload_end`, and it keeps both checks.)

```text
$ fastc compile after.fc -o after_v1.c --level V1 && body after_v1.c > v1.txt && body frame/build/main.c > v3.txt && grep -c fc_contract_fail v1.txt v3.txt
v1.txt:6
v3.txt:2
$ diff -u --label 'after.fc at V1 (all checks)' --label 'after.fc at V3 (proven)' v1.txt v3.txt
--- after.fc at V1 (all checks)
+++ after.fc at V3 (proven)
@@ -7,20 +7,8 @@
     }
     if (len > ((buf_len - offset))) {
         uint32_t __ensures_result = offset;
-        if (!(__ensures_result >= offset)) {
-            fc_contract_fail("PO-08fd54d0c5: @ensures(result >= offset) in payload_end");
-        }
-        if (!(__ensures_result <= buf_len)) {
-            fc_contract_fail("PO-9b260baab2: @ensures(result <= buf_len) in payload_end");
-        }
         return __ensures_result;
     }
     uint32_t __ensures_result = (offset + len);
-    if (!(__ensures_result >= offset)) {
-        fc_contract_fail("PO-08fd54d0c5: @ensures(result >= offset) in payload_end");
-    }
-    if (!(__ensures_result <= buf_len)) {
-        fc_contract_fail("PO-9b260baab2: @ensures(result <= buf_len) in payload_end");
-    }
     return __ensures_result;
 }
[exit status 1]
```

## 6. The same loop, driven by an agent over MCP

An agent calls the `prove` tool on `fastc mcp` and receives the same report as JSON. It gets stable obligation IDs, the counterexample, and the verified suggestion:

```text
$ cat prove_request.jsonl
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"prove","arguments":{"path":"before.fc","function":"payload_end","unresolved":true}}}
$ fastc mcp < prove_request.jsonl | python3 -c 'import json, sys; r = json.load(sys.stdin); print(json.dumps(json.loads(r["result"]["content"][0]["text"]), indent=2))'
{
  "proven": 0,
  "runtime": 2,
  "unknown": 0,
  "disproved": 1,
  "tiers": {
    "syntactic": 0,
    "interval": 0,
    "smt": 0
  },
  "safety_checks": {
    "removed": 0,
    "kept": 0
  },
  "obligations": [
    {
      "id": "PO-341458c5e4",
      "function": "payload_end",
      "clause": "requires",
      "index": 0,
      "status": "runtime",
      "level": "V2",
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
      "level": "V2",
      "runtime_check": false,
      "proven_at_call_sites": true,
      "goal": "offset <= buf_len",
      "reason": "precondition: proven at every call site, and the function is only called directly, so its entry check is removed"
    },
    {
      "id": "PO-08fd54d0c5",
      "function": "payload_end",
      "clause": "ensures",
      "index": 0,
      "status": "disproved",
      "level": "V2",
      "runtime_check": true,
      "goal": "result >= offset",
      "reason": "Z3 found a counterexample \u2014 runtime check retained (in payload_end). Given the declared @requires and every path through the function body, Z3 found inputs for which @ensures does not hold. Fix the body for those inputs, or exclude them with a @requires if the function should not accept them (an implementation of a spec can't add one). If the @ensures itself is wrong, changing it is a contract change: ask first. The runtime check stays in until then.",
      "suggestion": {
        "requires": "((offset + len) > buf_len) || ((offset + len) >= offset)"
      },
      "counterexample": {
        "buf_len": 1,
        "len": 4294967295,
        "offset": 1,
        "result": 0
      }
    }
  ],
  "checks": []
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
