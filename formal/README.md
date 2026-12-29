# formal/: the formal semantics of VIR

This is stage 1 of the verified compiler ([#234](https://github.com/fastc-lang/fastC/issues/234), [RFC 0013](../docs/rfcs/0013-verified-compiler.md)). It holds a machine-checked semantics of VIR, the verification IR ([docs/vir.md](../docs/vir.md)), in the [Rocq Prover](https://rocq-prover.org). It proves nothing yet about the compiler's output.

The verified compiler itself is built in HOL4, through Pancake and the CakeML backend (see the RFC's *Decision* section). This Rocq development stays as the reference semantics of VIR and the source for the HOL4 port (`formal-hol4/`). Its differential test against `fastc::vir::eval` stays too.

The separate [AnTT certificate experiment](antt/README.md) translates four VIR safety queries from proof bundles (#34). It has no role in the Rocq build or fastC discharge.

| File | What it holds |
|---|---|
| `theories/Ints.v` | The integer model: `iN` / `uN` / `usize` at a target width `W` (32 or 64), wrap, trap and range facts; checked `+ - * / %` and wrapping `+ - *` (RFC 0033) |
| `theories/Syntax.v` | VIR's syntax, one constructor per variant of `crates/fastc/src/vir/mod.rs` |
| `theories/Semantics.v` | Expression evaluation (a function) and a big-step semantics of statements, loops, calls and contracts (relations) |
| `theories/TypeSafety.v` | A well-typed expression traps or gives a value of its type, at both widths of `usize` |
| `theories/Exec.v` | An executable evaluator, transcribed from `crates/fastc/src/vir/eval.rs` |
| `theories/ExecSound.v` | Proof that every answer of that evaluator, except "unknown", is a behaviour of the semantics |
| `theories/Extract.v` | Extraction of the evaluator to OCaml |
| `theories/Assumptions.v` | `Print Assumptions` for every theorem; `make check` requires each to be closed |
| `driver/main.ml` | Unverified glue that reads VIR written by `fastc::vir::sexp` and prints outcomes |

## The pinned toolchain

The pinned toolchain is opam 2.6.1, OCaml 4.14.2, Rocq 9.2.1 (`rocq-core`), `rocq-stdlib` 9.2.0, ocamlfind 1.9.8 and zarith 1.14 (which needs GMP). CI uses the same versions (`.github/workflows/formal.yml`).

To install into your own opam root, without root access:

```sh
# opam itself: the release binary, checked against the sha512 in formal.yml
curl -fsSL -o opam https://github.com/ocaml/opam/releases/download/2.6.1/opam-2.6.1-x86_64-linux
sha512sum opam     # compare with OPAM_SHA512 in .github/workflows/formal.yml
install -m 755 opam ~/.local/bin/opam
opam init --bare -n
opam switch create fastc-formal --empty
opam install --switch fastc-formal ocaml-base-compiler.4.14.2 rocq-core.9.2.1 \
  rocq-stdlib.9.2.0 ocamlfind.1.9.8 zarith.1.14
eval "$(opam env --switch=fastc-formal --set-switch)"
```

## Building and checking

```sh
make -C formal check       # every proof; fails on any axiom or unfinished proof
make -C formal evaluator   # formal/_build/vir_eval, the extracted evaluator
FASTC_FORMAL_EVAL=$PWD/formal/_build/vir_eval \
  cargo test -p fastc --test soundness_differential formal_evaluator_agrees_with_vir_eval
```

The last command runs the soundness generator's programs through both `fastc::vir::eval` and the extracted evaluator. It requires the same outcome, value and `unsure` flag on every run, "unknown" included. `FASTC_FORMAL_PROGRAMS` sets the number of programs (default 200).

The semantics has no slice elements and no bounded quantifiers yet (VIR's `Ty::Elems`, `Select`, `Store` and `Quant`, RFC 0012). The S-expression export (`crates/fastc/src/vir/sexp.rs`) outlines a function that uses them, and every function that calls one, with no clauses or body, and the test doesn't run those; in the other functions the elements are never read, so their parameters, copies and havocs are left out. With the default seed that is 156 of the generated functions; the test prints the count.

## What is proven, and what is not

The RFC's tracking table is the record. In short:

- **Proven:** the integer model is closed (every result is in range, at both widths of `usize`), expressions are type-safe, and the evaluator is sound for the semantics.
- **Not proven:** the verification conditions, the interval tier and the SMT encoding. Nothing yet connects VIR to the C fastC emits.

There is no `Admitted`, `admit` or axiom anywhere, and `make check` keeps it that way.
