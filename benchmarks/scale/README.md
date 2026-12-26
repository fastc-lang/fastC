# Incremental builds at scale

Measurements of `fastc check`, `prove`, `build` and the LSP on generated
multi-module projects of 10K to 250K lines (#231, #99). Results and their
caveats are in [RESULTS.md](RESULTS.md); the design they feed is
[RFC 0015](../../docs/rfcs/0015-incremental-builds-at-scale.md).

For a clean comparison, `equiv.py` moves the fixture's local cache and
build directory aside, disables module reuse, and sets `FASTC_BUILD_CACHE=0`
to bypass generated C artifacts even on platforms that ignore
`XDG_CACHE_HOME`. Each clean command gets its own user cache and starts
without `.fastc` or `build`, including V3 after a default build. A project
cache hit on the clean side fails the run.
To reproduce a single clean build from the project directory in Bash:

```bash
proofs=$(mktemp -d)
FASTC_DAEMON=0 FASTC_INCREMENTAL=0 FASTC_CACHE_READONLY=0 FASTC_BUILD_CACHE=0 \
  fastc build --level V3 --cache-dir "$proofs"
```

```bash
cargo build --release -p fastc -p fastc-lsp
export PATH=/path/to/z3/bin:$PATH          # z3 is required

# check / prove / build at each size; JSON on stdout
python3 benchmarks/scale/run.py --fastc target/release/fastc \
    --work /tmp/fastc-scale --sizes 10k,50k,100k --runs 3 > after.json

# tables and text plots, optionally against an earlier run
python3 benchmarks/scale/report.py after.json --before before.json

# LSP: didChange to diagnostics, and to the background proof
target/release/fastc bench --write-fixture scale_100k --fixture-dir /tmp/fx
python3 benchmarks/scale/lsp_latency.py --lsp target/release/fastc-lsp \
    --file /tmp/fx/scale_100k/src/main.fc --runs 3
```

The fixtures come from `fastc bench --write-fixture` (see
[the `fastc bench` docs](../../documentation/docs/cli/bench.md)), so they
are deterministic and identical to the ones the budget gate uses.
`run.py` redirects the global build cache (`FASTC_USER_CACHE_HOME` and
`XDG_CACHE_HOME` for older Linux builds) into
`--work`. Both `run.py` and `ab.py` create temporary subdirectories there;
each compiler in `ab.py` has its own cache. Each cold check, proof or build
starts with empty project and user caches and uses `--cold-runs`. Earlier
`run.py` reports with multiple `--runs` could include warm samples in
`check_cold`; rerun before comparing cold checks.

For a Windows smoke run of the edit matrix with Z3 on `PATH` (PowerShell):

```powershell
python benchmarks/scale/matrix.py --fastc dev=target/release/fastc.exe `
  --work "$env:TEMP/fastc-matrix" --sizes 10k --runs 1 --commands check,prove |
  Out-File -Encoding utf8 matrix.json
python benchmarks/scale/matrix.py --report matrix.json
python benchmarks/scale/test_matrix.py
```

Windows reports wall time and the compiler process's peak working set
in MiB (`rss_mb`), excluding separate child processes such as Z3. It reads
`PeakWorkingSetSize` from the process handle after exit. CPU, load and any
unavailable memory measurements are `null` in JSON. Each matrix run uses a temporary directory inside
`--work`; compiler labels identify report columns and must be unique.
The runner removes its fixtures and caches when the run exits.
Build and daemon runs require Linux for isolated build
caches and `/proc` accounting. A failed measurement still writes the JSON
and exits nonzero. Check `$LASTEXITCODE` before comparing reports.
