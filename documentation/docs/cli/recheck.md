# Proof bundles and fastc recheck

*Since 1.6 (unreleased), [#184](https://github.com/fastc-lang/fastC/issues/184).* Export every SMT query a verdict used, and re-run them somewhere else, from an empty cache, optionally with another solver.

```bash
fastc prove [FILE] --bundle DIR [--level ...] [--prove-rlimit N]
fastc build --bundle DIR [--level ...] [--release]
fastc recheck DIR [--solver z3|cvc5] [--timeout-ms MS] [--output-format text|json]
```

A proof that fastC reports is Z3's `unsat` on a query fastC generated, possibly read back from the proof cache. Both are trusted ([THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#trusted-computing-base)): anyone who can write the cache can make a build drop runtime checks, and a verdict printed on one machine is an assertion about that machine. A proof bundle lets someone else check the solver's part.

## Writing a bundle

`fastc prove --bundle DIR` and `fastc build --bundle DIR` record every SMT query the verdict used, exactly as sent to Z3, or as looked up in the per-query proof cache, with the answer that was used. While recording, the function-level proof cache is bypassed so that every query is really issued, and `fastc build --bundle` skips the build cache. A bundle is written even when `fastc prove` exits 1, so a failing verdict can be checked too; `fastc build` writes one only when the build succeeds.

```text
DIR/
  manifest.json          schema, compiler, level and V3 rule, solver, inputs, files, queries
  manifest.json.sha256   "<sha256>  manifest.json" (sha256sum format)
  report.json            the `fastc prove --output-format json` report: obligations, verdict, assumptions
  assumptions.json       the assumptions ledger (fastc assumptions)
  queries/<sha256>.smt2  one SMT-LIB script per query
```

`manifest.json` (`"schema": "fastc.bundle.v1"`) records:

- `compiler`: the fastC version;
- `verification` (since 1.6 (unreleased)): the `level` the verdict is for, the `v3_rule` it was reached under (`no_runtime_traps`: every obligation and safety check proven, [RFC 0014](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0014-v3-no-runtime-traps.md); or `runtime_checks_allowed` with `allow_runtime_checks = true`, the 1.5 rule), `allow_unknown` and `allow_runtime_checks`. Recheck prints it (`verdict recorded at V3 under the V3 rule ...`), copies it into its JSON, and adds a note when the rule was the lenient one or is not recorded;
- `solver`: `name`, `version` (the first line of `z3 --version`), `sha256` of the binary, and `rlimit`, the resource limit every script sets;
- `inputs`: the SHA-256 of every source the verdict was computed from (in a project: every `.fc` under `src/`, every spec file, `fastc.toml`, `fastc.lock` and `specs.lock`; line endings normalised to LF), with paths relative to the project root;
- `files`: the SHA-256 of every other file of the bundle;
- `queries`: each query's `file`, its `answer` (`unsat`, `sat`, `unknown` when the resource limit ran out, or `timed_out` when the wall-clock safety net fired) and the `obligations` (IDs) it decided. Auxiliary queries (lints, suggested `@requires`, spec checks) have no obligation;
- `answers`: how many of each;
- `created`: `SOURCE_DATE_EPOCH`, only when it is set.

The bundle is deterministic: the same sources, compiler, Z3 binary and resource limit give the same bytes, whatever the cache held, so a third party can rebuild it and compare `manifest.json.sha256`. The compact body syntax (RFC 0010) is elaborated to the long form before verification, so a program written either way has the same report, ledger and queries; only `inputs`, which hash the source text, differ.

## Rechecking

`fastc recheck DIR` needs only the bundle: no sources, no project, no cache. It:

1. checks `manifest.json` against `manifest.json.sha256`, and every listed file against its hash; a missing, edited or unlisted file is reported as `TAMPERED` and fails;
2. runs every query again with the solver, reading no cache and writing none, and compares the answer with the recorded one.

```text
$ fastc recheck bundle
DIFFERS: queries/9a58e3...smt2 (PO-2b2a896f3e): bundle says unsat, z3 says sat
12 queries rechecked with z3 (Z3 version 4.13.0 - 64 bit): 11 agree, 1 differ, 0 unconfirmed, 0 skipped
Recheck FAILED.
```

It exits 1 on any integrity problem or any answer that differs, naming the obligations the query decided. With `--output-format json` it prints `{"schema": "fastc.recheck.v1", "passed", "solver", "solver_version", "bundle_solver", "integrity", "notes", "queries": [{"file", "expected", "got", "obligations", "outcome"}]}`, where `outcome` is `agrees`, `differs`, `unconfirmed` or `skipped`.

With Z3 (the default; `FASTC_Z3`, else `z3` on `PATH`) every answer must be the same: verdicts are decided by Z3's deterministic resource limit, which every script sets. A different Z3 version can count resources differently, so recheck notes a version mismatch: an `unknown` that becomes `unsat` (or the reverse) there is a budget difference, not a soundness problem. A query recorded as `timed_out` carries no verdict and is skipped.

### Cross-checking with cvc5

`--solver cvc5` runs the queries with cvc5 instead, found as the [solver portfolio](prove.md#solvers) finds it: `FASTC_CVC5`, else `cvc5` on `PATH`. The scripts are QF_BV; Z3's `:rlimit` becomes cvc5's own deterministic budget of the same number of units (`:rlimit-per`, since 1.6 with #90), and the counterexample-minimising queries, which use Z3's `minimize`, are skipped. A `sat` where the bundle says `unsat`, or the reverse, fails. An answer cvc5 does not give (`unknown`, the wall-clock limit) is reported as `unconfirmed`, which does not fail: it confirms nothing and refutes nothing. fastC does not ship or download cvc5.

A bundle made with `--solver portfolio`, `cvc5` or `cross-check` (#90) names the mode in the manifest's `solver.name` (and cvc5's version in `solver.cvc5_version`), and records, for each query, the answer the verdict used. Under `portfolio` or `cvc5` that answer may be cvc5's, so a plain Z3 recheck reports a query Z3 leaves `unknown` as `unconfirmed`, not as a difference; recheck such a bundle with `--solver cvc5` as well.

### Size and time

On the ~10,000-line budget fixture (`contracts_10k`, #30; `fastc bench` writes it to `target/bench-fixture/`), measured with a release build and Z3 5.5 on a 24-thread Linux desktop: most obligations are closed by the syntactic and interval tiers, so the bundle holds 122 SMT queries and is 2.2 MB, of which 2.0 MB is `report.json` (the full obligation report), 140 KB the manifest and 50 KB the queries. `fastc prove --bundle` took 3.7 s from an empty cache (0.5 s for a warm `fastc prove` without a bundle, which reuses whole-function proof records), and `fastc recheck` 2.6 s; recheck runs the queries one after another.

## What a recheck establishes

| Threat | Caught by |
|---|---|
| A poisoned proof cache (a stored `sat` rewritten to `unsat`) made the build drop a check | recheck: the query's answer differs, and the obligation is named |
| A bundle edited by hand, or damaged | recheck: hash mismatch |
| A forged answer with every hash recomputed | recheck: the solver gives another answer |
| A Z3 bug | `--solver cvc5`, as far as cvc5 is independent of it |
| Queries that do not encode the sources (a compiler bug, or a forged bundle with trivially `unsat` queries) | **not** recheck. Rebuild the bundle from the sources with an empty cache and compare `manifest.json.sha256` |
| Proofs by the syntactic and interval tiers | **not** recheck: they send no query; they are part of the compiler, which is trusted |

The hashes are integrity, not authenticity: anyone who can write the bundle can recompute them. Publish the bundle where its provenance is attested, next to the signed release binaries.

## CI recipe: publish the bundle, recheck in a separate job

```yaml
# .github/workflows/proofs.yml
name: Proofs
on: [push, pull_request]
permissions:
  contents: read
jobs:
  prove:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@<sha> # v4
      # Install a pinned, signature-checked fastc (see Installation, "In CI") and Z3.
      - run: pip install z3-solver==4.13.0.0
      - name: Release build with a proof bundle
        run: SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)" fastc build --release --bundle proof-bundle
      - uses: actions/upload-artifact@<sha> # v4
        with:
          name: proof-bundle
          path: proof-bundle/
  recheck:
    needs: prove
    runs-on: ubuntu-latest   # a fresh runner: no proof cache, no sources needed
    steps:
      - uses: actions/download-artifact@<sha> # v4
        with:
          name: proof-bundle
          path: proof-bundle
      # Install the same pinned fastc and Z3.
      - run: pip install z3-solver==4.13.0.0
      - run: fastc recheck proof-bundle
```

For a release, attach the bundle (zipped, or its directory) as a release asset next to the SBOM, so anyone can download it and run `fastc recheck`. To check that the bundle belongs to the released sources, check out the tag, run `fastc build --release --bundle rebuilt` with an empty cache and the same Z3, and compare `rebuilt/manifest.json.sha256` with the published one.
