# Incremental builds at scale

Measurements of `fastc check`, `prove`, `build` and the LSP on generated
multi-module projects of 10K to 250K lines (#231, #99). Results and their
caveats are in [RESULTS.md](RESULTS.md); the design they feed is
[RFC 0015](../../docs/rfcs/0015-incremental-builds-at-scale.md).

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
`run.py` redirects the global build cache (`XDG_CACHE_HOME`) into
`--work`; it never touches the user's cache.
