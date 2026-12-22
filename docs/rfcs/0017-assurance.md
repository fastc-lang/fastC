# RFC 0017 — Bounded tests and proof stability

- [Issue 340](https://github.com/fastc-lang/fastC/issues/340)
- Status — draft for 1.7

## Motivation

A project should be able to check a small input space without maintaining an external C driver. Reviewers also need to distinguish a missing solver from a skipped proof and a stable proof from one sensitive to solver settings.

## Design

`test "bytes"(x in 0..256) { @assert(x >= 0); }` reuses the half-open ranges of quantifiers. A named block may take one to sixteen distinct i32 binders with signed decimal literal bounds. Reject empty ranges and products above 65,536 before emitting C. The ordinary runner filters out these blocks. With `--exhaustive`, nested loops call the test once per tuple in declaration order. A return ends one invocation. A trap or timeout fails the block. Text and JSON list the declared product size (`combinations`).

`prove --brittleness N` repeats each selected SMT obligation N times without cache reads, varying solver seeds and reducing resource budgets by 1–25%. Preserve adaptive retries, solver selection and the original verdict. The optional JSON `brittleness` object gives `runs`, `checked` and `changes` with obligation ID, function, baseline and observed answers, seed, limit and ceiling.

## Verification and compatibility

No test result or replay authorizes check removal. V3 requires its solver even for a trivial program. Projects relying on solver-free V3 must install it. Below V3 the default solver remains optional and its absence is visible in prove and verify. Existing test syntax and default proof reports remain unchanged.

## Cost and alternatives

One process per tuple would isolate failures but make even short ranges expensive. One process per block preserves the runner's timeout and reporting unit. Replaying typed queries avoids recompilation and preserves split goals. The cost scales with N and the number of SMT obligations. Review should settle the domain cap and whether future CI modes should fail on instability.
