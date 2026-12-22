### Added
- "What this run guarantees" (since 1.6 (unreleased)): `fastc prove` and
  `fastc verify` end their text output with a short summary derived from
  the verdict: the level and whether the code meets V3, goals proven,
  `@requires` proven at every call site, the checks proofs removed from
  the C (they can't fire) and those kept (each aborts the program if it
  fails), `@panics(never)` and `@example` results, how many assumptions
  the verdict rests on, what no proof covers, and a link to the docs.
  `fastc prove --output-format json`, the MCP `prove` tool and `fastc
  verify --output-format json` carry the same facts as a stable
  `guarantees` object (`fastc.guarantees.v1`; `null` in `fastc verify`
  when the run stopped before the proofs) (#301). Golden tests in
  `tests/proof_outcomes.rs`.

### Documentation
- New page "What proofs guarantee" (`language/what-proofs-guarantee.md`):
  each kind of proof or check (proven `@ensures`, `@requires` proven at
  call sites, removed safety checks with the #150 numbers, V3 today and
  RFC 0014 (no runtime trap at V3), `@panics(never)`, `@example`, refinements,
  invariants, quantifiers, spec files and signed approvals, escape
  analysis, moves and no-alias (planned), capabilities, lints and `fastc
  mutate`, the assumptions ledger, proof bundles and recheck, cvc5, the
  deterministic budget, the verified compiler) mapped to the outcome it
  gives, what it does not give, where it shows up and since which
  release, plus what proofs never cover. Linked from the docs nav,
  README, THREAT_MODEL, the contracts, prove, verify and review pages.
- The skill tells agents to report outcomes, not "verified"
  (`SKILL.md`, `references/outcomes.md`, also in `fastc guide loop`).
- Docs, README and DIRECTION now name the outcome and scope of each
  verification claim (V3 means every contract obligation is proven, not
  that no runtime check is left; capability claims are through the
  prelude; memory-safety claims are for safe code). The changelog
  fragment guide and the PR template ask for the same wording.
