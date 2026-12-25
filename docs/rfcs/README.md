# fastC RFCs

Changes to the language go through a short, public RFC. These include syntax, semantics, prelude APIs, CLI flags or JSON fields that tools depend on, and defaults. Bug fixes, documentation and internal changes don't need one; open a pull request.

## Process

1. **Discuss first** (optional but encouraged): start a thread in [Ideas](https://github.com/fastc-lang/fastC/discussions/categories/ideas) to check the idea against [DIRECTION.md](../../DIRECTION.md).
2. **Write it:** copy [`0000-template.md`](0000-template.md) to `docs/rfcs/0000-short-name.md`, fill it in, and open a pull request titled `RFC: <name>`.
3. **Review:** comments on the pull request. The author revises. Maintainers may ask for a prototype for anything touching verification soundness.
4. **Decision:** a maintainer posts a written decision of *accept*, *decline* or *postpone*, with reasons. Accepted RFCs are merged with a number (the PR number) and get a tracking issue. Declined RFCs are merged into `declined/`, so the reasoning stays on record.
5. **Implementation** follows [VERSIONING.md](../../VERSIONING.md): additive changes ship in the next minor; breaking changes wait for the next major.

An accepted RFC is a decision, not a promise of a date.

## Index

| RFC | Title | Status |
|---|---|---|
| [0000](0000-refinements-invariants.md) | Refinement types, `@assert`, loop invariants and ghost code (#22, #23) | draft |
| [0001](0001-res-inspection.md) | Inspecting `res(T, E)` and `opt(T)`: `if let ok/err/some`, `is_*` and `unwrap_or` (#137) | draft |
| [0002](0002-spec-files.md) | Spec files, `@implements` and the spec-change approval gate (#24, #62) | draft |
| [0003](0003-slice-length.md) | A length expression for slices, `s.len` (#155) | draft |
| [0004](0004-ffi-variadic-null.md) | Variadic C functions in `extern` blocks, and `null(T)` for raw pointers (#181, #176) | draft |
| [0005](0005-panics-never-and-examples.md) | `@panics(never)` backed by proofs, and spec examples `@example` (#179, #180) | draft |
| [0006](0006-fastc-test.md) | `fastc test`: a test runner with one pass/fail convention (#190) | draft |
| [0007](0007-escape-analysis.md) | Escape analysis for references, and read-only prelude struct fields (#207, #208) | draft |
| [0008](0008-heap-ownership.md) | One owner for heap memory: move semantics, and raw memory behind `unsafe` (#217) | draft |
| [0009](0009-attributable-spec-approvals.md) | Attributable spec approvals: signed `specs.lock` entries and `[specs] approvers` (#209) | draft |
| [0010](0010-token-efficient-bodies.md) | Token-efficient bodies, explicit specs (#139) | accepted for trial; implemented in 1.6, evaluation pending |
| [0011](0011-sum-types-match.md) | Sum types (enum variants with payloads) and `match` (#243, #172, #233) | draft |
| [0012](0012-bounded-quantifiers.md) | Bounded quantifiers in contracts, `forall(i in lo..hi, p)` and `exists(i in lo..hi, p)` (#89) | draft |
| [0013](0013-verified-compiler.md) | A verified fastC compiler: theorems, architecture, certificates and staging (#234); decision: Pancake and CakeML in HOL4 | draft |
| [0014](0014-v3-no-runtime-traps.md) | V3 means no runtime trap is left (#245) | draft |
| [0015](0015-incremental-builds-at-scale.md) | Incremental builds at scale: per-module queries, obligation fingerprints, per-module C, a compiler service (#231) | draft |
| [0016](0016-no-alias-mref.md) | An `mref` is exclusive: a no-alias rule for mutable references, and what the verifier assumes from it (#286) | draft; implemented for 1.6 |
| [0017](0017-specs-over-runtime-data.md) | Specs over runtime data: `Vec` and `Str` in specs and contracts, opaque spec types, and slice views (#270) | draft |
| [0018](0018-termination.md) | Termination: `@decreases` on loops and recursive functions, `@terminates`, and `[verification] require_termination` (#294) | draft |
| [0019](0019-allocation-failure.md) | Allocation failure: fallible `try_` APIs, `@alloc(none)` and `@alloc(bounded)` (#295) | draft |
| [0020](0020-ieee-floats.md) | IEEE 754 floats that verification can see: `f32ieee` / `f64ieee`, `is_nan` / `is_finite` / `signbit` / `bit_cast`, floats in the verifier (#322) | draft |
| [0021](0021-text-types.md) | Text types: `unicode::CodePoint`, UTF-16 / WTF-16 and one-byte strings, UTF-8 and UTF-16 codecs proven when fastC is built (#323) | draft (implemented for 1.6) |
| [0022](0022-syntax-for-self-hosting.md) | 1.6 syntax for self-hosting: character literals, array literals and constant tables, sub-slices `at(s, lo..hi)`, trailing commas and a 100-column `fmt`, `///` on fields and variants (#292) | draft (implemented for 1.6) |
| [0023](0023-contract-expressiveness.md) | Contract expressiveness: calls to pure functions in contracts, named predicates `pred`, and constants and predicates in spec files (#324) | draft |
| [0024](0024-library-boundaries.md) | Library boundaries: `@export_checked` entry points, `mul_hi`, integer `bit_cast`, saturating arithmetic and guaranteed tail calls (`become`) (#325) | draft |
| [0025](0025-untrusted-types.md) | Untrusted and validated types: `untrusted(T)`, `@validator`, `peer::assume_valid` (#314) | draft |
| [0026](0026-embedded-tables.md) | Embedded data tables: `embed("name")` from `[embed]` in fastc.toml, hashed in fastc.lock, typed bounded lookups (#319) | draft |
| [0027](0027-assurance.md) | Bounded tests and proof stability (#340) | draft |
| [0028](0028-plan.md) | Work orders for approved spec functions (#263) | draft |
| [0029](0029-stack.md) | Static stack limits and `fastc stack` (#296) | draft |
| [0030](0030-function-provenance.md) | Function provenance: a hash-chained record of who wrote each function, against which spec, with which proof (#264) | draft |
| [0031](0031-stability.md) | The fastC 2.0 stability promise (#244) | accepted (2.0 reservations implemented) |
| [0032](0032-factory-telemetry.md) | Local work-order telemetry (#265) | draft |
| [0033](0033-checked-unsigned.md) | Unsigned arithmetic is checked: overflow is an obligation and a trap; `@overflow(wrap)` and `math::*_wrap_*` (#403) | accepted for 1.6 |
| [0034](0034-self-hosting.md) | Self-hosting: the fastC compiler in fastC, staged bootstrap to a C fixpoint, port order, and a dogfooding report; the front end (lexer, parser, pretty-printer) in `selfhost/`, differential-tested (#233) | draft |
