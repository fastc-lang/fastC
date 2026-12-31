# Direction

This document says what fastC is for, what it will not become, the principles that settle design arguments, where the language is going, and how decisions are made. It is the reference for every design discussion and RFC. Changing it requires an RFC.

## What fastC is

**fastC is a systems language for verifiable AI-generated software: a language native to software factories.**

A software factory, here, means many agents implementing specifications that people own, in parallel, with every part checked by the compiler before it is accepted.

Most code is now written by AI agents and reviewed by people. Writing it has become cheap; trusting it has not. fastC is designed so that a person, or a machine, can check what generated code is allowed to do and whether it does what it claims, without having to trust the author.

Three promises:

1. **Specify once.** Contracts (`@requires`, `@ensures`) and capabilities (`CapFsRead`, `CapNetConnect`, ...) live in the signature. A reviewer reads the signature, not the body.
2. **Generate freely.** Any model, however cheap, may write the implementation. The compiler gives precise, machine-readable feedback (stable obligation IDs, counterexamples, suggested fixes) so the model can repair its own work.
3. **Verify independently.** The compiler checks the implementation against the specification before it is accepted. Whatever it cannot prove stays checked at runtime, and a violated contract stops the program. It is never silently ignored.

The goal is **the most practical correctness per millisecond, per megabyte and per dollar**.

## What fastC will not become

These are commitments. Proposals that cross them will be declined.

- **No code execution at build time.** No build scripts, procedural macros, compile-time evaluation of user code or install hooks. A dependency is data.
- **No ambient authority.** I/O requires a capability passed as an argument. There will be no "just this once" global escape outside `extern`/`unsafe`.
- **No silent weakening of guarantees.** A contract that cannot be proven keeps its runtime check. Optimisations never remove a check that has not been proven. A soundness bug is a release-blocking bug.
- **Not a theorem prover.** No dependent types and no user-written proof scripts. Verification is automatic, or it falls back to runtime checks. Projects that need machine-checked proofs of arbitrary mathematics should use Lean, F* or Dafny, or Anthropic's Rattle. The compiler's own correctness proof (2.0, below) is written by its maintainers in a proof assistant; fastC users never write or read proofs.
- **No garbage collector and no mandatory runtime.** Output is portable C11, and binaries stay small.
- **No central package registry.** Dependencies are git sources pinned by content hash.
- **Not a large language.** Every feature must pay for itself in what an agent can generate correctly and what a reviewer can check. Expressiveness alone is not a reason.

## Design principles

When proposals conflict, these decide, in this order:

1. **Soundness over completeness.** It is better to prove less than to prove something false.
2. **Readable signatures over clever bodies.** What a function may do, and what it promises, must be visible at its declaration.
3. **Machine-readable before human-pretty.** Every diagnostic and report has a stable JSON form that tools can depend on. Human text is a rendering of it.
4. **Cheap feedback.** Fast incremental checks and bounded solver budgets. A proof that takes minutes is a bug report, not a feature.
5. **Portability.** Anything that works on one supported target works on all of them, and a proof holds on every target, or it is not a proof.
6. **Honesty in claims.** Documentation, benchmarks and marketing state only what is measured and shipped. Planned work is labelled as planned.

## Where it is going

**Everything below ships before 2.0. After 2.0 the roadmap broadens.** Work that was once filed as research with no commitment (proof certificates, capability effects, specification-preserving search, the RL environment) is now scheduled in 1.7 and 1.8. Each minor stays additive under [VERSIONING.md](VERSIONING.md); the grammar freeze and the V3 default wait for 2.0.

**1.0 to 1.5: verification arrived, additively.** `fastc prove` with stable obligation IDs, bit-precise integers, counterexamples and repair suggestions; verification levels V0 to V3; path-sensitive verification; refinement types, loop invariants and ghost code; specification files with spec-weakening detection and signed approvals; proven `@panics(never)` and spec examples; escape analysis and move semantics; proof caching, an agent skill and published soundness nets.

**1.6 (released): the syntax settles.** Compact function bodies (RFC 0010, #236), bounded quantifiers in contracts (#89), sum types and `match` (#243), and the rest of the syntax a self-hosted compiler needs: character and array literals, constant tables and sub-slices (#292). The 2.0 stability RFC (#244) is a draft, RFC 0031, proposing the grammar, the canonical `fmt` form and the reserved keywords that 2.0 freezes. The language also gained IEEE floats the verifier models (#322), text types (#323), untrusted data with validators (#314), embedded data tables (#319), calls in contracts (#324), library boundaries and guaranteed tail calls (#325), and termination (#294) and allocation (#295) claims. On the trust side: an assumptions ledger in every verdict (#183), proof bundles with `fastc recheck` (#184) and a cvc5 solver portfolio (#90). V3 also proves every overflow, bounds, division and shift check, so no runtime trap is left in V3 code (RFC 0014, #245), and the verifier models enough state for honest programs to get there (#270, #271, #273, #285, #286). For agents: `fastc guide`, `fastc verify`, work orders (`fastc plan`, #263), provenance (#264) and telemetry (#265). The package index and `fastc search` (#100, #101) arrived here, ahead of 1.8, with the fastc-core-csv package (#74). Toward the verified compiler, VIR's semantics is machine-checked in Rocq and HOL4 and a Pancake backend compiles the integer core (#234); nothing about the compiler's output is proven yet.

**1.7: trust.** Independently checkable proof certificates (V4, #34); an independent check of the emitted C with ACSL and Frama-C (#104); capability effects (#35) and attenuated capabilities (#103); generated verifier mutants (#222); reference implementations as specifications (#189); measured specification quality (#105); `fastc optimise`, specification-preserving search (#32); and fastC as a reinforcement-learning environment (#33).

**1.8: self-hosting and ecosystem.** The full compiler written in fastC, with a reproducible bootstrap: stage 1 builds stage 2, and stage 2 reproduces itself (#233). The ecosystem around it: a reviewed package index and `fastc search` (#100, #101; a first version shipped in 1.6), fastc-core at V3 and at the curation bar (#27, #9), the VS Code extension (#4), an enterprise readiness checklist (#10), published agent benchmarks and comparisons (#97, #98, #64, #188), the template repository (#102), and a public walkthrough of an agent writing fastC that a reviewer checks by reading signatures (#6).

**2.0: a verified compiler, and verification by default.**

- **A fully verified compiler (#234).** The goal is a machine-checked theorem of semantic preservation: for every program the compiler accepts, the behaviour of the emitted code is one that the source program's formal semantics allows, and every obligation reported as proven holds at run time. The proof is meant to cover the front end, each compiler pass and the verifier itself, and to reach machine code through the verified backend of [CakeML](https://cakeml.org) by way of its low-level language Pancake (proven in HOL4 down to machine-code bytes for x86-64, AArch64, RISC-V and ARMv7; BSD-licensed), so its correctness theorem composes with fastC's. The first target is a verified core (integers and control flow), which then grows to the whole language. gcc, clang and MSVC remain supported as a fast path that is not verified, and is labelled that way. What stays trusted (the HOL4 kernel, the CakeML/Pancake backend's stated assumptions, the operating system and hardware) will be written down in [THREAT_MODEL.md](THREAT_MODEL.md). **This is a goal in progress, not a property of any current release.** Until the end-to-end theorem is checked, fastC does not call its compiler verified, and each stage is described only as far as it is proven.
- **Grammar freeze** under the 1.6 stability RFC: after 2.0, the syntax changes only additively.
- **V3 by default for release builds (#50).** The one planned breaking change in the language: release builds require every obligation to be proven, with an explicit, visible opt-out per project or per function, a migration guide and tooling.
- **Incremental builds at scale (#231),** so that V3 by default stays fast on large projects. Module-by-module check and prove and per-file translation units (RFC 0015 phases 1 to 3) shipped in 1.6.
- **Native parallel agentic development (#232)** with agentvfs and grite: many agents working on one project at once, with forks, task claims, shared caches and the spec gate enforced by policy.

2.0 ships when all of this is done. Live status is on the [milestones](https://github.com/fastc-lang/fastC/milestones) and in [docs/roadmap.md](docs/roadmap.md). The guarantees and known limitations of the current release are in [THREAT_MODEL.md](THREAT_MODEL.md); what each kind of proof establishes, and its status, is summarised in [What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/).

## How decisions are made

- **Bugs, documentation, tooling and anything not visible in the language:** a pull request with review.
- **Language changes (syntax, semantics, prelude API, CLI or JSON contracts, defaults):** an RFC. See [docs/rfcs/](docs/rfcs/). An RFC states the problem, the design, how it upholds the principles above, its compatibility impact under [VERSIONING.md](VERSIONING.md), and its alternatives. RFCs are discussed in public, and accepted or declined by the maintainers with written reasons.
- **Soundness issues** are reported privately (see [SECURITY.md](SECURITY.md)) and fixed in the next minor.
- **This document** changes only through an RFC.

fastC is maintained by the [fastc-lang](https://github.com/fastc-lang) organisation and released under the MIT licence.
