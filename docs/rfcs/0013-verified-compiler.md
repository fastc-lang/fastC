# RFC: A verified fastC compiler

- Author(s): fastC core team
- Discussion: [#234](https://github.com/fastc-lang/fastC/issues/234); related [#34](https://github.com/fastc-lang/fastC/issues/34) (proof certificates), [#104](https://github.com/fastc-lang/fastC/issues/104) (Frama-C), [#187](https://github.com/fastc-lang/fastC/issues/187) (VIR reference evaluator), [#233](https://github.com/fastc-lang/fastC/issues/233) (self-hosting)
- Status: draft. The backend and proof-assistant choices below are superseded by the **Decision** section (2026-12-21): Pancake and the CakeML backend, in HOL4.

(Numbering: 0010 is token-efficient bodies (#139) and 0011 is sum types; 0012 is left for bounded quantifiers, which are in flight. Renumber at merge if that changes.)

## Decision (project owner, 2026-12-21): Pancake and CakeML in HOL4, not CompCert

The project owner chose **option A** of the alternatives research on #234. The verified compiler reaches machine code through **Pancake and the CakeML backend, proven in HOL4**. CompCert is set aside. This changes the proof assistant (§2), the target (§6) and the end-to-end theorem (Theorem 4). The rest of the design (§1, §3, §4, §5, §7) carries over with the substitutions below.

**Why.**

- **Licence.** CompCert's compiler passes are under the INRIA non-commercial licence, and commercial use needs a paid AbsInt licence. Every CompCert derivative inherits that licence: CompCertO, CompCertM, Vélus, CompCert4Lean and Certora/clean. The project rule is no paid licences. The CakeML backend and Pancake are BSD-3.
- **Machine code on four ISAs.** Pancake's top-level theorem (`pan_to_target_compile_semantics`, proven with no `cheat`) composes with the CakeML backend down to machine-code bytes for x86-64, AArch64, RISC-V64 and ARMv7 (and MIPS). The instruction encoder is verified, so the trusted base is smaller than with CompCert, which stops at assembly. Dafny → CakeML (CPP 2026) is a precedent for a verified VC generator composed with a verified compiler down to machine code.
- **Certificates get easier.** HOL4 is LCF-style, and `cake_lpr` [14] is an LRAT checker already verified to machine code. The §5 bit-blast-then-LRAT design carries over, without building a Rocq LRAT checker.

**What replaces what.**

| This RFC (as first written) | Now |
|---|---|
| Rocq (§2) | HOL4. `formal/` (Rocq) is kept as the **reference semantics** and as the source for the HOL4 port (`formal-hol4/`). The differential test against `vir::eval` carries over to the HOL4 version, and stays for the Rocq one. |
| Core → CompCert Clight (§4, §6), Theorem 3 | Core → Pancake. Theorem 3 becomes correctness of Core → Pancake against Pancake's semantics. |
| Theorem 4 via `transf_clight_program_correct` | Theorem 4 via composition with Pancake's top-level theorem, down to machine code on x86-64, AArch64, RISC-V64 and ARMv7, with no paid licence |
| SMT certificates checked in Rocq (§5) | Certificates checked in HOL4, and SAT proofs by `cake_lpr` |
| `fastc-verified` extracted to OCaml (§7) | A HOL4/CakeML-produced checker and compiler. The compiler binary itself can be verified through CakeML's bootstrap, which removes extraction from the trusted base. |
| Trusted base (§8): CompCert's assembler and linker | CakeML's: the ISA models, the FFI and its oracle, the loader and the OS |

**Known gaps in Pancake that the plan fills:**

- no division or remainder: a proven division routine is needed;
- no 16-bit loads;
- locals are not addressable;
- the FFI passes byte arrays.

**Plan (replaces the stages of §9 from 1b on):**

- **M0:** fastC emits Pancake for the integer core, so gcc and clang leave the trusted base for that fragment. This step is tested, not proven.
- **M1:** VIR semantics in HOL4, ported from `formal/`. Gate: zero disagreements in the differential test. *Done:* `formal-hol4/` has the whole Rocq development (integer model, syntax, semantics, type safety, evaluator and its soundness), with no `cheat`, and its evaluator agrees with `vir::eval` on every run of the generator's programs (tracking table below).
- **M2:** prove Core → Pancake, with the division routine, and compose: the first end-to-end theorem to machine code, for the verified core. *In progress:* the unsigned and signed division routines are proven in Pancake's semantics; the translation of expressions (pure ones, and checked signed arithmetic with its trap) and of statements (assignment, `if`, `while` in VIR's loop form, `break`, `continue`, `return`) is proven by a forward simulation from VIR's big-step semantics to Pancake's, the trap path included, and so are the function prologue and calls between compiled functions, recursion included (by induction on VIR's derivation; VIR's call semantics was made deterministic for it) (tracking table below). Not yet: contract checks, the remaining operators, the entry point, and the composition with Pancake's theorem.
- **M3:** verifier soundness, with SMT answers checked by certificate.
- **M4:** memory: slices, structs and references, plus the Pancake gaps.
- **M5:** the verified front end. A verified parser in HOL4 replaces MenhirLib: CakeML's own parser is proven against its grammar, and is a model.

Stage 1 as delivered here (the Rocq semantics of VIR, evaluator soundness, the differential test, CI) is unaffected and stays. The effort ranges of §9 are of the same order; the research on #234 estimated 5 to 9 months to the first machine-code theorem for the verified core. *Revised (2026-12-25, after the proof of calls):* about 1.5 to 3 months of focused proof work remain to a first machine-code theorem for the core: the function prologue and calls are done (they took far less than the 2 to 3 weeks estimated below, once VIR's call rule was restricted); what remains is unchanged: contract checks (1 to 2 weeks), the remaining operators (1 to 2 weeks; `/` and `%` need pair-shaped temporaries, which the expression invariant does not cover yet), the whole-program level (1 to 2 weeks), the check that the Rust lowering emits the HOL4 translation (M2c), and the composition with `pan_to_target_compile_semantics` (2 to 4 weeks, still the riskiest). *Earlier (2026-12-25, after the statement simulation):* about 2 to 4 months of focused proof work remain to a first machine-code theorem for the core, with the front end and the Rust-to-HOL4 transcription trusted until M2c: the function prologue and calls (about 2 to 3 weeks, after the VIR semantics change below), contract checks through the FFI with memory (1 to 2 weeks), the remaining operators through the proven routines (1 to 2 weeks), the whole-program level (`main`, the code table, exit; 1 to 2 weeks), and the composition with `pan_to_target_compile_semantics` (2 to 4 weeks, the riskiest: a build of CakeML's backend proofs, and its hypotheses on the program and the FFI oracle).

**Sections marked *Superseded*** below are kept for the record of the reasoning; read them with this table.

## Summary

fastC will have a machine-checked theorem. For every program the verified compiler accepts, every behaviour of the emitted code is a behaviour that the formal semantics of fastC allows for the source, and no proven obligation can fail at run time. Composed with CompCert's correctness theorem, the same statement holds for the machine code.

This RFC fixes:

- the theorem statements;
- the proof assistant: **Rocq**;
- the architecture: which passes are proven once and which are checked per compilation by a verified checker;
- how SMT answers stop being trusted;
- the parser, the C target (CompCert Clight), and how the Rust compiler relates to the verified one;
- what stays trusted;
- a staged plan with honest effort estimates.

This is a CompCert-scale effort. Stage 1 starts in this RFC's pull request:

- a formal semantics of VIR in Rocq;
- a proof that an executable evaluator extracted from it is sound for that semantics;
- a differential test against `fastc::vir::eval`;
- a CI job that checks the proofs.

Nothing about the compiler's output is proven yet.

## Motivation

`THREAT_MODEL.md` puts the whole compiler in the trusted computing base: "Parsing, checking, lowering and C emission are unverified. A compiler bug can break any guarantee." [The soundness record](../soundness-record.md) shows what that costs:

- 31 bugs broke or could have broken a guarantee;
- 8 were false "proven" verdicts, in the SMT encoding, VC generation, call-site obligations and the syntactic tier;
- 10 were undefined behaviour or a missing check in safe code, 9 of them in lowering to C.

Testing found them: review, the differential harness, the adversarial corpus and fault injection. Testing cannot show there are none left. fastC's promise is "Verify independently", and the strongest form of that promise is a proof that covers the verifier and the compiler too. The project owner's goal for 2.0 is exactly that: "we want a fully verified compiler. That is the achievement for us."

There is a structural problem to fix on the way. **VIR, the IR the verifier reasons about, is not the IR the C is generated from.** The C backend lowers the typed AST directly (`lower/`, `emit/`), and VIR is built separately, refusing whatever it can't model ([docs/vir.md](../vir.md): "The C backend never sees it"). The verifier never sees the code where 9 of the 10 U-kind bugs were, and known hole 2 in THREAT_MODEL ("Lowering still infers its own C types") is this gap. A verified compiler needs one semantics that both the verifier and the code generator are proven against.

## Design

### 1. Theorem statements

**Notation.**

- `text` is a source file (and its modules).
- `ℓ` is a verification level, V0 to V3.
- `W ∈ {32, 64}` is the width of `usize` on the target.
- `Core` is the core language defined below (§3).
- `parse`, `elab` are the verified front end: lexing and parsing to an AST, then resolution, typechecking, monomorphisation and lowering to Core.
- `fastcv` is the verified compiler. On success it returns a Clight program `C` and a discharge report `R`.

**Behaviours.** We use CompCert's notion: a finite trace of I/O events (calls to external functions with their arguments and results) followed by one of:

- termination with an exit code;
- divergence (`Diverges`, or an infinite trace, `Reacts`);
- going wrong (undefined behaviour, a stuck state).

fastC adds one kind of termination, *halting*. A trap or a contract failure calls `fc_trap`, an external call that ends the program, and its event records the kind (safety check, contract) and the site. `Beh_W(P)` is the set of behaviours of a Core program `P` in the **V1 semantics**, where every check is executed. Removing checks is the compiler's business, never the semantics'.

**Theorem 1 (verified front end).** If `parse(text) = OK ast` then `ast` is the parse tree the grammar assigns to `text`, and the grammar is unambiguous. If `elab(ast) = OK P` then `P` is well typed, and a well-typed Core program never goes wrong:

```text
∀ W, ∀ b ∈ Beh_W(P), b is not "goes wrong"
```

**Theorem 2 (verifier soundness).** For every obligation `o` in `R` whose status is `proven`:

```text
∀ W, ∀ b ∈ Beh_W(P), b does not halt at site(o)
```

For an `@ensures`, `@assert`, invariant or refinement obligation, "halt at the site" is that clause's contract failure. For a safety check it is the check's trap. For a call-site obligation it is the callee's entry check for that clause. Partial correctness holds, as today: a diverging or earlier-halting behaviour is allowed.

**Theorem 3 (compiler correctness, to Clight).** *(Superseded: to Pancake; see the Decision.)*  If `fastcv(text, ℓ) = OK (C, R)` then, for both widths,

```text
∀ b ∈ Clight.Beh_W(C), ∃ b' ∈ Beh_W(P), b ≈ b'
```

Here `≈` is equality of traces and results, with a halt mapped to its `fc_trap` event. `C` has the checks of level `ℓ` removed: those `R` proves (V2, V3) and all contract checks (V0). Theorem 2 is what makes this hold at V2 and V3. A removed check would never have fired in `Beh_W(P)`, so removing it adds no behaviour. Because `Beh_W(P)` has no going-wrong behaviour (Theorem 1), neither does `C`. The emitted program is free of undefined behaviour, which is exactly the hypothesis CompCert needs.

At V0 the theorem is weaker by design: contract checks are not emitted, so `Beh` is the V1 semantics with contract halts removed. The RFC keeps V0 in scope only to state this honestly.

**Theorem 4 (end to end, with CompCert).** *(Superseded: by composition with Pancake's top-level theorem; see the Decision.)*  If, in addition, CompCert's `transf_clight_program C = OK asm`, then

```text
∀ b ∈ Asm.Beh(asm), ∃ b' ∈ Beh_W(P), b ≈ b'
```

for the target's `W`. This follows from Theorem 3 and CompCert's `transf_clight_program_correct` (a backward simulation, valid because `C` is safe).

Together, Theorems 1 to 4 give the issue's goal: the binary does only what the source semantics allows, and a proven obligation holds at run time.

Theorem 1 is how fastC's semantics gets its meaning. The formal definition of fastC *is* the grammar, `elab` and the Core semantics. This is CompCert's position too: CompCert's theorem starts from its C abstract syntax, and its own preprocessor, lexer and elaborator are unverified. We go one step further and verify the parser and elaboration, and leave the specification itself as the trusted part (§8).

### 2. Proof assistant: Rocq

*Superseded by the Decision above (HOL4). The comparison is kept for the record; its CompCert licence row is the reason for the switch.*


We compared Rocq (formerly Coq) and Lean 4 on what the theorem needs. The state of the art below was checked in December 2026.

| Need | Rocq | Lean 4 |
|---|---|---|
| **The C semantics and CompCert's theorem** (Theorem 4) | CompCert's own Clight semantics, memory model and integer library. `Clight.v`, `Cop.v`, `Ctypes.v`, `Csem.v`, `lib/Integers.v` and `common/` (including `Memory.v`) are dual-licensed INRIA non-commercial / **LGPL 2.1+** (CompCert `LICENSE`). Composition with `transf_clight_program_correct` is a lemma in one logic, as in Vélus [1]. | Only unofficial 2026 transcriptions of Clight: Certora/clean (non-commercial terms), CertiLean (hand transcription, trusted), and CompCert4Lean [2], an LLM-agent port of CompCert 3.17 to Lean with no stated licence. Composing with CompCert's Rocq theorem would cross logics, so "our Lean Clight equals CompCert's Rocq Clight" becomes a trusted, hand-checked claim. |
| **Verified parser** | Menhir's Coq back-end and MenhirLib: an LR(1) automaton validated a posteriori, proven sound and complete, used in CompCert since 2012 [3]. | cedar-policy/lean-parser-generator (October 2026, the same validation design, few users) and yuzu (December 2026). Promising but young. |
| **SMT certificates for `QF_BV`** | Weaker. SMTCoq [4] checks BV proofs, but only from CVC4 and veriT, and has no Rocq 9 release. CoqQFBV [5], a verified bit-blaster, has been dormant since 2023. We have to build the path (§5). | Stronger. `bv_decide` (in core since v4.12) bit-blasts, runs CaDiCaL and checks the LRAT certificate with a verified checker [6]. It trusts the Lean compiler through `Lean.ofReduceBool`. lean-smt [7] reconstructs cvc5 proofs, with BV still "experimental". cvc5's CPC proofs [8] have Lean checkers (Logos, Kairos). |
| Proof automation, tooling, build speed | Good (`lia`, `nia`, ssreflect, CoqHammer), and slower to write | Better (`omega`, `grind`, `bv_decide`, fast elaboration, better editor tooling) |
| Running the verified compiler | Extraction to OCaml, as CompCert does. Standard extraction is trusted. MetaRocq's verified extraction [9] and CertiRocq (Gallina to Clight) can shrink that. | Lean compiles itself to C. Its compiler and runtime are trusted. |

**Decision: Rocq.** The deciding factor is Theorem 4. The issue requires the theorem to reach machine code through CompCert, and the only way to do that without a trusted semantic gap is to state Theorem 3 against CompCert's own Clight semantics, in CompCert's logic. That semantics is also the one artefact we must not transcribe by hand: a subtle mismatch would silently void the end-to-end claim. The BV-certificate gap on the Rocq side is real, but it is bounded engineering: a bit-blaster and an LRAT checker, both with published designs (§5). Lean's advantage there does not remove its semantic gap, which cannot be closed without porting CompCert.

The cost of this choice, stated plainly:

- proofs take longer to write than in Lean;
- the verified compiler is OCaml extracted from Rocq, a second toolchain next to Rust;
- the SMT certificate path has to be built;
- CompCert supports Rocq only up to 9.2 today (CompCert 3.18, August 2026), so we pin 9.2.x and move when CompCert does;
- CompCert's compiler passes are non-commercial. Theorems 1 to 3 use only LGPL files, but **Theorem 4 needs the CompCert compiler, which commercial users must license from AbsInt.** The fast unverified path (gcc, clang, MSVC) stays, clearly labelled.

**Revisit at the stage 2 gate** if an officially maintained and licensed Lean port of Clight and CompCert's backend proof appears.

### 3. Core, and how it relates to VIR

Today VIR is a *verification abstraction*:

- it leaves values open (call results, element reads, `opt` payloads);
- it havocs loop variables;
- it refuses whatever it can't model.

That makes it the right shape for VCs and the wrong shape for code generation. We introduce **Core**, VIR completed into an executable IR that covers the whole safe language:

- the integer model and control flow of VIR, unchanged;
- memory through CompCert's memory model: slices as (pointer, length), arrays, structs, references;
- `opt` / `res` and sum types with payloads (RFC 0011);
- the runtime and prelude as external functions with contracts.

The Rust compiler is restructured so that the **C backend lowers Core, not the AST** (stage 1b). This is worthwhile without any proof: it removes the "lowering re-infers types" hole and the class of U bugs where the two lowerings disagree.

VIR then becomes what it should be: the VC generator's view of Core. The proof that relates them is an over-approximation: every Core behaviour of a function is a VIR behaviour of its abstraction. `formal/theories/Semantics.v` already gives VIR a relational semantics with exactly those open choices, for that purpose.

### 4. Architecture: proven once, or checked per compilation

*The split carries over; the Clight and CompCert rows are superseded by Core → Pancake → CakeML backend (Decision).*

| Pass | Today (Rust) | Verified compiler |
|---|---|---|
| Lexing, parsing | hand-written | **Proven once:** a Menhir grammar with the Coq back-end; the validated LR(1) automaton is sound and complete [3]. The lexer is a small hand-written Rocq function, proven against a regular specification (Verbatim-style [10]) or, at first, trusted as CompCert's is. |
| Resolve, desugar, typecheck, monomorphise, lower to Core (`elab`) | `resolve`, `typecheck`, `mono`, `vir/lower.rs` | **Proven once:** reimplemented in Rocq, with Core type safety (progress and preservation) proven. The ownership and escape analyses (RFC 0007, 0008) are **checked per compilation**: Rust emits the move/borrow facts and a verified checker validates them. Proving the inference itself is research-grade and unnecessary. |
| Core to VIR abstraction | `vir/lower.rs` | **Proven once:** simulation (§3) |
| VC generation (wp) | `vir/vc.rs` | **Proven once:** `wp` soundness against the VIR semantics |
| Syntactic tier | `discharge` | **Proven once** (it is small) |
| Interval tier | `vir/interval.rs` | **Checked per compilation:** Rust emits the interval invariant at each program point; a verified checker confirms it is a post-fixpoint that implies the goal. Checking an abstract-interpretation result is far simpler than verifying the analyser. |
| SMT tier | Z3 | **Checked per compilation:** a certificate (§5) |
| Check removal, Core to Clight | `lower/`, `emit/` | **Proven once:** a Rocq pass to a Clight AST. Overflow checks become plain C comparisons (CompCert has no `__builtin_*_overflow`, which the current emitter uses), and `fc_trap` is an external call. |
| Clight to machine code | the C compiler | **CompCert**, called in-process on the Clight AST, as Vélus does [1]. No printing and re-parsing. The C-text path (Clight printed for gcc or clang) stays as the fast path, labelled **unverified**. |

**Translation validation vs proof.** CompCert validates some passes per compilation, such as register allocation (Tristan and Leroy [11]). We prove once wherever the pass is ours and deterministic: the backend, `wp`, elaboration. We validate where the work is search: interval fixpoints, SMT, ownership inference. In those cases checking an answer is much easier than proving the search.

### 5. The verifier's soundness, and SMT trust

*The design carries over; the checker is in HOL4, and `cake_lpr` checks the SAT proofs (Decision).*

Theorem 2 rests on `wp` soundness, which is proven once, and on a checked certificate for each obligation's validity:

- **Syntactic tier:** the check is the proof.
- **Interval tier:** the invariant map is the certificate.
- **SMT tier**, which can't fall back on either. The research picture (December 2026):
  - **Z3's proofs are not fine-grained enough to check for bitvectors.** Reconstruction of Z3 BV proofs in HOL4 and Isabelle [12] fails or times out on most problems. Z3's newer proof logs (4.12+) give no bit-blasting justification. **Not used.**
  - **cvc5's CPC proofs** cover bit-vectors (a `bv_bitblast_step` rule plus RUP/LRAT steps for the SAT part) and are checked by Ethos (C++, unverified) or the Lean checkers Logos and Kairos [8]. Alethe from cvc5 has no BV. Carcara [13] checks Alethe BV bit-blasting rules, but is not itself verified. These fit Lean, not Rocq.
  - **SMTCoq** [4] reconstructs BV proofs in Rocq, but only from CVC4 and veriT, and has no Rocq 9 release.
  - **CoqQFBV** [5] is a Rocq-verified bit-blaster for full `QF_BV`, with the SAT answer checked as a certificate. It shows the design works at scale. Its code has been dormant since 2023.
  - **cake_lpr** [14] is an LRAT/LPR checker verified down to machine code (HOL4 and CakeML), a usable standalone binary.

**Decision.** In the verified compiler, an SMT obligation is proven by **bit-blasting the VC inside Rocq with a verified bit-blaster, running any SAT solver that emits LRAT (CaDiCaL), and checking the LRAT proof with a verified checker in Rocq.** The checker is extracted with the compiler; Cruz-Filipe et al. [15] give a design. Neither the SMT solver nor the SAT solver is trusted. Z3 stays the everyday solver: it decides `sat` / `unsat` fast and finds counterexamples, which need no certificate because a counterexample can be checked by running it.

The VCs use a small fragment of `QF_BV`: add, sub, mul, the four divisions and remainders, shifts, bitwise operators, comparisons, extract and extend. So the bit-blaster covers exactly that fragment, not all of SMT-LIB. As a second, independent check, `cake_lpr` can replay the same LRAT file.

**Risk: bit-blasting 64-bit multiplication and division gives large CNFs.** An obligation whose certificate is not produced within budget is reported as `proven (solver-trusted)`. In the verified build it keeps its runtime check, never silently.

This is #34's goal (V4 certificates), reached with a different checker. The AnTT spike in #34 remains a research question, but it cannot feed Theorem 2: its checker is not in Rocq's logic.

### 6. The C subset: CompCert Clight

*Superseded: the verified path targets Pancake, not Clight. The C path stays as the unverified fast path.*


The verified backend emits a Clight AST: CompCert's C subset with side-effect-free expressions, which is also what VST reasons about. In practice that means:

- every integer operation at its type's width, with explicit casts, as today since #149;
- checks as `if (cond) fc_trap(kind, site);` with conditions in plain C arithmetic;
- no `__builtin_*_overflow`, no statement expressions, no variadic calls except to declared external functions;
- structs passed by value as CompCert supports them;
- the runtime (`fastc_runtime.h`) as external functions whose behaviour is their contract.

Clight semantics in CompCert is parameterised by the target (`Archi.ptr64`), which matches VIR's two widths of `usize`.

### 7. The Rust implementation and the verified compiler

*Carries over, with the verified compiler produced from HOL4/CakeML rather than extracted from Rocq (Decision).*

The verified compiler is a separate executable, `fastc-verified`, written in Rocq and extracted to OCaml, as CompCert is. `fastc build --verified` (stage 2 onward) runs the Rust front end for diagnostics and as an **untrusted certificate producer**: Z3 runs, SAT/LRAT proofs, interval maps and move facts. It then hands the source and the certificates to `fastc-verified`, whose output is the only one the theorem covers.

We considered and rejected the alternatives:

- **Rust validated by a proven checker** (Rust emits C plus Core; a checker confirms `C = compile(Core)`). Once the backend is proven in Rocq, running it costs less than validating Rust's output. Rust's own C stays the fast, unverified path, and the two are differential-tested on every generated program; a mismatch is a Rust bug.
- **Verified extraction to Rust.** No mature tool exists. OCaml extraction is the established path, and MetaRocq's verified extraction [9] can remove it from the trusted base later.

**Self-hosting (#233).** The verified compiler is the reference. The self-hosted compiler is differential-tested against it, as the Rust compiler is. The two do not converge. Verifying a compiler written in fastC would mean proofs about a 90K-line fastC program, and fastC is deliberately "not a theorem prover" ([DIRECTION.md](../../DIRECTION.md)). What the verified compiler gives #233 is verified *compilation* of the self-hosted compiler, not a verified self-hosted compiler.

**Frama-C (#104)** is complementary: an independent check of today's C, available now, at a fraction of the cost. It is not on the path to the theorem.

### 8. Trusted base

*Partly superseded: replace CompCert's trusted base, Rocq and OCaml extraction with the HOL4 kernel and CakeML's trusted base (see the Decision).*


When stage 3 is done, the trusted base is:

| Trusted | Why it cannot be removed |
|---|---|
| The Rocq kernel (rechecked by `rocqchk`) | The proofs are only as sound as their checker |
| The specification: the grammar, Core's semantics and the meaning of `elab` | It *defines* fastC. Review it as one reviews CompCert's C semantics. It is kept small and readable, and differential-tested against the Rust compiler. |
| Extraction and the OCaml compiler and runtime | Until MetaRocq's verified extraction [9] is adopted |
| CompCert's trusted base, for Theorem 4 | Its assembler and linker, the semantics of its external functions (`Events.v`), and that the stack does not overflow |
| The runtime (`fastc_runtime.h`) and the prelude's C, and every external function | Each is assumed to meet its contract. The prelude's fastC code can be compiled by the verified compiler. Its C runtime can be proven with VST later, which is not costed in this RFC. |
| The OS and hardware | |

Not trusted: the Rust compiler, Z3, cvc5, the SAT solver, the C compilers of the fast path (they are outside the theorem), and the proof and build caches (the verified build re-checks certificates).

### 9. Staging and effort

*Partly superseded: stages 1b to 3 are replaced by M0 to M5 in the Decision. Stage 1 and the risks are unchanged, except that risk 4 (CompCert's licence and Rocq lag) no longer applies.*


CompCert's own accounting is about 100k lines of Rocq and about 6 person-years (Leroy, ERTS 2016/2018). CakeML's first version was described as "under 5 person-years". fastC's backend is much smaller than CompCert's: one pass to Clight, where CompCert has 20 to assembly. Its front end and verifier are larger: contracts, refinements, ownership, intervals and certificates. **Our estimate for the whole of §1, for the whole language, is 4 to 7 person-years of proof engineering.**

AI agents writing Rocq may compress calendar time. CompCert4Lean [2] shows agents can port a verified compiler. We do not count on it. Keeping proofs up to date while the language changes is the larger, unglamorous cost.

| Stage | Content | Effort (person-months) | Risk |
|---|---|---|---|
| **1** (this PR) | Semantics of VIR in Rocq; type safety of expressions; extracted evaluator proven sound for the semantics, differential-tested against `vir::eval`; CI; this RFC | done (about 1) | low |
| **1a** | VIR completeness: the forms in flight (sum types and `match`, RFC 0011; bounded quantifiers; anything body shorthand lowers to) added to `Syntax.v` / `Semantics.v` as they land; `wp` soundness for the loop-free fragment, then loops (invariant rule) | 2 to 4 | low |
| **1b** | Core in Rust: the C backend lowers Core instead of the AST (no proofs) | 3 to 5 | medium: a large refactor of `lower/` |
| **2a** | Verified backend for the integer and control-flow fragment: Core to Clight in Rocq, check removal, composition with CompCert (Theorems 3 and 4 for that fragment, with a trusted front end) | 4 to 8 | medium |
| **2b** | Certificates: interval-map checker, verified bit-blaster for the VC fragment, LRAT checker; Theorem 2 for that fragment | 6 to 10 | **high**: bit-blasting performance on 64-bit multiplication and division |
| **2c** | Memory: slices, arrays, structs and references on CompCert's memory model | 6 to 12 | high |
| **3a** | Parser: Menhir grammar and MenhirLib, after the 2.0 grammar freeze | 1 to 3 | low, once the grammar is frozen; high before |
| **3b** | `elab` and Core type safety; checked ownership and escape facts | 10 to 18 | **high**: the largest and least charted part |
| **3c** | End-to-end theorem for the whole language; trusted base final; `fastc build --verified` | 3 to 6 | medium |
| total | | **about 35 to 65 person-months**, plus stage 1 | |

**What is credible before 2.0.** The issue's staging (stage 1 in 1.7, stage 2 in 1.8, the end-to-end theorem before 2.0) is not credible for the whole language without a dedicated team of several proof engineers for two years or more. **The fastest credible path to a real theorem** is a *verified core*:

1. Stages 1a, 1b and 2a first. They give Theorems 3 and 4 for programs within the integer and control-flow fragment, which covers what VIR models today, with the front end trusted and named as such.
2. Then 2b, which closes the verifier for that fragment.
3. Then grow the fragment: 2c, then 3.

Each step ships a theorem with an explicit hypothesis list, never a claim larger than what is checked in.

**Risks, in order.**

1. Language churn before the 2.0 freeze: every new VIR or Core form needs semantics and proofs. Mitigations: Core stays small, and new surface syntax desugars to existing forms.
2. SAT certificate performance for 64-bit nonlinear obligations.
3. Ownership and escape analyses resisting a checkable certificate format.
4. CompCert's licence for commercial users, and its lag behind Rocq releases.
5. The prelude and runtime staying trusted for a long time.
6. People: Rocq proof engineering is a scarce skill.

### 10. What this PR does

- `formal/` with the pinned toolchain (Rocq 9.2.1, `rocq-stdlib` 9.2.0, OCaml 4.14.2; see `formal/README.md`) and a CI workflow (`.github/workflows/formal.yml`). The workflow checks every proof, fails on any axiom or unfinished proof, extracts the evaluator and runs the differential test. The toolchain is cached by version.
- `fastc::vir::sexp`: VIR as S-expressions for the formal driver.
- `fastc::vir::eval` now binds `result` to the returned value when that value is unknown, as the formal semantics does; it used to leave `result` unbound. Before, an `@ensures` like `result < 10 / d` with an unknown result and `d = 0` was "unknown". Now it is the trap the C would hit. No outcome that was decided before changes.

The first run of the differential test passed: 23,759 runs over 200 generated programs, 18,484 decided by both evaluators, 0 disagreements. A planted fault in the extracted evaluator (truncating division replaced by remainder) produced 23 disagreements in 60 programs.

### Tracking table

Every theorem stage 1 proves, and every known gap. **There is no `Admitted`, `admit`, axiom or parameter in `formal/`**, and `make -C formal check` enforces it. The rows marked M1 and later are HOL4 (`formal-hol4/`), where **there is no `cheat`**, and `formal-hol4/check.sh` enforces it: a theorem is "proven" only if it builds and its tags name no oracle and no axiom. A gap is a statement not yet made, never a statement assumed.

| Item | Where | Status |
|---|---|---|
| Integer model: every wrapped value is in range; wrapping an in-range value is the identity; every successful operation (`+ - * / %`, wrapping `+ - *`, negation, shifts, bitwise) gives a value in range, at `W = 32` and `W = 64` | `Ints.v`: `wrap_in_range`, `wrap_id`, `fit_in_range`, `arith_in_range`, `wrapping_in_range`, `neg_in_range`, `bit_in_range`, `bitnot_in_range`, `shiftr_in_range` | proven |
| Expression type safety: a well-typed expression traps or yields a value of its type, never stuck | `TypeSafety.v`: `eval_type_safe`, `cond_type_safe` | proven |
| Executable evaluator sound for the semantics: expressions; statements, blocks, loops and calls; whole runs | `ExecSound.v`: `xeval_sound`, `sound_all`, `xrun_sound` | proven |
| The extracted evaluator agrees with `fastc::vir::eval` | `formal_evaluator_agrees_with_vir_eval` | tested (differential), not proven: the Rust is not formalised |
| Statement-level type safety (well-typed VIR bodies never get stuck) | | not yet stated (1a) |
| `wp` / VC soundness, including the loop invariant rule, havoc, ghost code, the right side of `&&` / `\|\|`, callee `@ensures` assumptions | `vir/vc.rs` | not yet stated (1a) |
| The two-world `usize` encoding (a proof at both widths) | `discharge/bv.rs` | the semantics is parameterised by `W`, and every theorem above holds for both; the SMT encoding is not formalised (2b) |
| Interval tier | `vir/interval.rs` | not yet (2b, as a certificate checker) |
| SMT encoding and certificates | `discharge/bv.rs` | not yet (2b) |
| `opt` / `res` modelled by variant, slices by length | | not in the formal syntax: in VIR they are already `bool` / `usize` variables, so they are covered as such; their link to the real values is Core's job (2c) |
| VIR forms in flight: sum types and `match` (RFC 0011), bounded quantifiers, any new form body shorthand lowers to | | to be added when they reach VIR (1a); body shorthand is expected to desugar before VIR |
| Slice elements and bounded quantifiers (RFC 0012: `Ty::Elems`, `Select`, `Store`, `Quant`) | `vir/mod.rs`, `vir/sexp.rs` | in VIR, not yet in the formal syntax (1a): the export outlines a function that uses them, and its callers, and the differential test doesn't run those (`formal/README.md`) |
| Core, Clight backend, CompCert composition, parser, `elab` | | not started (stages 1b to 3); the Clight and CompCert rows are superseded by the Pancake rows below |
| **M1.** VIR's integer model in HOL4: the same closure theorems as `Ints.v` | `formal-hol4/virIntsScript.sml`: `wrap_in_range`, `wrap_id`, `fit_in_range`, `arith_in_range`, `wrapping_in_range`, `neg_in_range`, `bitnot_in_range`, `shiftr_in_range`, `bit_in_range` | proven (#260) |
| **M1.** VIR's syntax and big-step semantics in HOL4 (expressions, statements, loops, calls, contracts, `run`) | `virSyntaxScript.sml`, `virSemanticsScript.sml` | defined, by transcription of `Syntax.v` and `Semantics.v`; the correspondence is reviewed, not proven (two logics; `formal-hol4/README.md` lists every representation difference) |
| **M1.** Expression type safety in HOL4 | `virTypeSafetyScript.sml`: `eval_type_safe`, `cond_type_safe` | proven |
| **M1.** The HOL4 evaluator is sound for the HOL4 semantics: expressions; statements, blocks, loops and calls; whole runs | `virExecSoundScript.sml`: `xeval_sound`, `sound_all` (from `stmt_step`, `block_step`, `loop_step`, `call_step`), `xrun_sound` | proven |
| **M1.** No theorem of `formal-hol4/` rests on a `cheat` or an axiom | `formal-hol4/check.sh`, `check_tags.sml` | checked by CI (`formal-hol4` workflow) |
| **M1.** The HOL4 evaluator agrees with `fastc::vir::eval` on the soundness generator's programs (the corpus of the Rocq test) | `hol4_evaluator_agrees_with_vir_eval`; each answer is an `EVAL` theorem, no extraction | tested (differential): 18,787 runs over 200 programs, 15,023 decided by both evaluators, 0 disagreements; not proven, the Rust is not formalised |
| **M2a.** The unsigned 64-bit division routine `fc_udivmod` is correct in Pancake's semantics: for every `n` and nonzero `d` its body returns `<n // d, word_mod n d>`, in exactly 64 clock ticks, changing only locals | `formal-hol4/pancake/fc_udivmodScript.sml`: `udivmod_body_correct` (from `udivmod_step_correct`, `udivmod_loop_eval`, `udivmod_while_correct`) | proven |
| **M2a.** The routine the backend emits is that function: the `pancake` compiler's own parser reads the emitted text as it | `udivmod_parses` (by evaluation); `routines::tests::udivmod_is_the_proven_text` (the emitted text is the proven file) | proven (the parse) and tested (that Rust emits the file; a string comparison) |
| **M2a.** `fc_udivmod` called through `DecCall` (as `fc_sdivmod` calls it): one tick for the call and 64 for the body, then the continuation with the pair bound | `formal-hol4/pancake/fc_sdivmodScript.sml`: `udivmod_deccall` | proven |
| **M2a.** The signed routine `fc_sdivmod` is correct in Pancake's semantics: with `fc_udivmod` in the code table and `b` nonzero, its body returns `<word_quot a b, word_rem a b>` (signed, truncating) in 65 clock ticks; the emitted text parses to it | `fc_sdivmodScript.sml`: `sdivmod_body_correct`, `sdivmod_parses`; `routines::tests::sdivmod_is_the_proven_text` | proven (the semantics and the parse); tested (that Rust emits the file) |
| **M2a.** The routines through the backend's own `Call` (`d = fc_udivmod(x, y)`, an assignment to a declared pair) | | not yet stated: the proof of calls (M2b rows below) covers calls between compiled VIR functions, whose results are words; the routines return a pair into a `{1,1}` temporary, which the expression invariant (`temps_ok`: word temporaries) does not cover yet |
| **M2a.** `fc_smul64` (checked 64-bit `*`) | `src/pancake/routines.rs` | tested (differential), not proven: it traps through the FFI (`@fc_trap`), so it waits for the FFI semantics (M2b) |
| **M2b.** The translation of *pure* expressions defined in HOL4: the forms the backend lowers to a Pancake expression with no statement before it (booleans, integer literals and variables, comparisons, `&&`, `\|\|`, `!`, wrapping unsigned `+ - *` on atoms (an `@overflow(wrap)` function's, RFC 0033; every unsigned `+ - *` before 1.6), and the casts that keep or mask the bits). Correctness: for a well-typed expression with well-formed integer types, in a Pancake state whose locals hold the VIR environment's values as their canonical 64-bit words, the VIR expression has a value (it neither traps nor is stuck) and the Pancake expression evaluates to that value's word | `formal-hol4/pancake/vir_to_panScript.sml`: `compile_pure`, `compile_pure_correct` (with `i2w_wrap_unsigned`, `cast_keeps_word`, `i2w_lo`, `i2w_lt`) | proven; that `compile_pure` is what `src/pancake/mod.rs` emits is by transcription only, until M2c checks it |
| **M2b.** The translation of expressions that need statements before them, defined in HOL4: checked signed `+` and `-` (a range test below 64 bits, the sign test at 64), checked signed `*` up to 32 bits, signed negation, and `!`, comparisons, casts, `&&`/`\|\|` over such operands (a right side with statements under an `if`); operands made atoms in fresh temporaries; a failed check calls the FFI function `fc_trap`. Correctness: for a well-typed expression, in a Pancake state whose locals hold the VIR environment, if VIR gives a value the statements run to the end, change only temporaries, and leave the expression evaluating to the value's word; if VIR traps, they stop at the `fc_trap` call | `formal-hol4/pancake/vir_to_pan_expScript.sml`: `compile_exp`, `compile_exp_correct` (with `ovf_test_correct`, `checked_step`, `add64_overflow_test`, `sub64_overflow_test`, `atomize_correct`, `compile_exp_skip`) | proven; that `compile_exp` is what `src/pancake/mod.rs` emits is by transcription only (M2c) |
| **M2b.** The translation of statements, and its simulation proof against `panSem`: assignment, evaluation, `if`, `return`, `while` in VIR's loop form (no `@invariant`, not the flag form for a body that continues with a step), `break`, `continue`, assumptions, operation checks, and (since the proof of calls) calls to compiled functions. A forward simulation from VIR's runs (statements, blocks and loops, by induction; with calls through `call_sim`, `vir_qexecTheory`): a run to an outcome other than a false assumption (`HAssume`) is matched, with enough clock, by the compiled code ending with the corresponding result (normal end, break, continue, return of the value's word, of the function's result type, or the `fc_trap` call when VIR traps), changing only the locals and the clock. Hypotheses: the Pancake locals hold the VIR environment and declare the temporaries, variable and temporary names are apart, `fc_trap` does not return (an assumption about the FFI; its C stub exits), the code table holds every callee compiled (`code_rel`), the function has no `@ensures`, the statements are well-typed in a type environment the VIR environment matches, with the callees' signatures | `formal-hol4/pancake/vir_to_pan_stmtScript.sml`: `compile_stmt`, `compile_stmt_correct`, `compile_qblock_correct` (with `exec_jumps`, `compile_stmt_mono`, `loop_body_cond`, `call_step`, `compile_args_correct`, `evaluate_call`); for VIR's own runs, `vir_to_pan_funScript.sml`: `compile_block_correct`, `compile_block_trap`, `compile_block_return` | proven (275 theorems in `formal-hol4/pancake`, none resting on an oracle; 44 of them are the rules of `vir_qexecTheory`'s relation, one theorem each); transcription only, as above |
| **M2b.** The trap path: a VIR trap is the Pancake program reaching the trap | `compile_block_trap` | proven in the forward direction (VIR traps ⇒ the compiled code stops at the `fc_trap` FFI call). The converse is not stated as a theorem; for a VIR run that ends it follows from `compile_stmt_correct` and the determinism of Pancake's `evaluate` |
| **M2b.** VIR's call rule made deterministic (Rocq and HOL4): `bind_dest_any` applies only to an unknown result (`rv = None`), so a call whose callee returns a value stores exactly that value; before, the destination could take any value of its type even then, which no forward simulation can match | `formal/theories/Semantics.v`, `formal-hol4/virSemanticsScript.sml`: `bind_dest` | done; every evaluator-soundness proof unchanged (`make -C formal check`: 7 of 7 closed; `formal-hol4/check.sh`: 695 theorems), and both extracted evaluators still agree with `fastc::vir::eval` (200 programs each, 0 disagreements); the Rust evaluator already stored a known result |
| **M2b.** The function prologue: from Pancake's call frame (the parameters bound to the arguments' words), the declarations (`var 1 x = 0;` for every local and temporary) reach locals that hold the callee's parameters and every other local at its type's zero, declare every temporary, and are well-typed; VIR's own start (the parameters alone) is contained in that environment, and VIR's semantics only reads the environment, so the callee's run carries over | `formal-hol4/pancake/vir_to_pan_funScript.sml`: `prologue_correct` (with `evaluate_decs`, `bind_params_known`, `flookup_zip_el`); `vir_qexecScript.sml`: `qexec_ext` | proven |
| **M2b.** Calls between compiled functions, recursion of any depth included: if VIR calls a function inside the translation on arguments of its parameter types, its compiled body, run from the call frame with enough clock, returns the word of the callee's result (0 for none), or stops at the `fc_trap` call when the callee traps; the caller's call statement stores the word in the destination's local, or stops at the trap. By induction on VIR's derivation (a run that ends has a finite one), not on a clock | `vir_to_pan_funScript.sml`: `exec_qexec`, `call_sim_holds`, `compile_fun_correct` (with `body_tail`, `qexec_ends_ret`); `vir_to_pan_stmtScript.sml`: `call_step`, `code_rel_lookup`, `call_opaque_absurd` | proven. Hypotheses beyond the statement row's: the callee's parameters are all modelled, at their positions, with distinct names; it has no contracts; its returns match its result type; a call has one modelled argument per parameter, and a destination only for a callee that returns a value |
| **M2b.** Which functions the proof covers, in the Rust backend, and agreement on them | `src/pancake/proven.rs` (`covered_all`: the case split of `compile_fun`, and for calls the largest set of such functions that call only each other, the HOL4 `code_rel`); each function in the `.pnk` is marked; `tests/pancake_backend.rs`: `the_proven_translation_is_marked` (recursion and mutual recursion marked; a caller of an uncovered function not), `the_proven_fragment_runs_the_same_with_both_backends` (random functions that call earlier ones) | tested: random programs inside the proven translation, calls included, give the same output and the same traps with the C and Pancake backends (60 programs here: 157 call sites, 5,646 returning cases and 2,765 traps, all identical) |
| **M2b.** The rest: contract checks (`@requires`, `@ensures`, `@assert`, `@invariant`: FFI calls passing memory), `/` and `%` through the routines, 64-bit signed `*` (`fc_smul64`), shifts, bitwise operators, signed narrowing casts, checked unsigned arithmetic, unsigned negation, wrapping arithmetic outside `compile_pure`, the flag form of loops, calls to the I/O builtins (FFI calls passing memory), the entry point (`main`, the code table, the exit) | | not started |
| **M2b.** Composition with `pan_to_target_compile_semantics` (CakeML `pan_to_targetProof`) for that fragment: the first end-to-end machine-code theorem | | not started; it needs a build of CakeML's whole backend proof (`backendProof`), hours of CPU and several GB of disk |
| **M2c.** The Rust backend's output equals the HOL4 translation's on the corpus (CI) | | for `fc_udivmod` only (row above); for whole programs, not started. M2b's `compile_exp` and `compile_stmt` now define the translation for the covered statements; the check must strip the parser's source annotations (`Annot`) and the trailing `Skip`s |

## Verification and soundness

This PR changes no verdict and removes no check. Its only behavioural change is in the reference evaluator, the test oracle (§10).

The plan's soundness principle is DIRECTION's: soundness over completeness. A certificate that fails or times out keeps the runtime check. `proven (solver-trusted)` is a separate, visible status. The verified build never treats it as proven.

## Fit with DIRECTION.md

- **Soundness over completeness** and **honesty in claims.** This RFC exists to replace "tested" with "proven", and its tracking table claims only what is checked in.
- **Not a theorem prover.** Users still write no proofs. The proof effort is the compiler's, as with CompCert. Nothing in the language changes.
- **Cheap feedback.** The verified build is opt-in and slower: certificate checking, and MenhirLib's validated parser is about 5x slower than an unverified one [3]. The everyday Rust path keeps its speed.
- **Portability.** The theorem is stated for both widths of `usize`. CompCert covers x86-64, AArch64, RISC-V, ARM and PowerPC, but not wasm32: the wasm32 build keeps the theorem to Clight (Theorem 3) and trusts its C compiler.

## Compatibility

This PR is additive and invisible to users: a new top-level directory, a new CI workflow, and an internal module. Later stages add `fastc build --verified`, an additive CLI flag in a minor release. The verified path may reject programs the Rust path accepts, while a construct is still outside the verified fragment; it says so, with the construct.

## Cost

- **This PR.** About 1,950 lines of Rocq (checked in about 15 seconds), 270 lines of OCaml glue, a 410-line Rust serializer, and a CI job. The job takes about 10 minutes cold, mostly installing the toolchain, and a few minutes once the opam cache is warm, plus building and running the differential test.
- **The programme.** See §9. Maintenance is the lasting cost: every change to VIR or Core semantics needs its proofs updated in the same pull request, once the proofs cover it.

## Alternatives

- **Lean 4.** See §2. It is better tooling, and it has a semantic gap at exactly the point Theorem 4 needs.
- **Validation only, with no proven passes** (translation-validate every compilation, including the backend). Each validator must still be proven, and a backend validator is about as hard as the backend proof, for a weaker, per-run result.
- **Frama-C / ACSL on the emitted C (#104).** It gives independent evidence about today's C, but WP and its provers are trusted, so it yields no theorem. It is worth doing for its own sake.
- **Proof certificates only (#34).** These remove SMT from the trusted base, but leave the compiler in it. Theorem 2 needs them anyway (§5).
- **Do nothing:** keep testing (differential harness, corpus, fault injection). This is what found every bug so far, and it never yields a proof.

## Unresolved questions

1. Is the "verified core" target (§9) what 2.0 promises, with the whole language after 2.0? Or does 2.0 wait?
2. Licensing review: an MIT project depending on LGPL Rocq libraries from CompCert; and how to present Theorem 4, which needs CompCert's non-commercial compiler.
3. Should the lexer be verified in stage 3, or trusted as CompCert's is?
4. Who maintains the Rocq development? It needs at least one engineer who reads Rocq, from stage 2 on.

## References

1. T. Bourke, L. Brun, P.-É. Dagand, X. Leroy, M. Pouzet, L. Rieg. *A Formally Verified Compiler for Lustre.* PLDI 2017. <https://github.com/INRIA/velus>
2. CompCert4Lean (Wang, Chen, Long, Rinard), arXiv 2611.21084, 2026. <https://github.com/fanlong/compcert4lean> (no licence stated)
3. J.-H. Jourdan, F. Pottier, X. Leroy. *Validating LR(1) Parsers.* ESOP 2012. MenhirLib and `menhir --coq`.
4. B. Ekici et al. *SMTCoq: A Plug-In for Integrating SMT Solvers into Coq.* CAV 2017. <https://github.com/smtcoq/smtcoq>
5. X. Shi, Y.-F. Fu, J. Liu, M.-H. Tsai, B.-Y. Wang, B.-Y. Yang. *CoqQFBV: A Scalable Certified SMT Quantifier-Free Bit-Vector Solver.* CAV 2021.
6. H. Böving et al. *Interactive Bitvector Reasoning using Verified Bit-Blasting.* OOPSLA 2025 (PACMPL 9, OOPSLA2), DOI 10.1145/3763167. Lean's `bv_decide`.
7. A. Mohamed et al. *lean-smt: An SMT Tactic for Discharging Proof Goals in Lean.* CAV 2025. <https://github.com/ufmg-smite/lean-smt>
8. A. Reynolds, H.-J. Schurr, H. Barbosa et al. *The Cooperating Proof Calculus: Comprehensive Proofs for an SMT Solver.* 2026; cvc5 1.5.0 NEWS (CPC, Ethos, Logos, Kairos; LFSC removed in 1.4.1).
9. Y. Forster, M. Sozeau, N. Tabareau. *Verified Extraction from Coq to OCaml.* PLDI 2024. MetaRocq.
10. D. Egolf, S. Lasser, K. Fisher. *Verbatim: A Verified Lexer Generator.* SPW / LangSec 2021.
11. J.-B. Tristan, X. Leroy. Verified validators for instruction scheduling (POPL 2008) and lazy code motion (PLDI 2009).
12. S. Böhme, A. Fox, T. Sewell, T. Weber. *Reconstruction of Z3's Bit-Vector Proofs in HOL4 and Isabelle/HOL.* CPP 2011.
13. B. Andreotti, H. Lachnitt, H. Barbosa. *Carcara: An Efficient Proof Checker and Elaborator for SMT Proofs in the Alethe Format.* TACAS 2023.
14. Y. K. Tan, M. Heule, M. Myreen. *cake_lpr: Verified Propagation Redundancy Checking in CakeML.* TACAS 2021; STTT 2023.
15. L. Cruz-Filipe, M. Heule, W. Hunt, M. Kaufmann, P. Schneider-Kamp. *Efficient Certified RAT Verification.* CADE 2017.
16. X. Leroy. *Formal verification of a realistic compiler.* CACM 2009; effort figures from Leroy's ERTS 2016/2018 talks.
