# Installation

You need two things: the `fastc` compiler and a C compiler.

- **A C compiler**: `cc`, `gcc` or `clang`. `fastc run` and `fastc build --cc` call it to turn the generated C into a binary.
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
gh release download <tag> -R fastc-lang/fastC -p fastc-linux-x86_64 -p SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing   # must print: fastc-linux-x86_64: OK
chmod +x fastc-linux-x86_64
sudo mv fastc-linux-x86_64 /usr/local/bin/fastc
```

Releases are also signed with Sigstore and carry SLSA provenance; see [docs/supply-chain.md](https://github.com/fastc-lang/fastC/blob/main/docs/supply-chain.md) for how to verify them.

!!! note
    Binaries from releases up to and including `v1.0.0-rc.1` do not contain the runtime header, so `fastc run` fails with `fastc_runtime.h: No such file or directory`. Build from source, or set `FASTC_RUNTIME` to the `runtime/` directory of a fastC checkout.

## In CI

Install a pinned release and verify it before it runs: check the
`SHA256SUMS` signature with cosign, then the binary's hash. On a Linux
x86_64 runner (cosign from `sigstore/cosign-installer`):

```bash
TAG=v1.3
gh release download "$TAG" -R fastc-lang/fastC \
  -p fastc-linux-x86_64 -p SHA256SUMS -p SHA256SUMS.sigstore.json
cosign verify-blob SHA256SUMS \
  --bundle SHA256SUMS.sigstore.json --new-bundle-format \
  --certificate-identity-regexp '^https://github.com/fastc-lang/fastC/\.github/workflows/release\.yml@refs/tags/v.+$' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
sha256sum -c SHA256SUMS --ignore-missing
install -m 755 fastc-linux-x86_64 /usr/local/bin/fastc
```

A reusable GitHub Action that does this on Linux, macOS and Windows, and
optionally installs Z3, is in review
([#84](https://github.com/fastc-lang/fastC/issues/84)). To keep the
caches of a persistent runner bounded, set `FASTC_CACHE_MAX_SIZE` (see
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

`fastc prove` looks for `z3` on `PATH`.

## Troubleshooting

### `command not found: fastc`

`cargo install` puts the binary in `~/.cargo/bin` (or `$CARGO_INSTALL_ROOT/bin`). Add that directory to your `PATH`.

### `cc: command not found` or `C compiler error`

Install a C compiler:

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

`fastc prove` ran only the syntactic tier. Install Z3 (above) for the full check.

## Next Steps

Continue with the [Quick Start](quickstart.md).
