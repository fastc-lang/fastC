# Installation

You need two things: the `fastc` compiler and a C compiler.

- **A C compiler**: `cc`, `gcc` or `clang`; on Windows (since 1.4) MSVC, clang-cl, clang or mingw-w64 gcc, see [Windows](#windows). `fastc run` and `fastc build --cc` call it to turn the generated C into a binary.
- **Z3** (optional): `fastc prove` uses it to prove contracts. Without it, only the syntactic tier runs and unproven contracts stay as runtime checks.

## Option 1: build from source

Requires **Rust 1.89 or later** ([rustup.rs](https://rustup.rs/)) and Git.

```bash
git clone https://github.com/fastc-lang/fastC.git
cd fastC
cargo install --locked --path crates/fastc
```

This puts `fastc` in `~/.cargo/bin`, which rustup adds to your `PATH`. The build takes about a minute.

## Option 2: prebuilt binary

Each [GitHub release](https://github.com/fastc-lang/fastC/releases) has binaries for Linux (x86_64, aarch64), macOS (x86_64, aarch64) and Windows (x86_64), plus a `SHA256SUMS` file. On Linux x86_64:

```bash
gh release download v1.5 -R fastc-lang/fastC -p fastc-linux-x86_64 -p SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing   # must print: fastc-linux-x86_64: OK
chmod +x fastc-linux-x86_64
sudo mv fastc-linux-x86_64 /usr/local/bin/fastc
```

Releases are also signed with Sigstore and carry SLSA provenance; see [docs/supply-chain.md](https://github.com/fastc-lang/fastC/blob/main/docs/supply-chain.md) for how to verify them.

!!! note
    Binaries from releases up to and including `v1.0.0-rc.1` do not contain the runtime header, so `fastc run` fails with `fastc_runtime.h: No such file or directory`. Build from source, or set `FASTC_RUNTIME` to the `runtime/` directory of a fastC checkout.

## In CI

Run this Bash step in an empty directory with an authenticated GitHub CLI
and cosign (for example, from `sigstore/cosign-installer`). On Windows,
use Git Bash. Set both `MSYS_NO_PATHCONV=1` and `MSYS2_ARG_CONV_EXCL="*"`
there so Git Bash passes the certificate identity regexp to cosign unchanged.

```bash
set -euo pipefail
TAG=v1.5
name=fastc
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  asset=fastc-linux-x86_64 ;;
  Linux-aarch64) asset=fastc-linux-aarch64 ;;
  Darwin-x86_64) asset=fastc-macos-x86_64 ;;
  Darwin-arm64)  asset=fastc-macos-aarch64 ;;
  MINGW*-x86_64|MSYS*-x86_64)
    asset=fastc-windows-x86_64.exe
    name=fastc.exe
    export MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL="*"
    ;;
  *) echo "Unsupported runner" >&2; exit 1 ;;
esac

gh release download "$TAG" -R fastc-lang/fastC \
  -p "$asset" -p SHA256SUMS -p SHA256SUMS.sigstore.json
cosign verify-blob SHA256SUMS \
  --bundle SHA256SUMS.sigstore.json --new-bundle-format \
  --certificate-identity-regexp '^https://github\.com/fastc-lang/fastC/\.github/workflows/release\.yml@refs/tags/v1\.5$' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
awk -v file="$asset" '$2 == file' SHA256SUMS > selected.sha256
if [[ "$asset" == fastc-macos-* ]]; then
  shasum -a 256 -c selected.sha256
else
  sha256sum -c selected.sha256
fi

bin="$HOME/.local/bin"
mkdir -p "$bin"
install -m 755 "$asset" "$bin/$name"
export PATH="$bin:$PATH"
if [[ -n "${GITHUB_PATH:-}" ]]; then
  if [[ "$name" == fastc.exe ]]; then bin=$(cygpath -w "$bin"); fi
  echo "$bin" >> "$GITHUB_PATH"
fi
```

When upgrading, change both `TAG` and the tag in the signing identity.
The script verifies the signature on `SHA256SUMS` and checks the selected
binary against that signed list before installing it.

To keep the caches of a persistent runner bounded, set `FASTC_CACHE_MAX_SIZE` (see
[`fastc cache`](../cli/cache.md)). For formatting and type checks on every
commit, see [pre-commit hooks](pre-commit.md); for SBOMs and a capability
baseline, see [SBOM and capability report](../cli/sbom-caps.md).

## Check the installation

```bash
fastc --version
fastc new hello && cd hello && fastc run
```

`fastc run` should end with:

```
---
Hello from hello!
---
```

## The runtime header

Generated C includes `fastc_runtime.h`. The header is built into the `fastc` binary, so there is nothing else to install:

- `fastc build` and `fastc run` write it to `build/` next to the generated C.
- `fastc compile file.fc -o out.c` writes it next to `out.c` (pass `--no-runtime-header` to skip that).

To use a customised runtime instead, set `FASTC_RUNTIME` to the directory that contains your `fastc_runtime.h`. `fastc` then leaves its own copy out and passes `-I $FASTC_RUNTIME` to the C compiler.

## Installing Z3 (for `fastc prove`)

```bash
# Ubuntu/Debian
sudo apt install z3
# macOS
brew install z3
# Anywhere with Python
pip install z3-solver
```

`fastc prove` looks for `z3` on `PATH` (on Windows, `z3.exe` or another `PATHEXT` name). Since 1.4, set `FASTC_Z3` to the solver's path to use one that isn't on `PATH`; if `FASTC_Z3` doesn't name a file, every command that may run the solver stops with an error instead of silently skipping it. `fastc prove --output-format json` reports the solver it used under `solver` (`z3` path and `version`, `null` when there is none).

On Windows, the [Z3 releases](https://github.com/Z3Prover/z3/releases) contain `bin\z3.exe`; add that folder to `PATH` or point `FASTC_Z3` at the file. In a Windows virtual environment the `z3-solver` wheel puts the executable in `<venv>/bin/z3.exe`. Activation adds `Scripts` to `PATH`, so add `<venv>/bin` separately or set `FASTC_Z3` to the executable.

## Windows

Since 1.4 the generated C and the runtime header build and run on Windows with any of these. `fastc build --cc` and `fastc run` use the first one on `PATH`, in this order, unless `--compiler` names one:

| Compiler | What to install | Notes |
|---|---|---|
| `cl` (MSVC) | Visual Studio 2019 16.8 or later, or the Build Tools, with "Desktop development with C++" (Windows SDK 10.0.20348 or later, for C11) | Run fastC from a *Developer PowerShell* or *Developer Command Prompt*, which put `cl` on `PATH`. fastC passes `/std:c11 /utf-8`. |
| `clang-cl` | LLVM for Windows, plus the MSVC Build Tools above for headers and libraries | Same command line as `cl`. |
| `clang` | Same as `clang-cl` | GCC-style command line, MSVC libraries. |
| `gcc` (mingw-w64) | MSYS2 (UCRT64), w64devkit or another mingw-w64 build | fastC adds `-lws2_32` for `mod http`. |

From Linux or macOS, `fastc build --target=x86_64-windows-gnu` cross-compiles a Windows `.exe` with `zig cc` (see [cross-compilation](https://github.com/fastc-lang/fastC/blob/main/docs/cross-compile.md)).

CI builds every accepted program with MSVC (`/W4 /WX`, minus C4100 and C4702: unreferenced parameters and unreachable code), clang-cl and mingw-w64 gcc, runs every example and checks that its exit status and output match Linux, and runs the standard library's file, process, codec, crypto, regex and HTTP tests with each. What differs from Linux and macOS:

- Paths, environment variables and command-line arguments are UTF-8 in fastC and converted to and from UTF-16 for Windows. A path that isn't valid UTF-8 is rejected as an invalid path.
- Standard input and output are binary: `\n` is written as `\n`, not `\r\n`. A console shows non-ASCII output correctly only with the UTF-8 code page (`chcp 65001`).
- A failed runtime check or contract exits with status 3 (what `abort()` gives on Windows) instead of `SIGABRT`.
- `proc::run` runs `.exe` and `.com` programs only, never `.bat` or `.cmd` files (those go through `cmd.exe`, which would re-parse the arguments). `ProcStatus.signal` is always 0.
- `fs::stat` reports a symbolic link's (or junction's) size as 0. File permission bits are not modelled.


## Troubleshooting

### `command not found: fastc`

`cargo install` puts the binary in `~/.cargo/bin` (or `$CARGO_INSTALL_ROOT/bin`). Add that directory to your `PATH`.

### `cc: command not found` or `C compiler error`

On Windows, see [Windows](#windows): `failed to run cl` usually means fastC was started outside a Developer PowerShell. Elsewhere, install a C compiler:

```bash
# Ubuntu/Debian
sudo apt install gcc
# macOS
xcode-select --install
# Fedora
sudo dnf install gcc
```

Or pick one explicitly: `fastc run --compiler clang`.

### `warning: z3 not found on PATH`

`fastc prove` ran only the syntactic tier. Install Z3 (above) for the full check, or set `FASTC_Z3` to its path.

## Next Steps

Continue with the [Quick Start](quickstart.md).
