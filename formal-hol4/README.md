# formal-hol4/: VIR in HOL4

This is the start of milestone M1 of the verified compiler
([#234](https://github.com/fastc-lang/fastC/issues/234)). It ports VIR's
semantics, the verification IR of [docs/vir.md](../docs/vir.md), to
[HOL4], the prover of [CakeML] and [Pancake]. That is the setting in
which M2 will prove the Pancake backend ([docs/backends.md](../docs/backends.md))
correct and compose that proof with Pancake's theorem down to machine
code.

The source of the port is the Rocq development in
[`formal/theories/`](../formal/README.md) (#240), file by file:

| HOL4 | Rocq | What it holds |
|---|---|---|
| `virIntsScript.sml` | `Ints.v` | The integer model: `iN`, `uN` and `usize` at a target width `w` (32 or 64); wrap, trap and range; `+ - * / %`, bitwise operators, shifts, negation and `~`. Theorems: the model is closed (every result of an operation on in-range values is in range, at both widths of `usize`), and `wrap` is the identity on values in range. Also the unit tests of `crates/fastc/src/vir/eval.rs`, by evaluation. |
| `virSyntaxScript.sml` | `Syntax.v` | VIR's syntax: one constructor per variant of `crates/fastc/src/vir/mod.rs`. |

Still to port: `Semantics.v` (big-step semantics), `TypeSafety.v`,
`Exec.v` and `ExecSound.v` (the evaluator and its soundness), and the
differential test against `fastc::vir::eval`.

There is no `cheat` anywhere. `check.sh` refuses one in the sources and
any theorem saved with one.

## The pinned toolchain

These are the versions the pinned CakeML release (v3757, the `pancake`
compiler the backend uses) was built with:

| | |
|---|---|
| Poly/ML | v5.9.2 (`4557554077078decce4ce5f90da00a713cfc32e4`), configured `--enable-intinf-as-int` (needs GMP headers) |
| HOL4 | `b92a6db59ff2b41870fb3481adec0323bdb8803f` (the commit CakeML v3757 names) |

Only the part of HOL4 these theories need is built: the kernel and the
basic theories up to `bin/hol` (`--seq=tools/sequences/upto-hol`). Holmake
builds `src/integer` (integers and their bitwise operators) on first use.

## Requirements

Measured on 2026-12-21 on a shared 24-core x86-64 Linux machine:

| Step | Disk | Time |
|---|---:|---:|
| Poly/ML source build and install | 19 MB installed (63 MB of source while building) | about 4 min |
| HOL4 checkout and build up to `bin/hol` | 480 MB | about 5 min (`-j 8`) |
| `src/integer` and these theories | included above | about 25 s |

The full HOL4 build (`bin/build` with no `--seq`) builds every library.
CakeML's own build instructions put a full CakeML build at about 20 hours
and 16 GB of RAM. M2 will need CakeML's `pancake/` proofs, so it will need
much more of both; those numbers are for later.

## Building

No root access is needed. Everything goes under one directory, which you
can delete afterwards:

```sh
root=$HOME/.local/fastc-verified/hol4
mkdir -p "$root" && cd "$root"
git clone --depth 1 --branch v5.9.2 https://github.com/polyml/polyml polyml-src
(cd polyml-src && ./configure --prefix="$root/polyml" --enable-intinf-as-int \
   && make -j8 && make compiler && make install)
git init -q HOL && cd HOL
git remote add origin https://github.com/HOL-Theorem-Prover/HOL.git
git fetch --depth 1 origin b92a6db59ff2b41870fb3481adec0323bdb8803f && git checkout FETCH_HEAD
export PATH="$root/polyml/bin:$PATH"
poly --script tools/smart-configure.sml
bin/build --seq=tools/sequences/upto-hol --no-helpdocs -j 8

cd /path/to/fastC
HOLDIR="$root/HOL" formal-hol4/check.sh
```

CI does the same in `.github/workflows/formal-hol4.yml`, with Poly/ML and
HOL4 cached by version. It runs when `formal-hol4/` changes.

[HOL4]: https://hol-theorem-prover.org
[CakeML]: https://cakeml.org
[Pancake]: https://github.com/CakeML/cakeml/tree/master/pancake
