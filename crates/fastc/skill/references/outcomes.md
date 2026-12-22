# What to tell a person a proof gives them

Report what was established and its scope, never "verified", "safe" or
"correct" on their own. The full table, with the release each item
shipped in, is the docs page "What proofs guarantee"
(https://docs.fastc-lang.com/language/what-proofs-guarantee/).

`fastc prove` and `fastc verify` end with "What this run guarantees";
the JSON has the same facts under `guarantees` (`fastc.guarantees.v1`):
`level`, `passes`, `meets_v3`, `level_reached`, `contracts` (goals
proven of total), `requires.proven_at_call_sites`, `checks_removed` and
`runtime_checks_kept` (`contract`, `entry`, `safety`), `panics_never`,
`examples`, `assumptions` (a count; the list is `verdict.assumptions`)
and `not_covered`. Quote these numbers.

| Result | Say | Do not say |
|---|---|---|
| `@ensures` `proven` | "holds on every return for inputs meeting `@requires`; callers may rely on it" | that the function terminates, or never traps |
| `call_site` proven at every call, entry check removed | "no caller passes input that breaks `@requires`" | that C code calling it is checked (`fastc build` keeps entry checks) |
| safety check removed | "that overflow / division / shift / bounds check can't fire, and is gone from the C" | anything about checks still `runtime`: those may abort |
| V3 passes | "every `@ensures`, `@assert`, `@invariant`, refinement and call-site obligation is proven" | "no runtime trap": safety checks may still stay (RFC 0014 is planned, not shipped) |
| `@panics(never)` proven | "no input meeting `@requires` can make it trap", plus its `assumes` | that allocation, the stack or `extern` code can't fail |
| `@example` `entailed` | "the contract pins that result down" | that the body was run or tested |
| refinement type | "every value fastC code makes of it satisfies the predicate" | values written by `unsafe` or C |
| `@invariant` proven | "holds before every iteration and after the loop" | that the loop terminates |
| escape analysis, moves (safe code) | "no reference outlives its local; no use after free or double free" | leaks, `unsafe`, FFI |
| capabilities | "with no capability it can't touch files, network or processes through the prelude" | stdin and printing; `extern` / `unsafe` code |
| spec + signed approval | "the contract it meets is the one a listed approver signed" | that the spec says what was meant |
| lints clean, `fastc mutate` 0 survivors | "the contract pins down the behaviour these mutants change" | that the contract is complete |
| proof bundle rechecked | "the solver answers were re-run independently and agree" | that the compiler encoded the program faithfully |

Never covered by any proof: termination, allocation failure, stack depth,
FFI and `unsafe` code, the trusted base (compiler, prelude, runtime, C
compiler, solver), whether the contract says what the user meant.

A good report: "V3 passes for `parse`: 6 of 6 goals proven, 4 safety
checks removed, 1 kept (`len - 1` may abort when `len == 0`); assumes
`getpid` (extern). The contract does not say what happens on empty
input."
