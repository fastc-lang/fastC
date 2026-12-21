# Cross-language results: edit-to-binary latency (#64) and agent tasks (#98)

Run date 2026-12-21. Every measured row is published, including the many
that fastC loses.

- **#98, agent tasks in fastC, C, Rust, Zig and Vera:** see
  [../agent-tasks/RESULTS.md](../agent-tasks/RESULTS.md). In short, all 270
  agent runs passed. fastC cost about 2.5x as much per passing task as C,
  Rust or Zig, and took longer.
- **#64, edit-to-verified-binary latency, fastC against Rust:** below.
  Rattle was not run.

## Edit-to-binary latency (#64)

### Method

`latency/measure.py` applies a small edit to a scratch copy, times one
build command (one process, start-up included, `time.perf_counter`), then
reverts the edit and rebuilds untimed. There are 2 warm-up runs and 10
measured runs per (fixture, tool, edit); Kani gets 1 warm-up and 5 measured
runs. The edits are the three RattleProof uses for Rattle
(`benchmarks/lib/incremental.sh`):

- `const` changes the seed constant (Track A only);
- `body` adds a statement at the top of `main` (Track A) or of the first
  function (the libraries);
- `fn` appends a new function.

Each run's edit is different (the run number is part of it). fastC's
build and proof caches are keyed on content, so repeating one edit would
measure a cache hit. An earlier attempt with repeated edits was discarded
for this reason. The fastC per-user cache (`XDG_CACHE_HOME`) is private
to the run, and the "cold cache" rows delete it, `.fastc/` and `build/`
before every timed build.

**Fixtures.**

- **Track A** is RattleProof's same-source program: 732 lines of Rust
  (rng, LZ77, graph algorithms, a stack machine), at
  [gitlab.com/rattleproof/rattleproof](https://gitlab.com/rattleproof/rattleproof)
  `benchmarks/track-a-same-source`, commit `64c30477`. It is fetched, not
  vendored. These are the fixtures the community used to benchmark Rattle.
- **Track A in fastC** is
  [latency/track-a/fastc/](latency/track-a/fastc/), a port written for this
  run (1,233 lines in 5 modules; the 85 lines of Rust unit tests were not
  ported). Its output is byte-for-byte the same as the Rust binary's on
  every workload size. It passes `fastc build --level V3`, but only 5 of
  its 99 obligations are proven. The other 94 are index checks on stdlib
  `Vec` calls, which stay runtime checks and do not block V3.
- **a1-a6** are the agent-task reference solutions
  (`benchmarks/agent-tasks/tasks/*/{fastc,rust}`): small libraries with a
  hidden test suite. Kani harnesses were added to the Rust versions of a1,
  a3 and a5 ([latency/kani/](latency/kani/)).

**Tools timed.**

| fastC | Rust |
|---|---|
| `fastc check src/main.fc` | `cargo check` |
| `fastc build --level V1 --cc`: runtime checks only, no proofs (the counterpart of Rattle's `--unproved`) | `cargo build` (debug, incremental) |
| `fastc prove src/main.fc` | `rustc --edition 2024 -C incremental` (Track A, as in incremental.sh) |
| `fastc build --level V3 --cc`: every contract proven or the build fails; warm caches | `cargo test` (build + run the hidden tests; a1-a6) |
| the same V3 build with every cache deleted | `cargo kani` (a1, a3, a5) |

**Machine.** i9-12950HX, 24 hardware threads, Linux 7.0.11; fastc 1.4
(main at `69e9d25`), Z3 5.5.0, gcc 13.3 (`fastc build --cc` runs `cc -g
-O0`), rustc and cargo 1.95.0, Kani 0.68.0. **The machine was shared**:
other builds and test suites were running, with a load average of 26-30
at the start and end of the run and spikes above 100. Treat every number
as an upper bound with tens of percent of noise. The min-max columns in
[summary.md](latency/results/2026-12-21/summary.md) show the spread.

### Track A (RattleProof fixtures), median ms over 10 runs

| tool | const | body | fn |
|---|---|---|---|
| fastC `fastc check` | 646 | 596 | 439 |
| fastC `build --level V1 --cc` (unproved) | 929 | 727 | 760 |
| fastC `fastc prove` | 374 | 375 | 334 |
| fastC `build --level V3 --cc` (proved) | 575 | 401 | 323 |
| fastC `build --level V3 --cc`, cold caches | 743 | 667 | 736 |
| Rust `cargo check` | 84 | 83 | 67 |
| Rust `cargo build` | 159 | 159 | 136 |
| Rust `rustc -C incremental` | 122 | 126 | 101 |

### a1-a6 (small libraries), median of the six per-fixture medians, ms

| tool | median | range over fixtures |
|---|---|---|
| fastC `fastc check` | 149 | 132-175 |
| fastC `build --level V1 --cc` (unproved) | 170 | 150-198 |
| fastC `fastc prove` | 107 | 98-201 |
| fastC `build --level V3 --cc` (proved) | 163 | 148-258 |
| fastC `build --level V3 --cc`, cold caches | 299 | 145-1,320 |
| Rust `cargo check` | 44 | 40-93 |
| Rust `cargo build` | 46 | 41-70 |
| Rust `cargo test` (build + run) | 146 | 131-174 |
| Rust `cargo kani` (a1, a3, a5) | 3,448 | 2,153-14,727 |

Every row for every fixture and edit, with min and max:
[latency/results/2026-12-21/summary.md](latency/results/2026-12-21/summary.md).
Raw runs: [latency.csv](latency/results/2026-12-21/latency.csv). Tool
versions and load: [versions.md](latency/results/2026-12-21/versions.md).
No build failed.

### What this shows

- **fastC loses every unproved comparison.** An edit to Track A takes
  0.73-0.93 s to a fastC binary (V1) against 0.10-0.13 s with `rustc -C
  incremental` and 0.14-0.16 s with `cargo build`. That is 6-8x slower. On
  the small libraries fastC takes about 170 ms against Cargo's 46 ms.
  After an edit, fastC writes the whole program's C again (one 154-156 KB
  `build/main.c` for Track A) and compiles all of it with `cc`.
- **fastC's proved build is cheap because it proves little here.** A V3
  build after an edit takes 0.3-0.6 s on Track A and about 0.16 s on the
  small libraries, so V3 costs almost nothing over V1. (V3 was even faster
  than V1 on Track A. The generated C is about the same size, 156 KB at V1
  against 154 KB at V3, so this is unexplained and may be noise.) But on
  Track A, V3 proves 5 of 99 obligations, and on a3 and a5 it proves 0 of
  1 and 0 of 3. Kani took 2-15 s per edit (median 3.4 s) and proved
  functional properties: correct search results, agreement with `core`'s
  UTF-8 validator, the result range, and no panic, for bounded inputs.
  These numbers measure different guarantees and should not be read as
  "fastC proves 20x faster than Kani".
- **Cold caches** cost fastC 0-1.1 s more: nothing on a3 and a4, about
  0.3 s on Track A, and 1.1 s on a5, whose cold V3 build (1.3 s) is the
  slowest.
- **Compared with Rattle's published numbers** (not measured here, other
  machines): RattleProof reports 1.7-9.9 ms unproved incremental Rattle
  builds of Track A. That is about 100x faster than fastC's V1 here. It
  also reports a proved cold build of about 2,358 s through Bazel, against
  fastC's 0.7 s cold V3 here, but fastC's V3 proves far less. These are
  quoted for scale only; they are not a comparison.

### Not run, and why

- **Rattle.** There is no official binary (anthropics/rattle has no
  releases). A community-built x86_64 compiler for commit `3237c149`
  exists, and its hash matches four independent bootstraps reported on
  anthropics/rattle#13. It runs. But building any program needs the
  standard library's interface files, which come from the Bazel bootstrap
  (4-6 h and about 32 GiB of RAM per its README). That was not attempted,
  so there are no Rattle rows.
- **Prusti.** A nightly release (v-2026-11-27) installs without root and
  verified a toy crate, but it was not run on these fixtures; Kani was.
- **Proved Rust on Track A.** No Kani harness was written for Track A, so
  its proved column has fastC only.

### Track A port: what fastC made hard

Found while porting:

- A call with a constant argument, `pick(cast(u64, 4))` against
  `@requires(n > cast(u64, 0))`, is proven in a function that takes no
  address. In a function that does (`addrm(v)` for a local `Vec`), the
  same call stays "runtime" and blocks V3. The message also says the
  caller "reassigns a parameter" when it has none.
- The Power of 10 lints (function length, unbounded loops) are not applied
  to `mod` files in a project build. `fastc check` on the same file
  applies them.
- There is no `vec::set` (the port stores through push, swap and pop), no
  `u128`, no ordered map, and no enum payloads.
- A `Vec`'s length behind a `ref` is not modelled, so no index precondition
  over it can be proven. That is why 94 of 99 obligations stay runtime.

### Reproduce

```bash
cargo build --release -p fastc
export Z3_DIR=/path/to/dir/with/z3
# optional, isolated Kani (no root):
#   CARGO_HOME=/tmp/kani/cargo cargo install --locked kani-verifier --root /tmp/kani
#   CARGO_HOME=/tmp/kani/cargo RUSTUP_HOME=/tmp/kani/rustup KANI_HOME=/tmp/kani/kani cargo-kani setup
python3 -I benchmarks/cross-lang/latency/measure.py --out /tmp/latency --kani-home /tmp/kani
python3 -I benchmarks/cross-lang/latency/measure.py --summarize /tmp/latency/latency.csv
```
