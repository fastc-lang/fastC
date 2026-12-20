# Threat model: what fastC guarantees, what it trusts, and its known holes

fastC makes claims about programs: that a function without a capability argument cannot do I/O, that build steps run no code, and that a "proven" contract holds. This document states exactly what those claims mean, what they rely on, and where they are known to fall short. If you find a gap that isn't listed here, please report it privately through the repository's **Security** tab or to security@fastc-lang.com.

## What the guarantees mean

**Capabilities.** I/O in the standard prelude requires a capability value (`CapFsRead`, `CapNetConnect`, ...) as an argument. These values can only be created by `caps::init()`, which may only be called from `main` (`cap_check.rs`). A function that receives no capability, and calls nothing that does, cannot reach prelude I/O. This is a property of fastC code only: see *Escape hatches* below. The exception is the standard streams: reading stdin and writing stdout or stderr (`io::read_line`, `io::println`, `io::eprintln`, ...) needs no capability, because the process's caller opened them. A function with no capabilities can therefore still consume its input and print; it cannot open files, list directories, spawn processes or reach the network.

**Contracts.** `@requires` and `@ensures` are checked in one of two ways:

- **Runtime (the default):** a failing clause calls `fc_trap()`, which aborts. Nothing proceeds on a violated contract.
- **Proven:** the discharge pass shows the clause always holds, and the runtime check is removed. Proofs are about *partial correctness*: every execution that reaches the check satisfies it. An execution may still abort earlier, for example on a signed overflow trap.

`discharge.json` reports which clauses were proven and by which tier: `syntactic`, `interval`, or `smt` (Z3). Anything not proven keeps its runtime check. Both statements hold at verification levels V1 to V3. At V0, contracts are not checked at all (see below).

**Modular verification** (#87, since 1.3 (unreleased)). A proof in a caller may assume a callee's `@ensures` after the call returns, but only a clause that holds whenever execution continues past the call: the callee runs at V1 or above (so the clause is checked at its every `return`, or proven), never changes its parameters, returns a value, and is neither generic nor `unsafe` ([docs/vir.md](docs/vir.md#modular-verification-87)). With static discharge on, a `@requires` clause loses its entry check at V2 and V3 when the call-site obligation is proven, by the interval or SMT tier, at every call in the program, each in a caller at V2 or V3, and the function can't be entered any other way: it is not `main`, its name is never used as a value, and no C header is emitted. `fastc build` always emits a header, so there every entry check stays. As for refined parameters, the guarantee does not extend to C code that calls a fastC function directly without a header.

**Safety checks** (#63, #88, since 1.3 (unreleased)). A signed overflow, division-by-zero or bounds check whose obligation is proven is removed at V2 and V3, and the C computes the plain operation. The proof assumes what every other proof in the function assumes (its `@requires`, refinements, earlier traps and the callee `@ensures` above). Unproven checks stay, nothing is removed at V0 or V1, and checks inside contract clauses and other specifications always stay. `discharge.json` lists every safety-check obligation under `checks`, with `check_removed`.

**`@assert` and loop `@invariant`s** (#23) are checked like contract clauses: at V1-V3 an unproven one keeps its runtime check (an invariant at the head of every iteration, removed only when both its entry and its preservation obligations are proven), and at V0 they are not checked. **Ghost code** (`ghost let`) is erased from the C unless a check that stays in reads it; the verifier assumes nothing about it, so a proof never depends on ghost code having run.

**Refinement types** (#22). `type Port = u16 where self > 0;` means: every value of type `Port` that a fastC program creates satisfies `self > 0`. Every flow into a refined type (a `let`, an assignment, a `return`, a struct field, a call argument) is checked at runtime unless it is proven, **at every level, V0 included**, because proofs elsewhere assume refined parameters, locals and call results satisfy their predicates. To keep this closed, a refined type may only be the type of a parameter, a return value, a local or a non-generic struct field (never inside a pointer, `opt`, array, function type, cast, `const` or `extern` signature), and a refined variable or field can't be borrowed mutably. A function with refined parameters relies on its callers' checks at direct calls; it checks them again on entry when it can be entered any other way: its name is used as a value, it is `main`, or `--emit-header` makes it callable from C. The guarantee does not extend to C code that calls a fastC function directly without a header, or to writes through `unsafe` code, raw pointers or FFI. Struct fields are checked on write but never assumed by the verifier. A division by a refined variable whose predicate syntactically rules out zero (`self != 0`, `self > 0`, ...) has no zero check; this does not depend on Z3.

### Verification levels

The level a function is built at decides which of the above applies to its contracts:

| Level | Guarantee |
|---|---|
| **V0** | None about contracts. No contract check is emitted, so execution continues past a violated `@requires` or `@ensures`. Memory-safety checks (bounds, signed overflow, null) are all kept, so they don't depend on contracts. Capabilities and types are enforced as at every level. |
| **V1** | Every clause and every safety check is checked at runtime, even one discharge proved. A violation always aborts. Proofs are reported but trusted for nothing. |
| **V2** | A violation of a clause that is not proven aborts. A proven clause's check is removed, and so (since 1.3 (unreleased)) is a proven overflow, division or bounds check, and an entry check proven at every call site. That relies on the proof (and so on the trusted computing base below, including Z3 and the discharge cache). |
| **V3** | V2, plus: every `@ensures`, `@assert`, `@invariant` (entry and preservation) and refinement flow in the function, and every call-site obligation the discharge pass generates for calls it makes, is proven. If any is not, the build fails. Each `@requires` keeps its entry check unless the clause is universally true or (since 1.3 (unreleased)) proven at every call site, as at V2. Safety checks never fail a build. |

What V3 does **not** promise:

- **Not every call is analysed.** Call-site obligations are generated for direct calls (and calls through a local function pointer) found in `let`, assignment, `return`, expression, `if`, `while`, block, `unsafe`, `defer` and (since 1.3) `if let` statements, whose arguments substitute into the provable subset. Calls inside `for` and `switch`, calls nested in other expressions, and calls whose arguments are outside the subset produce no obligation. Their callees' `@requires` checks still run, so such a call aborts rather than proceeding on a violated precondition.
- **Branch conditions are assumed only in callers VIR models.** When the caller's body is loop-free and within the verification IR's subset (#20, [docs/vir.md](docs/vir.md)), a call-site obligation is the weakest precondition at the call, so `if (x > 0) { f(x); }` is proven. In a caller VIR does not model (loops, `switch`, `unsafe` blocks, ...), the obligation assumes only the caller's `@requires`, and only if the caller never assigns or shadows a parameter and the call is not in an `unsafe` block. Otherwise it is not proven and fails V3.
- **`allow_unknown = true` weakens V3.** An `unknown` obligation then passes with its runtime check in place.
- **Levels are per function, and a V0 function checks nothing.** A V3 function's own proofs assume its `@requires` hold on entry. That assumption holds because the entry check stays in, or (since 1.3 (unreleased)) because every caller is at V2 or V3 and proves it at its call.

A V0 function can only weaken its own contracts. No proof in another function assumes a V0 function's contract: a caller assumes a callee's `@ensures` only when the callee runs at V1 or above, and an entry check is removed only on the strength of callers at V2 or V3. At V0 and V1 no overflow, division or bounds check is removed.

V3 makes a build depend on Z3's verdicts. A missing `z3` fails a V3 build, unless the syntactic tier proves every obligation, rather than silently falling back to runtime checks.

### What "proven" means, and what decides it

"Proven" means Z3 answered `unsat` (no counterexample exists) for the obligation's query, or the syntactic or interval tier showed it. Since 1.3 (unreleased, #141), Z3's effort is bounded by its **resource limit** (`rlimit`, `[verification] prove_rlimit` / `--prove-rlimit`, default 10,000,000 units per query), which counts work, not time. Given the same source, the same Z3 binary and the same limit, the verdicts are the same on every machine and under any load, so a V3 build that passes on a developer's laptop passes in CI, and the other way round.

Wall-clock time is only a safety net (`prove_timeout_ms` / `--prove-timeout-ms`, default 60 s per query). When it fires, the obligation is `unknown` with `"timed_out": true`, its check stays in, and at V3 the build fails with "solver timed out (machine load?)". Such a verdict is never stored in the proof caches, and the build is not stored in the build cache, so load can make a build fail, but never makes it pass, and never leaves a stale result behind. Before 1.3 the budget was 500 ms of wall-clock time, so a correct program could fail V3 on a busy machine.

The resource limit does not affect soundness: a spent limit gives `unknown`, which keeps the runtime check. Z3's unit counts can change between Z3 releases, so upgrading Z3 may turn a borderline `proven` into `unknown` (or the reverse); the proof caches are keyed by the Z3 binary and the limit.

**No build-time code.** `fastc.toml` is declarative. `fastc build` and `fastc fetch` never execute code from a dependency. Dependencies are pinned by sha256 in `fastc.lock`.

## Trusted computing base

A guarantee is only as strong as the components it relies on. All of the following are trusted and none is formally verified:

| Component | Why it matters |
|---|---|
| The fastC compiler (`crates/fastc`, Rust) | Parsing, checking, lowering and C emission are unverified. A compiler bug can break any guarantee. |
| The C compiler and libc | fastC emits C11; `cc`/`clang`/`zig cc`/`tcc` and the target libc must compile and run it faithfully. |
| `runtime/fastc_runtime.h` | Hand-written C used by every program (I/O helpers, traps, allocation). |
| The built-in prelude (`src/prelude.rs`) | Standard library code compiled into every program. Its own contracts are not proven. |
| The verification IR and its tiers (`src/vir/`, `src/discharge/`) | Lowering to VIR, VC generation and the interval tier decide what counts as proven. They are tested differentially, not verified: interval proofs against Z3 (random functions, `examples/`), and every verdict against generated programs run with every check kept (V1) and with proven checks removed (V2), under UBSan (`tests/soundness_differential.rs`, #93; see docs/testing.md). |
| The refinement pass (`src/refine.rs`) and the flow checks in lowering | Decide where a value flows into a refined type, and so where a check is emitted. A missed flow would let an unchecked value be assumed. Debug builds assert that every recorded flow was lowered with its check. |
| Z3, when `--prove` is used | fastC trusts Z3's `unsat` verdict. It does not check a proof certificate. |
| The discharge caches, `<project>/.fastc/cache/discharge/` and `<project>/.fastc/cache/queries/discharge/` | Store verdicts keyed by the SMT query (which includes Z3's resource limit), and whole-function obligation records keyed by the function, its callees' contracts, the refinements it depends on, the values of constants, the solver setup (tiers, resource limit, Z3 binary) and the compiler identity. A verdict from a query that hit the wall-clock safety net is never stored. Anyone who can write there can make fastC drop runtime checks. |
| The build cache, `~/.cache/fastc/build/` | Stores emitted C keyed by source, options and compiler identity (version plus executable size and mtime). Anyone who can write there can substitute arbitrary C. |
| Release infrastructure | GitHub Actions, Sigstore (cosign keyless) and the SLSA generator vouch for release binaries. |

## Escape hatches

These are deliberate and visible in source, but they are outside the guarantees:

- **`extern` blocks / FFI.** Foreign functions have no contracts and no capability checks. Code reached through FFI can do anything.
- **`unsafe` blocks and `unsafe fn`.** They permit operations that safe fastC code rejects; reasoning about them is the author's job.
- **Unsigned arithmetic wraps** (documented in `docs/safety.md`). Signed arithmetic traps on overflow; unsigned arithmetic does not. Contracts about unsigned values are checked with wrapping semantics.

## Known holes

These are the known ways the guarantees are weaker than they might appear. Each has an issue or a roadmap item.

1. **Integer reasoning.** As of 1.1 (#13), the SMT tier is bit-precise: integers are fixed-width bitvectors. Unsigned 32/64-bit arithmetic wraps as in C. Signed `+ - *` and division by zero trap, so code that already ran is assumed not to have hit them, and the clause whose check is removed must be proven not to. `MIN / -1` is not trapped (C leaves it undefined), so it must be proven not to happen anywhere on the path (#20). Signed negation has trapped at runtime since 1.0 (#40), but the verifier still treats negating the minimum like `MIN / -1`, as something that must be proven not to happen; that costs proofs, never soundness. `u8`/`u16` arithmetic is computed in C `int`, not at the narrow width, and wraps only when stored (#149); since 1.3 (unreleased) the verifier models exactly that, and refuses arithmetic that could overflow `int`, which is undefined in the generated C (#148). `usize` is modelled at both of its widths: a proof must hold with 32-bit and with 64-bit `usize`, each wrapping at its width (#94). `isize` is not encoded. In 1.0 the tier used unbounded integers, which was unsound for unsigned arithmetic until a stop-gap kept those checks at runtime.
2. **Lowering still infers its own C types.** Since #19, contract clauses are typechecked like the body (a clause must be a `bool`; `@requires(x + true)` is a type error; an integer literal takes its operand's type and must fit it), and the checker's expression types feed verification through a side table. The C backend does not read that table yet: it re-infers types, and the verifier refuses to model any arithmetic whose lowered overflow check would use a different type than the checker's, so a divergence costs a proof rather than producing a wrong one. Since 1.3 (unreleased) that includes arithmetic on a direct call's result, typed (as lowering does) by the callee's declared return type, and a removed safety check is also re-checked against lowering's own view of the operation's type or array length.
3. **Bodies are modelled only in part.** Since #20 the verification IR models `if`/`else`, `let`, assignments to locals, calls and multiple returns, with branch conditions as assumptions ([docs/vir.md](docs/vir.md)), and loops (#23, #94). Since 1.3 (#137) `if let` is modelled, and an `opt` / `res` value is modelled by its variant (`is_some` / `is_ok`) but not its payload, which is unconstrained. Bodies with loops whose condition calls a function, `switch`, `defer`, `unsafe` blocks, stores through pointers, fields or indexes, or that take an address are not modelled. For those, Z3 sees `result` (and any parameter the body changes) as unconstrained, and the obligation is reported as a runtime check rather than "disproved"; `@assert`s, refinement flows and safety checks in them stay runtime checks. A model of a loop's VC is a state the invariants allow, which may be unreachable, so it is reported as a runtime check too. Since 1.3 (unreleased), a call assumes the callee's `@ensures` under the conditions above, and otherwise returns any value (its refined return type's predicate still holds); an array element read is any value of its type. A model that reads a call's result or an element is reported as a runtime check, not a counterexample. Proofs are partial correctness: a loop is not proven to terminate. These limits affect completeness only: fewer proofs, never unsound ones.
4. **Call-site obligations remove an entry check only in a closed program.** Since 1.3 (unreleased) a `@requires` entry check is removed when every call site proves it and nothing else can enter the function (see *Contracts* above); with a C header (`--emit-header`, and every `fastc build`), or a function used as a value, the callee's check always stays. The call-site walker skips some statement forms (calls there keep the entry check), and assumes branch conditions only in callers VIR models (see *Verification levels*).
5. **Capability checks cover construction and `main`-only initialisation.** There is no transitive effects analysis yet: `caps_summary` reports the capabilities a function takes as parameters, not what its callees use.
6. **Windows.** The generated C targets POSIX. The compiler builds and runs on Windows, but its output does not compile there yet.
7. **Prelude cryptography is unaudited and only best-effort constant time.** `mod crypto` (SHA-256, HMAC-SHA-256, `constant_time_compare`, `random_bytes`, 1.2) passes the NIST and RFC 4231 test vectors but has had no independent review. `constant_time_compare` has no data-dependent branch or early exit in the generated C, and gcc and clang at `-O2` keep it that way on x86-64 and AArch64 today, but the C compiler is in the TCB and may legally turn branch-free C into branching machine code; the buffers `hmac_sha256` overwrites before freeing them may not be cleared if the compiler removes those stores. Nothing in fastC models timing. For production secrets, call libsodium (or another vetted library) through FFI.
8. **Bounds checks cover slices and, since 1.3 (unreleased), arrays.** Before 1.3, `at(a, i)` on an `arr(T, N)` had no bounds check in the generated C. A slice parameter's length can't be named in fastC, so a bounds check on one is never proven or removed; only arrays and local byte-literal slices have a known length.

## Reporting

Report vulnerabilities privately via **Security → Report a vulnerability** on the affected repository, or email security@fastc-lang.com. A proof that holds in `discharge.json` but fails at runtime, a way to construct a capability outside `caps::init`, and a way to run code during a build are all vulnerabilities.
