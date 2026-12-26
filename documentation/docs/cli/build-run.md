# Build and Run Commands

The `build` and `run` commands provide a complete workflow for compiling and executing FastC programs.

## Build Command

Build a project using its `fastc.toml` configuration.

V3 requires the configured SMT solver even if no query needs it (since 1.6). Install Z3 on `PATH` or point `FASTC_Z3` at its executable. Modes using cvc5 also accept `FASTC_CVC5`. See [solver selection](prove.md).

### Usage

```bash
fastc build [OPTIONS]
```

### Options

| Option | Description |
|--------|-------------|
| `--release` | Build with optimizations, at the `[verification] release` level: V3 by default since 2.0 (unreleased, #50), so every obligation and safety check must be proven; the error says how many remain and points to `fastc fix --v3`. Opt out with `release = "V2"` or `allow_runtime_checks = true`. Since 1.6 a release build fails while any function in `src/` is marked [`@stub`](../language/annotations.md#stub) |
| `--keep-checks` | Keep proven runtime checks in generated C at the selected verification level |
| `--level <LEVEL>` | Verification level `V0`..`V3`, overriding `[verification]`. See [verification levels](prove.md#verification-levels) |
| `--prove-rlimit <N>` | Z3 resource limit per proof obligation, overriding `[verification] prove_rlimit` (default 10000000). Deterministic: decides every verdict. Also on `fastc run` |
| `--prove-rlimit-max <N>` | Ceiling of adaptive effort (since 1.6): an `unknown` obligation is retried at 4x and 16x the limit up to it, overriding `[verification] prove_rlimit_max` (default 16 x the limit). Also on `fastc run` |
| `--prove-timeout-ms <MS>` | Wall-clock safety net per obligation, overriding `[verification] prove_timeout_ms` (default 60000). See [Proof budget](../language/contracts.md#proof-budget). Also on `fastc run` |
| `--solver <SOLVER>` | Since 1.6: `z3`, `cvc5`, `portfolio` or `cross-check`, overriding `[verification] solver` (default `z3`). See [Solvers](prove.md#solvers). Also on `fastc run` |
| `-o, --output <DIR>` | Output directory (default: `build`) |
| `--cc` | Also compile C to executable |
| `--compiler <CC>` | C compiler to use (default: `cc`; on Windows the first of `cl`, `clang-cl`, `clang`, `gcc` on `PATH`, since 1.4). `cl` and `clang-cl` get MSVC-style flags (`/std:c11 /utf-8`, `/O2` or `/Od /Z7`) |
| `--cflags <FLAGS>` | Additional C compiler flags |
| `--dev` | Fast edit/build loop: `tcc` when installed, else `cc -O0` |
| `--target <TRIPLE>` | Cross-compile (e.g. `aarch64-linux-musl`, `wasm32-wasi`) with `zig cc`; see [Target](target.md) |
| `--cc-override <PATH>` | Use this C compiler instead of `zig cc` for `--target` |
| `--reproducible` | Embed only basenames in `#line` directives, so the C is byte-identical across checkout directories |
| `--bundle <DIR>` | Since 1.6: write a proof bundle of the build's verdict (every SMT query, its answer, the solver, a hashed manifest) to `DIR`, for [`fastc recheck`](recheck.md). Skips the build cache |
| `--timing` / `--timing-output <PATH>` | Since 1.6: per-pass timing JSON, the C compiler's work included (`cc`) |
| `-h, --help` | Print help |

### Release hardening (since 1.6)

`fastc build --release --cc` prints the C command and requests hardening by default.
A plain `--release` build still stops after generating C unless you select a C compilation option.

| Toolchain | Extra release flags |
|---|---|
| GCC or Clang on Linux | `-fstack-protector-strong -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3 -fPIE -pie -Wl,-z,relro,-z,now -fstack-clash-protection` and `-fcf-protection` on x86 |
| GCC or Clang on macOS | `-fstack-protector-strong -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3 -fPIE -pie` and `-fcf-protection` on Intel |
| MSVC or clang-cl | `/GS /guard:cf /link /DYNAMICBASE /HIGHENTROPYVA /CETCOMPAT` |
| tcc | None |

If the hardened command fails but the ordinary release command succeeds, fastC retries groups of flags and warns about any it skips. A compiler can also silently ignore flags. Check the final binary if you depend on a particular mitigation.

The two settings below are independent. This example disables extra compiler flags while keeping release optimization (`-O2` or `/O2`) and asks fastC to emit proven checks in every build.

```toml
[build]
hardening = false
kept_checks = true
```

For one build, use `fastc build --release --cc --keep-checks`. By default V2 and V3 remove proven guards. Keeping them restores checks such as contract failures and overflow traps in the C. Verification still uses the ordinary lowered program, including for V3 and `@panics(never)`. V0 still skips user contracts. The C optimizer may remove redundant checks.

### Examples

```bash
# Basic build (generates C only)
fastc build

# Build with C compilation
fastc build --cc

# Release build
fastc build --cc --release

# Use clang
fastc build --cc --compiler clang

# Add warnings
fastc build --cc --cflags "-Wall -Wextra"
```

### Build Output

```
No dependencies to fetch.
Compiling: /path/to/project/src/main.fc (verification V2)
  Contracts: 3 proven, 1 runtime, 0 unknown, 0 disproved
  Wrote: build/main.c
  Wrote: build/main.h
  Assumptions (2, see build/assumptions.json):
    package app: 1 extern_call, 1 runtime_check
FastC compilation complete.
```

Since 1.6 (#183), every build writes `build/assumptions.json`, the [assumptions ledger](assumptions.md) of its verdict: the extern functions, `unsafe` code, obligations left to runtime checks and lower-level callees it rests on, per package. A build-cache hit restores the same file. The summary line is printed when there is anything to list.

With `--cc --release`:

```
Compiling C code with cc...
  cc build/main.c -o build/main -O2 -DNDEBUG -ffp-contract=off -lm -fstack-protector-strong -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3 -fPIE -pie -Wl,-z,relro,-z,now -fstack-clash-protection -fcf-protection
  Wrote: build/main
C compilation complete.
```

### Translation units and the object cache

*Since 1.6, RFC 0015 phase 3, #231.* A dev build (without `--release`) also writes the program split into translation units, in `build/main.units/`: a shared header (`main_units.h`: the includes and every type), one `.c` per source file (`u_<stem>.c`: the entry file, each module file, the prelude) holding the functions lowered from it, with their `#line` directives, after declarations of the buffers, constants and functions they use (since 2.0, so a signature edit compiles again only the units that define or call the function), and `fc_data.c`, which defines the `bytes("...")` buffers and the runtime's process-wide state (program arguments, the random generator) once for all units. `build/main.c` is still written, the whole program in one file.

With `--cc`, each unit is compiled to an object on its own and the objects are linked. Objects are cached in `.fastc/cache/obj/`, keyed by the unit's text, the shared and runtime headers, the files in `[build] include_dirs`, the compiler (path, size, modification time), its arguments and the unit's path; units are compiled in parallel (`FASTC_CC_JOBS`, default the available parallelism up to 16). After an edit only the units whose text changed are compiled again; when nothing changed, the link is skipped too:

```
Compiling C code with cc: 1 of 203 unit(s)...
  cc -c -g -O0 -ffp-contract=off build/main.units/u_m0100.c
  Linking 203 object(s)
  cc [203 objects] -o build/main -g -ffp-contract=off -lm
  Wrote: build/main
C compilation complete.
```

The program is the same as the single file compiled whole. The functions the single file makes `static` (all but a library's interface, see [exposing an API](../c-interop/exposing-api.md)) are called across units, so there they have external linkage with hidden visibility (`FC_UNIT_INTERNAL`): the link makes them local, and a shared library the program loads can't bind to them. Every `bytes("...")` buffer still has one definition. Each unit and the link get the same floating-point flags as the single file (`-ffp-contract=off`, `/fp:precise`). Only an executable (`src/main.fc`) is split: a library's C is the single file, whose only external symbols are its interface. A cross build (`--target`) compiles the single file too. `--release` compiles the single file, so `-O2` can inline across modules. `fastc cache info` lists the object cache as `objects`; `fastc cache clean --build` empties it.

### Builds from records (2.0)

*RFC 0015 phase 4, #231.* A build checks, proves and lowers only the modules an edit touched: after a successful build, each module's obligations and C are recorded under `.fastc/cache/queries/`, and a later build takes every module whose text and whose dependencies' interfaces are unchanged from its record. A body edit rebuilds its module; a contract or signature edit, its module and the modules that may call it; a type edit, everything. What the build writes (the C, the units, the assumptions) and the program it builds are the same as a clean build's; `FASTC_INCREMENTAL=0` turns records off. `fastc build --timing` shows which modules came from their records (`build(<module>)` entries that hit) and each pass's wall and CPU time.

**Experimental: `fastc daemon`** (Unix). Start `fastc daemon` in a project.
It stays in the foreground until `fastc daemon --stop`. Run
`FASTC_DAEMON=1 fastc check src/main.fc` or `FASTC_DAEMON=1 fastc build`
in a second terminal. The daemon uses your working directory, environment
and terminal for each request. It retains decoded records and unchanged
module files between requests. With `--cache-dir` or when no daemon is
listening, the client runs the command locally.

## Run Command

Build, compile, and run the project in one step.

### Usage

```bash
fastc run [OPTIONS] [-- <ARGS>...]
```

### Options

| Option | Description |
|--------|-------------|
| `--level <LEVEL>` | Override the project verification level for this run (V0 to V3) |
| `--release` | Build with optimizations |
| `--dev` | Fast edit/build loop, as for `build` |
| `--compiler <CC>` | C compiler to use (default: `cc`; on Windows the first of `cl`, `clang-cl`, `clang`, `gcc` on `PATH`, since 1.4). `cl` and `clang-cl` get MSVC-style flags (`/std:c11 /utf-8`, `/O2` or `/Od /Z7`) |
| `--cflags <FLAGS>` | Additional C compiler flags |
| `--target <TRIPLE>` / `--cc-override <PATH>` | Cross-compile, as for `build` |
| `--prove-rlimit <N>` / `--prove-timeout-ms <MS>` | Proof budget, as for `build` |
| `<ARGS>...` | Arguments passed to the program |
| `-h, --help` | Print help |

### Examples

```bash
# Build and run
fastc run

# Release mode
fastc run --release

# Pass arguments to program
fastc run -- arg1 arg2 arg3

# Use clang with warnings
fastc run --compiler clang --cflags "-Wall"
```

### Run Output

```
No dependencies to fetch.
Compiling: /path/to/project/src/main.fc (verification V2)
  Contracts: 3 proven, 1 runtime, 0 unknown, 0 disproved
  Wrote: build/main.c
  Wrote: build/main.h
FastC compilation complete.
Compiling C code with cc...
  Wrote: build/main
C compilation complete.
Running: build/main
---
Hello, FastC!
---
```

`fastc run` exits with the program's exit code. A non-zero code is also printed (`Program exited with code: 3`). If the program is killed by a signal, `fastc run` exits with 128 plus the signal number, for example 134 when a runtime check or a contract fails and the program aborts.

## Compiler Flags

### Debug Mode (Default)

- `-g` - Debug symbols
- `-O0` - No optimization

### Release Mode (`--release`)

- `-O2` - Optimization level 2
- `-DNDEBUG` - Disable assertions

### Common Custom Flags

```bash
# Enable all warnings
fastc run --cflags "-Wall -Wextra -Wpedantic"

# Treat warnings as errors
fastc run --cflags "-Werror"

# Link additional libraries
fastc run --cflags "-lpthread -lssl"

# Specify C standard
fastc run --cflags "-std=c11"
```

## Fetch Command

Fetch dependencies without building:

```bash
fastc fetch
```

This downloads dependencies specified in `fastc.toml` and updates `fastc.lock`.
Since 1.6, Git dependencies need a commit or content hash before
fetching. Run [`fastc lock`](lock.md) to record missing pins.

### Output

```
Fetching dependency: mylib
  Fetched to: /home/user/.cache/fastc/deps/mylib/abc123
Updated fastc.lock
Dependencies fetched successfully.
```

## Build Directory Structure

After `fastc build`:

```
project/
├── fastc.toml
├── fastc.lock          # Created after fetch
├── src/
│   └── main.fc
└── build/
    ├── main.c          # Generated C code
    ├── main.h          # Generated header
    └── main            # Executable (with --cc)
```

## Environment Variables

| Variable | Description |
|----------|-------------|
| `FASTC_RUNTIME` | Path to runtime headers |
| `CC` | Default C compiler (used if --compiler not specified) |

### Example

```bash
export FASTC_RUNTIME=/opt/fastc/runtime
export CC=clang
fastc run
```

## Troubleshooting

### "fastc_runtime.h: No such file or directory"

The runtime header is built into `fastc` and written to `build/` next to the generated C, so this only happens with binaries from releases up to `v1.0.0-rc.1`, or when `FASTC_RUNTIME` points at a directory without `fastc_runtime.h`. Upgrade `fastc`, or unset `FASTC_RUNTIME` (set it only to use a customised runtime).

### "cc: command not found"

Install a C compiler:

```bash
# Ubuntu/Debian
sudo apt install gcc

# macOS
xcode-select --install

# Or specify a different compiler
fastc run --compiler /usr/bin/gcc
```

### "undefined reference to fc_trap"

The runtime header isn't being found. Check:

1. `FASTC_RUNTIME` is set correctly
2. The path contains `fastc_runtime.h`

## See Also

- [Project Management](project.md) - Project configuration
- [Compile](compile.md) - Manual compilation
