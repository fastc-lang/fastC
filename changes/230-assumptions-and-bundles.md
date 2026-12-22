### Added
- The assumptions ledger (#183). Every verdict lists what it rests
  on: each `extern` function a function reaches (with its declaration, and
  `via: "indirect"` when reached through other functions), each `unsafe`
  block and `unsafe fn`, calls into functions with `unsafe` code,
  obligations left to runtime checks, callee `@ensures` a proof assumes but
  that are only checked at runtime, callees built at V0 or V1,
  `allow_unknown`, dependencies built below the project's level, and what a
  `@panics(never)` claim assumes (`allocation`, `ffi: f`, `runtime: ...`,
  `unsafe: f`, `stack`, `termination`), plus the `trusted` components
  (compiler, prelude, runtime, C compiler, and Z3 when it proved something).
  It appears in `fastc prove --output-format json` and the MCP `prove` tool
  (`verdict.assumptions`, `verdict.trusted`), at the end of the `fastc
  prove` text report, in `discharge.json` (`fastc compile
  --discharge-output`), in `build/assumptions.json` and a per-package
  summary from `fastc build` (restored on a build-cache hit), first in
  `fastc review` and the MCP `review` tool, and on the LSP hover. The
  format is stable and deterministic (`fastc.assumptions.v1`). New `fastc
  assumptions [FILE] [--baseline FILE] [-o FILE]` lists them per package,
  dependencies included, and exits 1 when a package gains one the
  committed baseline lacks (an entry is its package, kind, function and
  subject, so a second `unsafe` block is new too). `fastc sbom` records each
  package's extern-function, `unsafe`-block and `unsafe fn` counts
  (`fastc:assumptions:*` properties). Docs: `cli/assumptions.md` with a CI
  recipe; THREAT_MODEL.md says where each escape hatch shows up.
- Proof bundles and `fastc recheck` (#184). `fastc prove --bundle
  DIR` and `fastc build --bundle DIR` write every SMT query the verdict used,
  exactly as sent to Z3 or as read from the proof cache, with the answer
  used and the obligations it decided, the solver's version, binary hash and
  resource limit, the report (verdict and assumptions included), the
  sources' hashes, and a manifest with its own SHA-256
  (`manifest.json.sha256`, sha256sum format). Bundles are deterministic
  (paths relative, `created` only from `SOURCE_DATE_EPOCH`); while
  recording, the function-level proof cache and the build cache are
  bypassed. `fastc recheck DIR [--solver z3|cvc5]` needs only the bundle: it
  checks every hash, re-runs every query with no cache, and exits 1 on a
  tampered file or an answer that differs, naming the obligation. `--solver
  cvc5` cross-checks with the cvc5 at `FASTC_CVC5` (`sat` against `unsat`
  fails; an answer cvc5 does not give is reported as unconfirmed). A
  poisoned proof cache that made a V3 build pass is now caught by
  rechecking its bundle (adversarial cases `poisoned-cache-caught-by-recheck`
  and `proof-bundle-answer-edited`). Docs:
  `cli/recheck.md` with a CI recipe (publish the bundle as an artifact,
  recheck in a separate job) and "Rechecking a release's proofs" in
  THREAT_MODEL.md.
