### Changed (stricter)
- **V3 means no runtime trap is left** (#245, RFC 0014,
  `docs/rfcs/0014-v3-no-runtime-traps.md`; since 1.6 (unreleased)). At V3 every
  safety check must now be proven as well as every contract obligation:
  signed overflow, division by zero and `MIN / -1`, shift range, bounds,
  and the `@requires` of every call into the standard library (before,
  such a call blocked V3 only when disproved). A V3 function whose
  generated C still traps although no obligation describes it (a body the
  verifier does not model, a body that can reach its end without a
  `return`) fails too (`residual_trap`). Before 1.6 V3 proved partial
  correctness only: `@ensures(result < len)` on a body computing
  `i % len` passed, because a run with `len == 0` traps before it
  returns, and the paid agent-harness run (#242) found agents relying on
  it. The new errors name the check and the inputs that make it fire
  (`div_by_zero `i % len`: ... (for example len=0)`), and
  `verdict.blocking` lists checks (`clause`: `overflow`, `div_by_zero`,
  `bounds`, `shift`) and residual traps. What V3 still assumes (FFI,
  allocation, stack depth, termination, the prelude's own code) is in
  THREAT_MODEL.md. V3 is opt-in in 1.x, so only projects and
  `@verify(V3)` functions that chose it are affected; measured on this
  repository, 46 of the 117 `examples/` files pass at V3 (109 under the
  old rule), every agent-harness solution still passes, and 10 of the 12
  fastc-core packages. **Migration:** build at V3 and fix each error with
  a `@requires` the spec owner agrees to, a guard, a loop `@invariant`
  bounding an index or counter, or a wider type; where that can't be done
  yet, set `allow_runtime_checks = true` (below) and have it approved.
- `fastc prove`'s verdict `rule` text describes the new rule, and the
  MCP `prove` tool's description says what blocks V3.

- Benchmarks under the new rule: the a2 and a3 fastC reference solutions
  of `benchmarks/agent-tasks` (#242) prove every `vec::get` (a3 gains a
  loop `@invariant`; a2 re-reads `vec::len(src)`, since `src` and `dst`
  may be one vector); the parallel-development benchmark's fastC project
  (#232) sets `allow_runtime_checks = true`, the rule it was piloted with.

### Added
- `[verification] allow_runtime_checks = true` (#245): the explicit
  opt-out back to the 1.5 rule. Unproven safety checks, unproven (not
  disproved) standard-library calls and residual traps then pass V3 with
  their runtime checks, and the verdict lists every one of them under
  `runtime_checks_allowed` (`verdict.allow_runtime_checks` says it is
  on). It is a gate setting approved with the specs (#214): turning it on
  after approval fails `fastc build` until `fastc spec approve`; it is
  recorded in `specs.lock` only when set, so existing records keep their
  hash. `fastc review` shows it next to `allow_unknown`. The
  assumptions ledger (#183) lists the setting (`allow_runtime_checks`)
  and every safety check or residual trap it lets through
  (`allowed_runtime_check`), in `verdict.assumptions`, `fastc
  assumptions` (so `--baseline` fails when one appears) and
  `build/assumptions.json`; a proof bundle's manifest records the V3 rule
  the verdict was reached under (`verification.v3_rule`:
  `no_runtime_traps` or `runtime_checks_allowed`), and `fastc recheck`
  reports it.
- The verifier models more of an honest V3 program (#245): the address of
  a value it does not model (`addrm(v)` of a `Vec`, a `Str`, a struct)
  no longer leaves a body unmodelled; the length of a `ref(Vec[T])` or
  `ref(Deque[T])` parameter is modelled (`v.len`, `deref(v).len`,
  `vec::len(v)`), on entry and, when no parameter could change it, in the
  whole body (otherwise as state that a call receiving a mutable route
  forgets), so `vec::get(v, i)` under a guard or a loop `@invariant` is
  proven; and the `@requires` of the standard library's generic functions
  are lowered for their call sites. See docs/vir.md.
- Adversarial cases 119 to 124 (a postcondition proven over a trapping
  path, checks hidden in an unmodelled body, `allow_runtime_checks` set
  after approval, the address of a modelled local, a vector's length
  changed through an alias, a length read before an aliasing call) and
  four verifier faults for them.

### Fixed
- A cast to a narrower signed type in a body (`cast(i64, n)` with
  `n: usize`) no longer leaves the whole function unmodelled: the result
  is the value when it fits and unknown otherwise (#247).
- A call with constant arguments is proven in a caller the verifier does
  not model (one that takes the address of an integer, say), and when an
  argument does read a parameter, the reason says what makes the
  parameter unknown (an address taken, a reassignment) instead of always
  "it reassigns a parameter" (#248). A local whose address is taken is no
  longer replaced by its initialiser there.
