# Direction

This document says what fastC is for, what it will not become, the principles that settle design arguments, where the language is going, and how decisions are made. It is the reference for every design discussion and RFC. Changing it requires an RFC.

## What fastC is

**fastC is a systems language for verifiable AI-generated software.**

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
- **Not a theorem prover.** No dependent types and no user-written proof scripts. Verification is automatic, or it falls back to runtime checks. Projects that need machine-checked proofs of arbitrary mathematics should use Lean, F* or Dafny, or Anthropic's Rattle.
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

**1.x: verification arrives, additively.** Each minor adds verification capability without breaking 1.x programs:

- `fastc prove` with stable obligation IDs, bit-precise integer reasoning, counterexamples and repair suggestions checked by Z3
- verification levels: V1 runtime, V2 static plus runtime (the default), V3 opt-in: every contract, assertion, invariant, refinement and call-site obligation proven or the build fails (overflow, bounds, division and shift checks may still stay; requiring them too, so V3 means no runtime trap, is planned in RFC 0014)
- path-sensitive verification of branching code
- refinement types (`type Port = u16 where self > 0`), loop invariants and ghost code
- specification files with many interchangeable implementations, and detection of specification weakening in review
- incremental proof caching, an agent skill, and a public benchmark of cost per verified function

**2.0: verification by default.** The one planned breaking change: release builds require every obligation to be proven (V3), with an explicit, visible opt-out per project or per function. 2.0 ships when the 1.x features make that practical for ordinary code, with a migration guide and tooling, per [VERSIONING.md](VERSIONING.md).

**Research, with no commitment:** a persistent compiler service, specification-preserving search for faster implementations, independently checkable proof certificates, capability effect tracking (`@forbid(net)`), and the use of fastC as a reinforcement-learning environment.

Live status is on the [milestones](https://github.com/fastc-lang/fastC/milestones). The guarantees and known limitations of the current release are in [THREAT_MODEL.md](THREAT_MODEL.md); what each kind of proof establishes, and its status, is summarised in [What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/).

## How decisions are made

- **Bugs, documentation, tooling and anything not visible in the language:** a pull request with review.
- **Language changes (syntax, semantics, prelude API, CLI or JSON contracts, defaults):** an RFC. See [docs/rfcs/](docs/rfcs/). An RFC states the problem, the design, how it upholds the principles above, its compatibility impact under [VERSIONING.md](VERSIONING.md), and its alternatives. RFCs are discussed in public, and accepted or declined by the maintainers with written reasons.
- **Soundness issues** are reported privately (see [SECURITY.md](SECURITY.md)) and fixed in the next minor.
- **This document** changes only through an RFC.

fastC is maintained by the [fastc-lang](https://github.com/fastc-lang) organisation and released under the MIT licence.
