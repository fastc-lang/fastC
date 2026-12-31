# fastC

[![CI](https://github.com/fastc-lang/fastC/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fastc-lang/fastC/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org/)
[![Documentation](https://img.shields.io/badge/docs-online-green.svg)](https://docs.fastc-lang.com)

**The language for software factories.**

*People own the specs. Agents build in parallel. The compiler checks every part.*

<!-- 2.0 launch draft. Gates before this text goes live: #263 (fastc plan), #264 (provenance), #232 (parallel agents, policy-enforced gate), #231 (incremental at scale), #50 (V3 default), #234 (verified-compiler wording must match what is proven on launch day). See the PR description. -->

fastC is a small C-like systems language for software that many AI agents build against specifications people own. A person writes and signs the spec; agents implement it in parallel, each in its own fork; the compiler checks every function against its spec before it merges, and records what it proved, what it assumed and who approved the spec. The same promise as always: *specify once, generate freely, verify independently.*

It compiles to readable C11 and refuses to run anything at build time. Capabilities (`fs.read`, `net.connect`, …) are typed function arguments, so a function with no capability arguments structurally cannot do I/O. Pre- and postconditions on public APIs are compile-time obligations. The goal for 2.0 is a compiler that is itself proven correct, down to machine code through the CakeML/Pancake backend ([#234](https://github.com/fastc-lang/fastC/issues/234)); that is a goal in progress, and fastC does not call its compiler verified until the end-to-end theorem is checked.

If the documentation site is unreachable, read the [guides and reference in this repository](documentation/docs/).

![demo](assets/demo.gif)

## Why fastC

A software factory needs work orders people own, interchangeable workers, independent stations, parallel lines, quality control the workers can't sign off themselves, and paperwork for every part. In fastC those are part of the language and toolchain:

| A factory needs | fastC provides | Status |
|---|---|---|
| Work orders people own | Spec files with `@implements`; `specs.lock` gate with signed approvals; `fastc plan` turns approved specs into claimable work orders | 1.4, 1.5; `fastc plan` planned 1.7 ([#263](https://github.com/fastc-lang/fastC/issues/263)) |
| Interchangeable workers | Any agent via MCP and the Agent Skill; `fastc guide` and `fastc verify`; the compiler, not the model, is the judge | 1.1; `guide`/`verify` 1.6 (unreleased) |
| Independent stations | Contracts at function boundaries and modular verification | 1.3 |
| Parallel lines | agentvfs forks or git worktrees, a shared proof cache, grite claims, a merge gate that re-runs V3 and `fastc spec check --since` | 1.6 (unreleased); policy-enforced gate planned 2.0 ([#232](https://github.com/fastc-lang/fastC/issues/232)) |
| Quality control | Spec gate, misleading-contract lints, `fastc mutate`, an adversarial corpus of gate-bypass attempts | 1.2 to 1.5; cheat rates planned 1.8 ([#188](https://github.com/fastc-lang/fastC/issues/188)) |
| Paperwork for every part | Verdicts, SBOM, capability baseline; assumptions ledger and proof bundles; certificates; provenance per function | 1.0 to 1.4; ledger and bundles planned 1.6, certificates 1.7, provenance 1.8 ([#264](https://github.com/fastc-lang/fastC/issues/264)) |
| A line you can trust | A verified compiler, proven to machine code through CakeML/Pancake | goal for 2.0 ([#234](https://github.com/fastc-lang/fastC/issues/234)); nothing proven yet |
| Line speed | Proof cache; incremental builds at scale | 1.1; at scale planned 2.0 ([#231](https://github.com/fastc-lang/fastC/issues/231)) |
| Worker safety | Capabilities, no build-time code, escape analysis and move semantics | 1.0, 1.5 |

The details, and what the factory does not promise, are in [Software factories](https://docs.fastc-lang.com/why/software-factories/).

Compared with the languages agents already write:

| | C | Rust | Zig | Go | **fastC** |
|---|---|---|---|---|---|
| Memory safety without GC | ✗ | ✓ | partial | ✗ (GC) | **partial**: checked bounds and overflow; since 1.5 references can't outlive their locals and heap memory has one owner (move semantics), so safe code has no known use-after-free ([THREAT_MODEL.md](THREAT_MODEL.md) hole 11); since 1.6 an `mref` is exclusive, so safe code can't alias a mutable reference (hole 15). Partial because the prelude and runtime are trusted, `unsafe` and FFI are outside the checks, and leaks are possible |
| No executable build scripts | ✓ | ✗ `build.rs` | ✗ `build.zig` | ✗ `cgo` | **✓** |
| Capability-typed I/O | ✗ | ✗ | ✗ | ✗ | **✓** |
| Compile-time contracts (`@requires` / `@ensures`, SMT-discharged) | ✗ | ✗ | partial | ✗ | **✓ (syntactic → interval → Z3 → runtime)** |
| Outputs portable C11 | is C | ✗ | ✗ | ✗ | **✓** |
| Vendor-first deps (no central registry) | N/A | crates.io | Zon | modules | **✓** |
| Sigstore / SLSA provenance | ✗ | ✗ | ✗ | ✗ | **✓ (enforced sha256 + cosign keyless + SLSA L3)** |
| Stripped binary (hello) | 33 KB | 341 KB | 50 KB | 2.4 MB | **53 KB** |
| Cross-compile, no sysroot setup | depends on toolchain | rustup per-target dance | ✓ (`zig cc`, 50+) | ✓ (`GOOS`/`GOARCH`) | **✓ (9 presets via `zig cc`, any C cross-toolchain via `--cc-override`)** |

Each row has a paragraph of context at [docs.fastc-lang.com/why/rubric](https://docs.fastc-lang.com/why/rubric/). The honest framing of which trade-offs fastC actually wins on (and which it loses) is in [docs/MANIFESTO.md](docs/MANIFESTO.md).

## Measured numbers

[Benchmarks](https://docs.fastc-lang.com/why/benchmarks/) on M3:

**Binary size, stripped** — the headline. fastC is in the C / Zig class, not Rust / Go:

| Lang | hello | sum | fib40 | mandelbrot | vs fastC |
|---|---|---|---|---|---|
| C | 33 KB | 17 KB | 17 KB | 33 KB | 0.3–0.6× |
| Zig | 50 KB | 50 KB | 50 KB | 50 KB | 0.95× |
| **fastC** | **53 KB** | **53 KB** | **53 KB** | **53 KB** | 1.0× |
| Rust | 342 KB | 341 KB | 341 KB | 342 KB | **6.4× larger** |
| Go | 2.4 MB | 2.1 MB | 2.1 MB | 2.1 MB | **40× larger** |

A fastC binary that does real work fits inside the cold-start budget of every container platform, every embedded device with ≥ 64 KB of flash, and every audit-by-disassembly workflow. Rust and Go binaries do not.

**Compile time + runtime** (snapshot 2026-05-22):

| Program | fastC compile | fastC runtime | C runtime (gcc -O2) |
|---|---|---|---|
| hello | 215ms | 1ms | 2ms |
| sum (1..1M loop) | 215ms | 3ms | 3ms |
| fib(40) | 217ms | 445ms | 354ms |
| mandelbrot 800×800 | 218ms | 63ms | 62ms |

fastC compile time is ~30–40% faster than Rust to a release binary. Runtime matches C on FP-heavy work; 26% slower on recursive integer (overflow-check cost).

For the inner edit/build/test loop, `fastc build --dev` swaps `cc -O2` for the fastest available C compiler at no-opt (`tcc` if installed, else `cc -O0`). Measured 252 ms → 160 ms on a hello project (36% faster) without tcc. With `tcc` on PATH the C step should be faster still, but that configuration is not yet benchmarked.

**Agent first-compile success** on T1 sum_array, 4 Ollama Cloud open-weight LLMs × N=3 trials per cell:

| Lang | GLM | Kimi | DeepSeek | Qwen |
|---|---|---|---|---|
| C | 3/3 | 3/3 | 3/3 | 3/3 |
| Rust | 3/3 | 2/3 | 2/2 | 2/2 |
| Zig | 3/3 | 2/2 | 3/3 | 0/2 |
| Go | 3/3 | 1/1 | TBD | TBD |
| **fastC** | **3/3** | **3/3** | **3/3** | **3/3** |

fastC matches or beats every other language on T1 — **once the cheatsheet shipped with the prompt is faithful**. An earlier run against an inaccurate cheatsheet scored 0/9; rewriting the cheatsheet around a verified worked example and a "common mistakes" inverse guide flipped the result to 12/12.

Sample size: 12/12 is four models × N=3 on one easy task. 3/3 per model is consistent with a true pass rate as low as 29% (95% Clopper-Pearson), C also scored 12/12, and the harness checks compilation, not output. It shows fastC is not harder to get compiling on a trivial task given a faithful cheatsheet; it does not show an advantage. See the [benchmark README](benchmarks/cross-lang/first-compile/README.md#sample-size-what-12-of-12-on-t1-does-and-does-not-show) for the details and the agent-efficiency (prove-loop) mode.

**Safety wedge** on T5 large_sum (sum 1..100000 without overflow warning), GLM N=3:

| Lang | compiled | correct | silently-wrong |
|---|---|---|---|
| C | 3/3 | 3/3 | 0 |
| Rust | 3/3 | 1/3 | 2 (silent integer wrap) |
| Go | 3/3 | 0/3 | 3 (silent integer wrap) |
| Zig | 0/3 | 0/3 | 0 (refused: signed `/` needs `@divTrunc`) |
| fastC | 0/3 | 0/3 | 0 (none compiled first try) |

Go silently wrapped 3/3; Rust 2/3. fastC and Zig shipped no silently-wrong binary, but only because no attempt compiled first try. That is a compile-success problem for fastC, not a safety win. The fastC row was corrected on 2026-12-19 to match the committed `results.csv` (T5, fastc, glm: 0/3); an earlier version of this table reported 3/3 without data in the repo to support it. N=3 is far too small to compare languages; see the benchmark README.

The scripts and golden data are in [`benchmarks/cross-lang/`](benchmarks/cross-lang/). Re-running the perf suite takes 30 seconds; the first-compile-success harness against the four Ollama models with a single key is ~$2 and ~30 minutes. See [`benchmarks/cross-lang/first-compile/`](benchmarks/cross-lang/first-compile/).

The [supply-chain side-by-side demo](examples/supply_chain_demo/) shows `cargo build` executing a malicious `build.rs` vs `fastc.toml` rejecting the same shape at parse time.

**Cross-compile, one flag.** `fastc build --target=<triple>` ships nine pre-wired presets via `zig cc` (aarch64/x86_64 × linux-musl/linux-gnu, aarch64/x86_64-macos, wasm32-wasi, riscv64-linux-musl, and since 1.4 x86_64-windows-gnu). One `brew install zig` and `fastc build --target=aarch64-linux-musl` produces a statically-linked ARM Linux binary, or `--target=wasm32-wasi` a `.wasm` for sandboxed runtimes. `--cc-override=<path>` swaps in a proprietary toolchain when needed. fastC emits portable C11, so any C cross-compiler in the world targets fastC binaries — we just default to the best one. See [docs/cross-compile.md](docs/cross-compile.md) and `fastc target list` for the live matrix.

**fastc-core launch set (stage 1.8 preview).** Five batteries-included modules ship in the prelude: `mod cli` (argv + flag parsing), `mod log` (debug/info/warn/error + structured kv pairs), `mod json` (encoder + a `find_int` decoder slice for top-level fields), `mod toml` (flat-table `find_int` / `find_bool` for config files), and `mod http` (`get_status` over a real TCP socket, gated on `CapNetConnect`). The integrated demo at [examples/launch_set_demo.fc](examples/launch_set_demo.fc) uses all five from a single program — CLI flags → TOML default → log → cap-typed HTTP call → JSON field extract. The packages for these modules in [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core) are thin facades over the prelude, installable with `fastc add`; see [fastc-core packages](#fastc-core-packages).

**SMT contract discharge (stage 2.1 preview).** `fastc compile --prove` runs every `@requires` / `@ensures` clause through a three-tier pipeline: a syntactic discharger (constant-fold + tautological-comparison detection, always on, no Z3 dependency) catches the free wins; an opt-in Z3 tier handles linear-integer tautologies under a deterministic per-obligation resource limit (the same verdict on every machine, whatever its load); anything tier-1 and tier-2 can't prove falls back to the existing runtime `fc_trap`. **Proven obligations cost zero at runtime.** The build emits a `discharge.json` per-obligation report listing proven/runtime/unknown counts plus tier. Z3-not-on-PATH degrades to runtime tier with a structured reason (no build break). See `examples/cli_demo.fc` for a working program with mixed proven and runtime clauses.

## Verification

fastC aims for the most practical correctness per millisecond, per megabyte and per dollar, so that even inexpensive models can produce code whose contracts are proven when the compiler gives precise feedback. Verification arrives **additively in 1.x minor releases**. **2.0** is the one planned breaking change: release builds will require every contract to be proven by default. See [DIRECTION.md](DIRECTION.md), [VERSIONING.md](VERSIONING.md) and what "proven" means in [THREAT_MODEL.md](THREAT_MODEL.md).

**What each proof gets you**, and what it does not, is one table: [What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/) ([source](documentation/docs/language/what-proofs-guarantee.md)). In short: a proven `@ensures` holds on every return, so callers can rely on it; a proven safety check can't trap and is removed from the C, so proofs make the binary faster; `@panics(never)` means no input meeting `@requires` can trap; V3 means every contract obligation is proven, and since 1.6 (RFC 0014) every safety check too, so no runtime trap is left in V3 code. No proof covers allocation failure, available stack space (a `@stack` bound holds only for its analysis build), FFI and `unsafe` code, the trusted base, or whether the contract says what you meant, nor termination unless it is proven (`@terminates`, `@decreases`). Since 1.6 `fastc prove` and `fastc verify` end with a "What this run guarantees" summary (`guarantees` in JSON).

| Feature | What it gives an agent | Status |
|---|---|---|
| `fastc prove` / `fastc obligations` with stable `PO-` IDs | A list of exactly what remains to prove | **1.1** |
| Bit-precise integer reasoning | Proofs that hold for the C the compiler actually emits | **1.1** |
| Counterexamples and Z3-verified repair suggestions | Concrete inputs that break a contract, plus a checked fix | **1.1** |
| Path-sensitive verification (`if`/`else`, multiple returns, guarded calls) and an interval tier | Ordinary branching code proves without hand-holding | **1.1** |
| Verification levels V0–V3 (`[verification]`, `@verify(V3)`) | A build policy: `release = "V3"` means every contract obligation is proven or the build fails (since 1.6, every safety check too: no runtime trap left, RFC 0014) | **1.1** |
| Function-level proof cache; `fastc diff --deny-weakening` | Fast re-proving; weakened contracts are caught in review | **1.1** |
| MCP `prove` tool and an Agent Skill (`skills/fastc`) | The prove → counterexample → fix loop, for agents | **1.1** |
| Refinement types, `@assert`, loop invariants, ghost code | `type Port = u16 where self > 0`, at zero runtime cost when proven | **1.2** |
| `fastc mutate` and `fastc review` | Find specs that prove the wrong thing; one manifest of every contract a reviewer must read | **1.2** |
| Modular verification: callers use callee `@ensures`; proven overflow, division, bounds and entry checks removed from the C | Proofs make the binary faster, not just safer | **1.3** |
| Deterministic proof budget (Z3 `rlimit`), `fastc doc` and the MCP `stdlib` tool, V3 verdicts over MCP | V3 results don't depend on machine load; agents look up the stdlib instead of guessing | **1.3** |
| Inspectable `res` / `opt` (`if let ok(v)`, `is_ok`, `unwrap_or`), usable in contracts | Error handling that agents and the verifier both understand | **1.3** |
| Differential soundness harness (checks kept vs removed, under UBSan), nightly in CI | Tested evidence (not a proof) that a removed check would never have fired | **1.3** |
| Spec files (`.fcs`) with `@implements`, spec-change approval gate | One durable spec, many implementations; weakened specs need sign-off | **1.4** ([#24](https://github.com/fastc-lang/fastC/issues/24), [#62](https://github.com/fastc-lang/fastC/issues/62)) |
| Slice length `s.len`, shifts and bitwise operators in the verifier; constants evaluated at compile time | Slice bounds checks proven and removed; overflowing constants rejected | **1.4** |
| Language server: hover with contracts and proof status, verified `@requires` quick fixes, spec-file navigation | Proof results where you edit | **1.4** |
| Misleading-contract lints (MC001–MC007), spec strength in `fastc review`, FFI and `unsafe` reach in `explain`/`review`/`caps` | Catch contracts that prove the wrong thing; see every trust assumption | **1.4** |
| Windows output (MSVC, clang-cl, mingw); `fastc sbom`, `fastc caps --baseline`, `fastc cache`, pre-commit hooks; variadic C calls and `null(T)` | Runs where your users are; supply-chain and capability gates in CI | **1.4** |
| `@panics(never)` proven (no path can trap) and `@example` checked against the spec; `fastc test` | No abort on any input meeting `@requires` (assuming allocation, stack, FFI); examples the spec must pin down; tests that run in isolation | **1.5** |
| Escape analysis and move semantics for owning values; raw memory behind `unsafe` | No known use-after-free or double free in safe code | **1.5** |
| Signed spec approvals (`[specs] approvers`), the gate's own settings under approval, unimplemented specs fail the build | Spec changes attributable to a person; the gate can't relax itself | **1.5** |
| Soundness nets: fault injection (67/72 caught), 112-case adversarial corpus, gcc/clang/zig differential with a VIR reference evaluator, caches keyed on the solver | Evidence the verifier catches its own bugs, published in `docs/soundness-record.md` | **1.5** |
| Standard library: integer formatting/parsing, `HashSet`, `Deque`, TCP server (`CapNetListen`), CSV | Everyday programs without FFI | **1.5** |
| Sum types and `match`, character and array literals, constant tables, sub-slices, compact function bodies | The syntax a self-hosted compiler needs; tagged unions the verifier understands | **1.6** |
| V3 leaves no runtime trap (RFC 0014); proven suggestions and `fastc fix --v3`; adaptive solver effort; container lengths, state behind references and specs over vectors and strings modelled | V3 code can't meet its contract by aborting; honest programs reach V3 with less rework | **1.6** |
| Termination (`@decreases`, `@terminates`), allocation claims (`@alloc(none)`, `@alloc(bounded)`, fallible `try_` APIs), static stack bounds (`fastc stack`, Linux x86-64 analysis build) | Total correctness where termination is proven; no allocation, or no growth, where claimed | **1.6** |
| Bounded quantifiers, contracts that call predicates and pure functions, IEEE floats modelled bit-precisely, `untrusted(T)` with validators, exclusive `mref` | Richer contracts that are still proven exactly; peer data can't steer code before it is validated | **1.6** |
| Assumptions ledger, proof bundles and `fastc recheck`, cvc5 portfolio and cross-check, "What this run guarantees", build provenance (`fastc why`) | Every verdict says what it rests on, and anyone can re-run its SMT queries | **1.6** |
| Soundness nets: fault injection (139/144 caught, every fault that can change a verdict), adversarial cases for each 1.6 feature; VIR semantics machine-checked in Rocq and HOL4, a Pancake backend for the integer core | Evidence the verifier catches its own bugs; first stages of the verified compiler (nothing about the compiler's output is proven yet) | **1.6** |
| `fastc guide`, `fastc verify`, `fastc plan` and telemetry; `fastc search` and packages in a repository subdirectory; pinned Git dependencies; hardened release builds; module-by-module check and prove | Shorter agent loops; reproducible dependencies; fast rebuilds at 100K lines | **1.6** |

See it work: [examples/showcase/agent-bug](examples/showcase/agent-bug), an agent-written frame parser whose `u32` overflow `fastc prove` finds with the exact input (fastC's `+` traps where C's wraps, since 1.6), while the same C compiles cleanly and overflows the heap.

The design borrows ideas, not code, from Anthropic's research language [Rattle](https://github.com/anthropics/rattle): obligations as an API, verification levels, separate specifications and a published threat model. fastC is not affiliated with Anthropic. All milestones: [github.com/fastc-lang/fastC/milestones](https://github.com/fastc-lang/fastC/milestones).

## Quick Start

You need Rust 1.89+ and a C compiler (`cc`, `gcc` or `clang`; on Windows, since 1.4, MSVC `cl`, `clang-cl`, `clang` or mingw-w64 `gcc`, see [Windows](documentation/docs/getting-started/installation.md#windows)). [Z3](https://github.com/Z3Prover/z3) is optional and used by `fastc prove`; it is found on `PATH` or through `FASTC_Z3`.

```bash
# Install
git clone https://github.com/fastc-lang/fastC.git
cd fastC
cargo install --locked --path crates/fastc

# Scaffold a project and run it (prints "Hello from my_project!")
fastc new my_project
cd my_project
fastc run

# Type-check, then see which contracts still need work and prove them
fastc check src/main.fc
fastc obligations --unresolved
fastc prove                     # proves contracts with Z3; exits 1 on a counterexample

# Or compile a single file to C yourself
echo 'fn main() -> i32 { return 0; }' > hello.fc
fastc compile hello.fc -o hello.c    # also writes fastc_runtime.h next to hello.c
cc hello.c -o hello && ./hello && echo OK

# Add a vendored dependency — shows capabilities + content hash before writing
# (a package in a directory of a repository; `--path` is available since 1.6)
fastc add https://github.com/fastc-lang/fastc-core --path packages/sqlite --name sqlite
# Records sha256 in fastc.toml + fastc.lock; subsequent builds verify the
# fetched cache against that hash and fail loudly on any drift.
```

Coding agents: `claude mcp add fastc -- fastc mcp` connects Claude Code to the fastC MCP server. Setup for Codex CLI, Gemini CLI, VS Code, Cursor and OpenCode is in [docs.fastc-lang.com/cli/mcp](https://docs.fastc-lang.com/cli/mcp/).

## Status

**fastC 1.6 is the current release.** It adds sum types and `match` and the rest of the syntax a self-hosted compiler needs, a V3 that leaves no runtime trap, proven termination and allocation claims, IEEE floats the verifier models, text types, untrusted data with validators, an assumptions ledger with re-checkable proof bundles, and agent tooling (`fastc guide`, `fastc verify`, `fastc plan`) to 1.5 ([CHANGELOG.md](CHANGELOG.md) lists every change, including the stricter checks); more verification arrives in later 1.x minors ([DIRECTION.md](DIRECTION.md)). Stages 0.1 through 2.1 are shipped: capability-typed I/O with fabrication check + `caps.json` artifact, vendor-first dependencies pinned by sha256, release binaries signed with cosign (keyless) and covered by SLSA provenance, built-in prelude modules for `cli`, `log`, `json`, `toml`, `http`, `time`, `base64`, `uuid`, `crypto` and `regex`, installable `fastc-core` packages (SQLite bindings, plus thin packages over each prelude module; see [fastc-core packages](#fastc-core-packages)), cross-compilation to eight targets via `zig cc`, three-tier contract discharge (syntactic + Z3 + runtime), `[workspace]` manifest with per-member incremental, closures with literal captures, compiler-binary reproducibility, full v1.3 annotation surface (`@mem` / `@panics` / `@purity` / `@complexity`), module-level mandatory headers, `fastc fix` / `context` / `diff` / inline `test { }` blocks / unified JSON diagnostic envelope. **950+ tests pass** across the workspace, and CI enforces them on Linux, macOS and Windows. The precise meaning of every guarantee, the trusted components and the known holes are in [THREAT_MODEL.md](THREAT_MODEL.md).

The v1.0 stability commitment is documented in [docs/v1.0.md](docs/v1.0.md); the slice-by-slice history is in [docs/roadmap.md](docs/roadmap.md).

## fastc-core packages

Twelve packages live in one repository, [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core), one per directory (`packages/<name>/`; until December 2026 each was its own `fastc-core-<name>` repository). Each package's `src/lib.fc` contains code that a CI job builds with the latest fastC release (a check fails the build if `src/lib.fc` is only comments). They come in two kinds:

- **`sqlite` is a real package.** It is not in the prelude: `fastc add` it to get FFI bindings to the system libsqlite3 with a contract-checked safe layer.
- **The other eleven are facades over the prelude.** The implementation lives in the compiler's built-in prelude, so any program can `use json::*` and so on with no dependency. The package re-exports that module (wrapping the functions that take a capability, so `fastc add` reports the capability) so it can be added, pinned by commit and sha256, and imported under its own name. Moving the implementations out of the prelude into these packages is tracked in [#65](https://github.com/fastc-lang/fastC/issues/65).

The [package index](documentation/docs/ecosystem/packages.md) is a reviewed list, not a registry. Since 1.6, run `fastc search json` offline and `fastc add json` to pin the listed commit and directory. `fastc add` still takes a git URL, e.g. `fastc add https://github.com/fastc-lang/fastc-core --path packages/json` (or `https://github.com/fastc-lang/fastc-core#packages/json`), then `mod fastc_core_json;`. `fastc.lock` records the repository commit, the directory and the SHA-256 of that directory only. Directory dependencies are available since 1.6. With fastC 1.5, clone fastc-core and use a path dependency (`fastc-core-json = { path = "../fastc-core/packages/json" }`). On fastC 1.3, `--name` is required because a module name cannot contain `-`; from 1.4 the default name works, a dependency's `[build] link_libs` is passed to the linker (so `fastc-core-sqlite` needs no `--cflags=-lsqlite3`), and `fastc add` shows the libraries a package links. None of the packages has been through the audit cycle in [docs/ecosystem.md](docs/ecosystem.md) yet. *Correction (2026-12-19): this section previously described all eleven as shipping preview packages; until 0.2.0 their `src/lib.fc` files were comments only.*

## Testing

The harness scripts in `scripts/` wrap the underlying `cargo test` so one command runs the whole suite with colorized output:

```bash
bash scripts/test.sh           # full: build + tests + format + examples smoke
bash scripts/test.sh quick     # ~20s — unit + integration only
bash scripts/test.sh ci        # mirror what CI runs (fmt + clippy + tests)
bash scripts/check.sh          # alias for `test.sh ci` — pre-PR check
bash scripts/bench.sh          # cross-language benchmark suite
```

See [`scripts/README.md`](scripts/README.md) for what each mode covers.

## Documentation

- [**Why fastC**](https://docs.fastc-lang.com/why/) — rubric, benchmarks, FAQs.
- [**Getting Started**](https://docs.fastc-lang.com/getting-started/) — installation, first project.
- [**Language Guide**](https://docs.fastc-lang.com/language/) — type system, syntax, idioms.
- [**C Interop**](https://docs.fastc-lang.com/c-interop/) — calling C, exposing fastC APIs to C.
- [**CLI Reference**](https://docs.fastc-lang.com/cli/) — every command and flag.

## Editor support

Install the language server: `cargo install --path crates/fastc-lsp`. Wire it up to your editor; see [Editor Setup](https://docs.fastc-lang.com/getting-started/editor-setup/). Besides compile errors, it proves the open file in the background and shows each function's contracts and their proof status on hover, disproved obligations with their counterexample as warnings, and the compiler's fix-its and Z3-verified `@requires` repairs as Quick Fixes (since 1.4); see [Language Server](https://docs.fastc-lang.com/getting-started/language-server/).

### Agent Skill

[`skills/fastc/`](skills/fastc/SKILL.md) is an Agent Skill (a `SKILL.md` with YAML frontmatter that skill-aware agents load on demand) that teaches an agent to write fastC and to run the proof loop (`fastc prove --output-format json`, read each counterexample, fix the code or add the suggested `@requires`, and never weaken a contract without asking). To use it in Claude Code, copy the directory into your project's or your user skills folder:

```bash
mkdir -p .claude/skills && cp -r skills/fastc .claude/skills/      # this project
mkdir -p ~/.claude/skills && cp -r skills/fastc ~/.claude/skills/  # every project
```

CI runs `scripts/check_skill.py`, which compiles every fastC snippet in the skill and checks every `fastc` command and flag it mentions against `--help`.

## FAQ

### What is fastC?

fastC is a systems language for verifiable AI-generated software. It has capability-typed I/O, mandatory contracts and zero executable build scripts. It compiles to portable, readable C11, ships 53 KB stripped binaries, and is built for a world where most code is written by an AI agent and reviewed by a human. It is MIT-licensed. 1.6 is the current release; more verification arrives in later 1.x minors, and 2.0 makes proofs the default for release builds.

### What is the verification roadmap, and what is fastC 2.0?

Verification features arrive in **1.x minor releases**, without breaking 1.x programs. They aim for the most practical correctness per millisecond, per megabyte and per dollar:
- proof obligations as a first-class API (`fastc prove --json`), with counterexamples and verified repair suggestions
- bit-precise integer reasoning
- verification levels V0–V3
- refinement types, loop invariants and ghost code
- separate specification files

**fastC 2.0** is the one planned breaking change: release builds require every contract to be proven by default, with an explicit opt-out. Versions are MAJOR.MINOR ([VERSIONING.md](VERSIONING.md)); the direction is in [DIRECTION.md](DIRECTION.md); progress is on the [milestones](https://github.com/fastc-lang/fastC/milestones).

### How does fastC relate to Anthropic's Rattle?

[Rattle](https://github.com/anthropics/rattle) is Anthropic's research language, also designed for code that AI agents write and machines check. It goes much further on proof strength, with dependent types and a backend verified down to x86 machine code. That comes at a cost: x86-64 Linux only, a multi-hour bootstrap with 32 GiB of RAM, and a research preview that is not maintained. fastC 2.0 borrows several of Rattle's ideas, but none of its code, and keeps fastC's own trade-offs: portable C11, eight targets, low resource use, and an actively maintained project.

### What does "proven" mean in fastC?

A proven contract holds on every execution that reaches it (partial correctness), assuming the components listed as trusted in [THREAT_MODEL.md](THREAT_MODEL.md): the compiler, the C toolchain, the runtime header, and Z3 when `--prove` is used. Its runtime check is removed, and callers' proofs may assume it. Unproven contracts keep a runtime check that aborts on violation. The threat model also lists the known holes; [What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/) maps every kind of proof to its outcome and limits.

### What does "agent-first" (or "agent-friendly") mean?

An agent-first language is designed around the fact that the modal author of code is now a stochastic model, not a careful human. fastC is agent-first in four concrete ways: a function's signature declares its capabilities, contracts, purity, and complexity, so an agent can read what a function may do without reading its body; diagnostics are one structured JSON envelope instead of prose to parse; the toolchain speaks Model Context Protocol (MCP) natively via `fastc mcp`; and the compiler refuses whole classes of mistake rather than miscompiling them. The compiler is the only deterministic step between a stochastic author and a stochastic reviewer.

### What are capabilities in fastC?

The authority to do I/O is a typed value passed as a function argument, not ambient. Capabilities like `CapFsRead`, `CapNetConnect`, and `CapProcSpawn` are a finite, named set, minted only in `main` via `caps::init()` and flowed downward through call arguments. A function whose signature carries no capability structurally cannot read files, open sockets, or spawn processes — the compiler refuses the call. This turns "can this code exfiltrate data?" into a signature-reading exercise. See [docs.fastc-lang.com/language/capabilities/](https://docs.fastc-lang.com/language/capabilities/).

### What are contracts in fastC?

Contracts are pre- and postconditions — `@requires` and `@ensures` — that fastC treats as compile-time obligations on public APIs, discharged through three tiers: a syntactic pass proves the free cases, Z3 proves linear-integer tautologies under a deterministic per-obligation resource limit, and anything unproven falls back to a runtime `fc_trap`. Proven obligations cost zero at runtime. See [docs.fastc-lang.com/language/contracts/](https://docs.fastc-lang.com/language/contracts/).

### Does fastC work with Claude, Cursor, Copilot, and other AI coding tools?

Yes. fastC ships `fastc mcp`, a Model Context Protocol server that exposes the compiler's structured artifacts — capabilities, contracts, diagnostics, and the module graph — to Claude Code, Cursor, Codex, and any MCP-capable agent. Agents read `fastc explain --json` and `fastc context` instead of text-parsing compiler output, and `fastc fix` applies the compiler's own fix-it hints. See [docs.fastc-lang.com/cli/](https://docs.fastc-lang.com/cli/).

### How does fastC compare to Rust, Zig, C, C++, Go, Python, and TypeScript?

fastC is the only language that combines capability-typed I/O, mandatory contracts, zero executable build scripts, vendored dependencies with enforced provenance (sha256 + cosign + SLSA L3), and a CI-enforced compile-time budget. Rust wins on borrow-checked safety and ecosystem; Zig wins on cross-compilation and C interop; C and C++ win on ubiquity and maturity but are unsafe by default; Go wins on goroutines but ships 2.4 MB binaries with a GC; Python and TypeScript win on ecosystem and agent familiarity but are interpreted/managed and carry the PyPI/npm install-script threat model. fastC's niche is small, safe, native binaries an agent writes and a human audits. Side-by-side tables are at [www.fastc-lang.com/compare/](https://www.fastc-lang.com/compare/).

### Why not just use opinionated Rust (cargo-vet, no proc macros, no `build.rs`, no async)?

Opinionated Rust is a moving target negotiated with a 150K-crate ecosystem that already chose differently. Even with strict project policy, you still inherit Rust's compile times, monomorphization fan-out, lifetime-annotation tax, and a stdlib that grew up around `Box<dyn>` and async. fastC is not "Rust minus features" — it is a smaller language designed *from the start* around four properties Rust cannot retrofit without breaking its ecosystem: (1) capabilities as typed function arguments, not ambient authority; (2) mandatory contracts on public APIs; (3) a package system with no executable build steps and no central registry, only content-hashed vendored deps; and (4) a compile-time budget enforced in CI. If your team can credibly enforce all of that on top of Rust forever, you should — Rust is a fine language. fastC is for the case where you cannot, or where you want the enforcement to come from the language rather than the policy.

### Is fastC production ready?

fastC is v1.0 feature-complete with 950+ tests, an MIT license, and Sigstore + SLSA L3 provenance on releases. The 1.x language grows additively, apart from the stricter checks each release lists in [CHANGELOG.md](CHANGELOG.md); 2.0 freezes the grammar. The `fastc-core` standard library is not: eleven modules work through the prelude (six since 1.0, base64 and uuid since 1.1, crypto-primitives and regex since 1.2, csv since 1.5), their packages in [fastc-core](https://github.com/fastc-lang/fastc-core) are thin facades over the prelude, sqlite is a separate FFI package, and none has been audited yet ([#65](https://github.com/fastc-lang/fastC/issues/65)). The three-tier contract discharge (stage 2.1) ships with an opt-in Z3 tier; bit-precise integer reasoning, counterexamples and refinement types are the 1.x verification work ([DIRECTION.md](DIRECTION.md)). Async/await (stage 2.3) is deferred.

More on the design rationale — C interop and safety defaults — lives at [docs.fastc-lang.com/why/](https://docs.fastc-lang.com/why/).

## Contributors

fastC is developed in the open. Every planned item is a public issue with context, file pointers and acceptance criteria, organised by [milestone](https://github.com/fastc-lang/fastC/milestones) and by `area:` label.

**Outside pull requests are welcome now.** Start with an issue labelled [`good first issue`](https://github.com/fastc-lang/fastC/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) or [`contributor-ready`](https://github.com/fastc-lang/fastC/issues?q=is%3Aissue+is%3Aopen+label%3Acontributor-ready), and claim it by commenting before you start. You are also welcome to:
- follow and comment on issues; design feedback is especially valuable on anything labelled `verification` or `research`;
- try fastC and report bugs, confusing errors or documentation gaps;
- propose language changes as [RFCs](docs/rfcs/), checked against [DIRECTION.md](DIRECTION.md).

How to work on the code, run the tests and propose changes is in [CONTRIBUTING.md](CONTRIBUTING.md). Contributors are credited in the CHANGELOG and on the [organisation page](https://github.com/fastc-lang).

## License

MIT. See [LICENSE](LICENSE).

---

<p align="center">
  <a href="https://github.com/fastc-lang/fastc">GitHub</a> ·
  <a href="https://docs.fastc-lang.com">Documentation</a> ·
  <a href="https://github.com/fastc-lang/fastc/issues">Issues</a>
</p>
