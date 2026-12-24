# scripts/

Top-level harness scripts for fastC contributors and CI.

| Script | Purpose | When to use |
|---|---|---|
| `test.sh` | Run the test suite | Local development |
| `test.sh quick` | Just the unit + integration tests | Fast feedback while iterating |
| `test.sh ci` | What CI runs (fmt + clippy + tests) | Mirror CI locally |
| `test.sh full` *(default)* | Everything: build + tests + format + examples smoke | Before pushing a branch |
| `check.sh` | Alias for `test.sh ci` | Pre-commit hook |
| `bench.sh` | Run the cross-language benchmark suite | Measuring perf changes |
| `soundness.sh [N] [SEED]` | Differential soundness test, long mode (#93): N random programs proven, then run with and without the proven checks | Before merging a verifier change; nightly in CI |
| `install_cvc5.sh DIR [VERSION]` | Download the official cvc5 static release for Linux x86_64 (#90), check it against the sha256 digest GitHub publishes for it, unpack it under DIR and print the `bin` directory | CI; a local cvc5 for `--solver` |
| `solver_cross_check.py [--fastc PATH] [DIR ...]` | `fastc prove --solver cross-check` on every `.fc` under DIR (default `examples/`): tallies what Z3 and cvc5 answered and fails on any disagreement (#90) | After a verifier or encoding change; CI |
| `check_docs_urls.py SITE_DIR` | Every `https://docs.fastc-lang.com/...` link in the repository names a page (with the trailing slash) and anchor of the site built into SITE_DIR by `mkdocs build` | After moving or renaming a docs page; CI (Documentation site) |

## Quick start

```sh
# Fast: ~10 seconds
bash scripts/test.sh quick

# Pre-PR: ~30 seconds
bash scripts/test.sh ci

# Everything: ~2 minutes
bash scripts/test.sh

# Benchmarks: ~5 minutes
bash scripts/bench.sh
```

All scripts exit `0` on success, `1` on failure, `2` if a required
tool (cargo) is missing. They detect tty for color output, so
piping through `tee` or to a log file gives clean plaintext.

## What's tested

`test.sh quick` and `test.sh ci`:
- Every `crates/fastc/tests/*.rs` integration test (~330 tests)
- Every `#[test]` in `crates/fastc/src/`
- Format check (`cargo fmt --all --check`)

`test.sh full` (`ci` plus):
- Doc tests
- Examples smoke test — compiles 5 of the tutorial examples through
  `fastc compile` + `cc` end-to-end to catch regressions in the
  emit + runtime layer.

## Adding a new test surface

Tests live where Cargo expects them:
- Unit tests: `#[cfg(test)] mod tests` inside the relevant
  `crates/fastc/src/*.rs` file.
- Integration tests: a new `.rs` file under `crates/fastc/tests/`.
  Cargo picks them up automatically.
- Workspace-wide tests: any `cargo test --workspace` target.

The harness scripts don't need updating when you add a new test
file — they invoke `cargo test` which discovers everything.
