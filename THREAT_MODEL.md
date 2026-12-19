# Threat model: what fastC guarantees, what it trusts, and its known holes

fastC makes claims about programs: that a function without a capability argument cannot do I/O, that build steps run no code, and that a "proven" contract holds. This document states exactly what those claims mean, what they rely on, and where they are known to fall short. If you find a gap that isn't listed here, please report it privately through the repository's **Security** tab or to security@fastc-lang.com.

## What the guarantees mean

**Capabilities.** I/O in the standard prelude requires a capability value (`CapFsRead`, `CapNetConnect`, ...) as an argument. These values can only be created by `caps::init()`, which may only be called from `main` (`cap_check.rs`). A function that receives no capability, and calls nothing that does, cannot reach prelude I/O. This is a property of fastC code only: see *Escape hatches* below.

**Contracts.** `@requires` and `@ensures` are checked in one of two ways:

- **Runtime (the default):** a failing clause calls `fc_trap()`, which aborts. Nothing proceeds on a violated contract.
- **Proven:** the discharge pass shows the clause always holds, and the runtime check is removed. Proofs are about *partial correctness*: every execution that reaches the check satisfies it. An execution may still abort earlier, for example on a signed overflow trap.

`discharge.json` reports which clauses were proven and by which tier: `syntactic`, or `smt` (Z3, only with `--prove`). Anything not proven keeps its runtime check.

**No build-time code.** `fastc.toml` is declarative. `fastc build` and `fastc fetch` never execute code from a dependency. Dependencies are pinned by sha256 in `fastc.lock`.

## Trusted computing base

A guarantee is only as strong as the components it relies on. All of the following are trusted and none is formally verified:

| Component | Why it matters |
|---|---|
| The fastC compiler (`crates/fastc`, Rust) | Parsing, checking, lowering and C emission are unverified. A compiler bug can break any guarantee. |
| The C compiler and libc | fastC emits C11; `cc`/`clang`/`zig cc`/`tcc` and the target libc must compile and run it faithfully. |
| `runtime/fastc_runtime.h` | Hand-written C used by every program (I/O helpers, traps, allocation). |
| The built-in prelude (`src/prelude.rs`) | Standard library code compiled into every program. Its own contracts are not proven. |
| Z3, when `--prove` is used | fastC trusts Z3's `unsat` verdict. It does not check a proof certificate. |
| The discharge cache, `<project>/.fastc/cache/discharge/` | Stores verdicts keyed by the SMT query. Anyone who can write there can make fastC drop runtime checks. |
| The build cache, `~/.cache/fastc/build/` | Stores emitted C keyed by source, options and compiler identity (version plus executable size and mtime). Anyone who can write there can substitute arbitrary C. |
| Release infrastructure | GitHub Actions, Sigstore (cosign keyless) and the SLSA generator vouch for release binaries. |

## Escape hatches

These are deliberate and visible in source, but they are outside the guarantees:

- **`extern` blocks / FFI.** Foreign functions have no contracts and no capability checks. Code reached through FFI can do anything.
- **`unsafe` blocks and `unsafe fn`.** They permit operations that safe fastC code rejects; reasoning about them is the author's job.
- **Unsigned arithmetic wraps** (documented in `docs/safety.md`). Signed arithmetic traps on overflow; unsigned arithmetic does not. Contracts about unsigned values are checked with wrapping semantics.

## Known holes

These are the known ways the guarantees are weaker than they might appear. Each has an issue or a roadmap item.

1. **Integer reasoning.** As of 2.0 work (#13), the SMT tier is bit-precise: integers are fixed-width bitvectors. Unsigned arithmetic wraps as in C. Signed arithmetic is assumed not to overflow in code that already ran (it would have trapped), and must be proven not to overflow in the clause whose check is removed. `usize`/`isize` are not encoded, because their width differs between targets (32-bit on wasm32). In 1.0 the tier used unbounded integers, which was unsound for unsigned arithmetic until a stop-gap kept those checks at runtime.
2. **Contract expressions are not typechecked.** A malformed clause can be accepted and lowered to C that the C compiler rejects or that means something unexpected. Planned for 2.0, with the typed verification IR.
3. **`@ensures` is only modelled for straight-line bodies.** When a body is more than a single `return expr;`, Z3 sees `result` as unconstrained, and the obligation is reported as a runtime check rather than "disproved". This affects completeness only: fewer proofs, never unsound ones. Path-sensitive modelling is #20.
4. **Call-site obligations are reported but never used.** `discharge.json` lists call sites whose preconditions Z3 proves, but the callee's runtime check always stays in.
5. **Capability checks cover construction and `main`-only initialisation.** There is no transitive effects analysis yet: `caps_summary` reports the capabilities a function takes as parameters, not what its callees use.
6. **Windows.** The generated C targets POSIX. The compiler builds and runs on Windows, but its output does not compile there yet.

## Reporting

Report vulnerabilities privately via **Security → Report a vulnerability** on the affected repository, or email security@fastc-lang.com. A proof that holds in `discharge.json` but fails at runtime, a way to construct a capability outside `caps::init`, and a way to run code during a build are all vulnerabilities.
