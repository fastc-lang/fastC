# Bench Command

The `bench` command runs the compile-time budget gate. fastC commits to
inner-loop compile speed as a contract: every PR runs `fastc bench` in CI,
and if any of the declared targets regress past their threshold, the build
fails. The budget file is the contract; this command is the enforcer.

## Usage

```bash
fastc bench [OPTIONS]
```

## Options

| Option | Description |
|--------|-------------|
| `--budget <PATH>` | Path to the budget TOML (default: auto-discovered by walking up from the current directory) |
| `--fail-on-regression` | Exit 1 if an enforced budget exceeds its regression threshold or its measurement fails. |
| `--only <NAME>` | Only run the named benchmark (matches a key under `[budgets.*]`) |
| `-h, --help` | Print help |

The JSON report path and markdown report path are not flags — they are
declared inside `compile-time-budget.toml` under `[reporting]`. The
human-readable markdown table always streams to stderr.

If setup, a warmup or a measured run fails, `bench` discards partial
samples and reports the error in `note`. The JSON row has empty `all_runs`
and status `fail` (`warn` for `enforce = false`). Ignore `measured` when
`all_runs` is empty. The PR comment shows the error and leaves the timing
and delta blank. Peak RSS is skipped on non-Unix hosts.

## The Budget File

`bench` reads `compile-time-budget.toml` at the project root. A typical
file looks like this:

```toml
[budgets.clean_examples]
description = "Clean build of curated tutorial examples"
target_ms = 2000
regression_threshold = 0.20
inputs = "examples/tutorials/*.fc"
mode = "compile"

[budgets.clean_fastc_crate]
description = "Clean build of crates/fastc itself (cargo build --release)"
target_ms = 10000
regression_threshold = 0.20
mode = "cargo_build_release"

[budgets.incremental_edit]
description = "Re-check a single file after a no-op edit (Salsa cache warm)"
target_ms = 200
regression_threshold = 0.20
inputs = "examples/advanced/algorithms.fc"
mode = "check_warm"

[budgets.single_file_check]
description = "Cold-cache `fastc check` on a representative file"
target_ms = 500
regression_threshold = 0.30
inputs = "examples/advanced/algorithms.fc"
mode = "check_cold"

[measurement]
runs_per_benchmark = 5
warmup_runs = 2
report_metric = "min"

[reporting]
emit_json = ".fastc/timing/budget.json"
emit_markdown = ".fastc/timing/budget.md"
```

### The Four Default Targets

| Budget key | What it measures |
|------------|------------------|
| `clean_examples` | Wall-clock to compile every `examples/*.fc` from scratch |
| `clean_fastc_crate` | `cargo build --release -p fastc` from a clean cargo cache |
| `incremental_edit` | Re-check a single file after a no-op edit; the Salsa cache hit |
| `single_file_check` | `fastc check <file>` on a representative example, cold cache |

`mode` selects the harness behaviour: `compile`, `compile_dev`,
`check_cold`, `check_warm`, `check_incremental`, `prove_incremental`,
`peak_rss`, or `cargo_build_release`. `inputs` is a glob resolved
relative to the project root.

### Budget keys

| Key | Meaning |
|-----|---------|
| `target_ms` | Wall-clock target in milliseconds (every mode except `peak_rss`) |
| `target_mb` | Peak resident memory target in megabytes (`peak_rss` only) |
| `regression_threshold` | Fraction over target that still only warns (default 0.20) |
| `inputs` | Glob of `.fc` files, relative to the project root |
| `fixture` | Generated fixture to run against instead of `inputs` (`contracts_10k`, `scale_10k`, `scale_50k`, `scale_100k`, `scale_250k`, `scale_1000k`) |
| `enforce` | `false` makes the budget warn-only: it never fails the gate (default `true`) |
| `note` | Text carried into the report, e.g. the last measured value of a warn-only budget |

### Performance budgets on the 10K-line fixture

`fixture = "contracts_10k"` generates a ~10,000-line fastC project into
`target/bench-fixture/contracts_10k/` at the start of every run: many
small functions with simple `@requires` / `@ensures` contracts, which
compiles and has nothing disproved. The generator is deterministic.

| Budget | Mode | Target | What it measures |
|--------|------|-------:|------------------|
| `incremental_check_10k` | `check_incremental` | 50 ms | Edit one contract, then `fastc check` the whole fixture in a warm process |
| `incremental_prove_10k` | `prove_incremental` | 100 ms (warn-only) | Edit one contract, then `fastc prove` the fixture with a warm SMT cache; warns without `z3` |
| `peak_rss_10k` | `peak_rss` | 128 MB | Peak RSS of `fastc obligations --no-smt` on the fixture, read with `wait4`; Z3 never runs, so it is excluded |

`incremental_prove_10k` is warn-only because it misses its target today
(133 ms at best on an i9-12950HX): every cached function's obligations
are rebuilt to carry their cached verdicts on each run, even though only
the edited ones reach Z3.

| Budget | Mode | Target | What it measures |
|--------|------|-------:|------------------|
| `incremental_check_100k` | `check_incremental` | 100 ms (warn-only) | Edit one contract in `scale_100k`, then `fastc check` the whole project in a warm process |
| `incremental_prove_100k` | `prove_incremental` | 3000 ms (warn-only) | Edit one contract in `scale_100k`, then `fastc prove` it with warm caches; warns without `z3` |
| `peak_rss_100k` | `peak_rss` | 512 MB (warn-only) | Peak RSS of `fastc obligations --no-smt` on `scale_100k` |

The 100K targets are 2.0's (#231, RFC 0015); `fastc check` at 100K needs
the per-module front end and a compiler service to reach 100 ms.

### Scale fixtures (#231)

`scale_10k`, `scale_50k`, `scale_100k`, `scale_250k` and `scale_1000k`
are multi-module projects of about 10K to 1M lines: one `mod mNNNN;` file
per 500 lines, each with a refined type, a struct, a generic struct and
function, `Vec` and `HashMap` use, syntactic and Z3-only contracts, a loop
with `@invariant`s, a refinement flow, a call into the previous module and
an `@implements` binding to `specs/core.fcs`. Nothing is disproved at any
level, and every obligation is proven at V3, so `fastc build --level V3`
builds them. In `check_incremental` and `prove_incremental` the edit is to the
contract of `g0_grow` in the middle module, written to disk before the
clock starts. A `_nospec` suffix (`scale_100k_nospec`) gives the same
project without specs, which `fastc build` accepts without a person's
approval in `specs.lock`.

The fixtures can also be written on their own, for measurements outside
the budget (`benchmarks/scale/run.py` does this):

```bash
fastc bench --write-fixture scale_100k --fixture-dir /tmp/fx
fastc bench --write-fixture scale_100k --fixture-dir /tmp/fx --edit body --edit-n 1
fastc bench --write-fixture scale_100k --fixture-dir /tmp/fx --edit reset
```

`--edit body` changes the body of that `g0_grow`, `--edit contract` its
`@requires`, `--edit signature` renames its parameter (its interface
changes, its callers stay valid) and `--edit newfn` adds a function with a
contract to its module; distinct `--edit-n` values give distinct edits.
Results are in
[benchmarks/scale/RESULTS.md](https://github.com/fastc-lang/fastC/blob/main/benchmarks/scale/RESULTS.md).

`fastc prove` and `fastc build` prove functions on several threads:
`FASTC_PROVE_JOBS=N` sets how many (default: the available parallelism, at
most 16). The report is the same for any number.

### Measurement Knobs

| Key | Default | Meaning |
|-----|---------|---------|
| `runs_per_benchmark` | 5 | Total runs after warmup |
| `warmup_runs` | 2 | Untimed runs before measurement starts |
| `report_metric` | `"min"` | Aggregation: `"min"` filters one-time noise, `"median"` is more robust on noisy CI |

### Reporting Knobs

| Key | Default | Meaning |
|-----|---------|---------|
| `emit_json` | none | Where to write the JSON artifact (relative to project root) |
| `emit_markdown` | none | Where to write the markdown summary |

## Sample Output

The markdown report streams to stderr at the end of every run:

```
# fastC compile-time budget

fastc 1.0 | host: aarch64-apple-darwin

| Benchmark | Target | Measured | Δ | Status |
|-----------|-------:|---------:|--:|:------:|
| clean_examples | 2000ms | 1684ms | -15.8% | ✓ |
| clean_fastc_crate | 10000ms | 8921ms | -10.8% | ✓ |
| incremental_edit | 200ms | 147ms | -26.5% | ✓ |
| single_file_check | 500ms | 412ms | -17.6% | ✓ |

Overall: Pass
```

The JSON artifact has the same shape, suitable for downstream tooling:

```json
{
  "fastc_version": "1.0",
  "host": "aarch64-apple-darwin",
  "results": [
    {
      "name": "clean_examples",
      "unit": "ms",
      "target": 2000,
      "measured": 1684,
      "enforce": true,
      "status": "pass",
      "all_runs": [1702, 1684, 1690, 1711, 1688]
    }
  ],
  "overall_status": "pass"
}
```

`unit` is `ms` or `MB` and applies to `target`, `measured` and `all_runs`.

## Status Classification

For each benchmark, `bench` compares the measured value to its target
(`target_ms` or `target_mb`):

| Status | Condition |
|--------|-----------|
| `Pass` | `measured <= target` |
| `Warn` | `target < measured <= target * (1 + regression_threshold)` |
| `Fail` | `measured > target * (1 + regression_threshold)` |
| `Skip` | The benchmark could not run (missing inputs, unsupported mode) |

A budget with `enforce = false` reports `Warn` instead of `Fail`.

The overall status is the worst of all individual statuses.

## Examples

### Local Run

```bash
fastc bench
```

Walks up from the current directory to find `compile-time-budget.toml`,
runs every benchmark, prints the markdown table to stderr, and writes the
JSON + markdown artifacts to the paths declared under `[reporting]`.

### CI Gate

```bash
fastc bench --fail-on-regression
```

Same as above, but exits 1 if `overall_status` is `Fail`. Drop this into
the CI workflow as the budget gate.

### Single Benchmark

```bash
fastc bench --only incremental_edit
```

Useful when iterating on a specific hot path — e.g. tuning the Salsa
warm-cache numbers without paying for the full clean-build sweep.

### Explicit Budget Path

```bash
fastc bench --budget ./ci/budget.toml --fail-on-regression
```

For projects that store the budget file outside the auto-discovery path,
or that maintain multiple budget profiles (CI vs. local).

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Bench completed; with `--fail-on-regression`, overall status is `Pass` or `Warn` |
| 1 | With `--fail-on-regression`, overall status is `Fail` |

Without `--fail-on-regression`, `bench` exits 0 even on regressions —
the human reads the table and decides.

## See Also

- [Testing & CI](../getting-started/testing.md) — wiring `bench` into the
  CI gate
- [Benchmarks](../why/benchmarks.md) — the methodology behind the
  numbers and the rationale for the four targets
- [cert-report](cert-report.md) — the other CI gate, for Power-of-10
  compliance
