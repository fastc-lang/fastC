# formal-hol4/: VIR in HOL4

This is milestone M1 of the verified compiler
([#234](https://github.com/fastc-lang/fastC/issues/234)). It holds VIR's
semantics, the verification IR of [docs/vir.md](../docs/vir.md), in
[HOL4], the prover of [CakeML] and [Pancake]. That is the setting in
which M2 proves the Pancake backend ([docs/backends.md](../docs/backends.md))
correct and composes that proof with Pancake's theorem down to machine
code.

It is a port of the Rocq development in
[`formal/theories/`](../formal/README.md) (#240), file by file. The Rocq
development stays as the reference semantics, and its own differential
test stays too.

| HOL4 | Rocq | What it holds |
|---|---|---|
| `virIntsScript.sml` | `Ints.v` | The integer model: `iN`, `uN` and `usize` at a target width `w` (32 or 64); wrap, trap and range; `+ - * / %` (checked), wrapping `+ - *` (`wrapping`, RFC 0033), bitwise operators, shifts, negation and `~`. Theorems: the model is closed (every result of an operation on in-range values is in range, at both widths of `usize`), and `wrap` is the identity on values in range. Also the unit tests of `crates/fastc/src/vir/eval.rs`, by evaluation. |
| `virSyntaxScript.sml` | `Syntax.v` | VIR's syntax: one constructor per variant of `crates/fastc/src/vir/mod.rs`. |
| `virSemanticsScript.sml` | `Semantics.v` | Expression evaluation (a function) and the big-step semantics of statements, blocks, loops and calls (one mutually inductive relation, `exec`), with `run` for a whole run. |
| `virTypeSafetyScript.sml` | `TypeSafety.v` | A well-typed expression traps or gives a value of its type, at both widths of `usize`. |
| `virExecScript.sml` | `Exec.v` | An executable evaluator, transcribed from `crates/fastc/src/vir/eval.rs`: step budget, call depth limit and `unsure` flag included. |
| `virExecSoundScript.sml` | `ExecSound.v` | Proof that every answer of that evaluator, except "unknown", is a behaviour of the semantics. |
| `check_tags.sml` | `Assumptions.v` | Every theorem of these theories rests on no oracle (a `cheat` is one) and no axiom. |
| `vir_eval.sml` | `driver/main.ml` | Unverified glue that reads VIR written by `fastc::vir::sexp`, runs each run by evaluation in the logic, and prints the outcomes. |

### Theorems

| Rocq | HOL4 | Statement |
|---|---|---|
| `wrap_in_range`, `wrap_id`, `fit_in_range`, `arith_in_range`, `wrapping_in_range`, `neg_in_range`, `bitnot_in_range`, `shiftr_in_range`, `bit_in_range` | the same names, `virIntsTheory` | The integer model is closed, at `w = 32` and `w = 64` |
| `eval_type_safe`, `cond_type_safe` | the same names, `virTypeSafetyTheory` | Type safety of expressions |
| `xeval_sound` | `xeval_sound`, `virExecSoundTheory` | The evaluator is sound for expressions |
| `sound_all` | `sound_all` (with `stmt_step`, `block_step`, `loop_step`, `call_step`), `virExecSoundTheory` | ... for statements, blocks, loops and calls, for any gas |
| `xrun_sound` | `xrun_sound`, `virExecSoundTheory` | ... for whole runs: `wf_width w /\ xrun gas w P name args = (r, u) /\ r <> XRUnk ==> ?r'. res_match r r' /\ run w P name args r'` |

### How the port differs from the Rocq

The definitions are the Rocq ones, transcribed. The differences are of
representation, and none changes a behaviour:

- Rocq's `Z` is HOL4's `int`; widths and bit counts are `num`, so the
  width `W` is `w : num` (`W` is a combinator in HOL4).
- The Rocq section variables `W` and `P` are explicit arguments of every
  relation.
- The four mutually inductive Rocq relations are one HOL4 `Inductive`
  (`exec`) defining `exec_stmt`, `exec_block`, `exec_loop` and `call`; the
  rules keep their Rocq names (`x_assign`, `b_seq`, `l_next`, `c_run`, ...).
- `Forall2` is `LIST_REL`, `nth_error` is `oEL`, and `Bool.compare` is a
  comparison of `b2i` (`F` is 0, `T` is 1).
- The evaluator's environment is an association list with one entry per
  variable (`xupd` replaces an entry), not a function, so that evaluation
  in the logic stays linear in the number of variables. `approx` relates
  it to the semantics' environment through `ALOOKUP`.
- The evaluator's step budget is a `num` (`tick` stops at 0) where the
  Rocq has a `Z` (stops at `<= 0`); it starts at the same 2,000,000.
- HOL4's evaluator does not reduce a zero dividend over a negative divisor
  (`0 quot -3`). `virIntsTheory.zero_div_neg` states those equations and
  adds them to it; the semantics is unchanged.

## The differential test

The driver `vir_eval` reads a program and its runs in the format of
`formal/driver/main.ml` and answers each run by evaluation in the logic:
`EVAL` proves the theorem `xrun gas w P name args = (r, u)`, and the
driver prints `r` and `u`. Unlike the Rocq evaluator, which is extracted
to OCaml, no extraction or compiled evaluator stands between the
definition and the answer: each answer is a theorem of HOL4's kernel. The
parsing and printing around it are glue, and are trusted.

```sh
HOLDIR=... formal-hol4/check.sh          # builds the theories and formal-hol4/vir_eval
FASTC_HOL4_EVAL=$PWD/formal-hol4/vir_eval \
  cargo test --release -p fastc --test soundness_differential hol4_evaluator_agrees_with_vir_eval
```

The test runs the soundness generator's programs, the same ones as the
Rocq evaluator's test (`FASTC_HOL4_PROGRAMS`, default 200), through both
`fastc::vir::eval` and `vir_eval`, and requires the same outcome, value
and `unsure` flag on every run, "unknown" included. Functions with slice
elements or quantifiers (RFC 0012), which neither formal semantics has
yet, and their callers are not run.

There is no `cheat` anywhere. `check.sh` refuses one in the sources, any
theorem saved with one, and (with `check_tags.sml`) any theorem whose
tags name an oracle or an axiom.

## M2: proofs about Pancake programs

`pancake/` holds proofs about Pancake programs against CakeML's Pancake
semantics (`panSemTheory`) and parser (`panPtreeConversionTheory`). They
need the whole of HOL4 and part of CakeML, so they build separately
(`pancake/check.sh`, and the `pancake` job of the `formal-hol4` workflow).

| File | What it proves |
|---|---|
| `pancake/fc_udivmodScript.sml` | The unsigned division routine the backend emits for `/` and `%`. `udivmod_parses`: the text `pancake/fc_udivmod.pnk`, which `crates/fastc/src/pancake/routines.rs` emits (a unit test checks they are the same), is parsed by the `pancake` compiler's parser into the function `fc_udivmod` with body `udivmod_body`. `udivmod_body_correct`: for every 64-bit `n` and nonzero `d`, that body returns `<n // d, word_mod n d>`, using exactly 64 ticks of the clock and changing nothing but the locals. On the way: `udivmod_step_correct` (one iteration keeps the invariant, on words), `udivmod_loop_eval` (what one iteration does in Pancake's semantics), `udivmod_while_correct` (the loop, by induction on the iterations left). |
| `pancake/fc_sdivmodScript.sml` | The signed routine `fc_sdivmod`, which divides the magnitudes with `fc_udivmod`. `udivmod_deccall`: a `DecCall` of `fc_udivmod` (installed in the code table) takes one tick for the call and 64 for the body, then runs the continuation with `<n // d, word_mod n d>` bound. `sdivmod_parses`: the parser reads `pancake/fc_sdivmod.pnk` (which `routines.rs` emits) as the function with body `sdivmod_body`. `sdivmod_body_correct`: for every `a` and nonzero `b`, that body returns `<word_quot a b, word_rem a b>`, HOL4's signed truncating division and remainder, in 65 ticks. |
| `pancake/vir_to_panScript.sml` | The translation from VIR to Pancake, started (M2b). `compile_pure` transcribes what `src/pancake/mod.rs` emits for an expression that needs no statement before it: booleans, integer literals and variables, comparisons, `&&`, `\|\|`, `!`, wrapping unsigned `+ - *` on atoms (`EWrap`, an `@overflow(wrap)` function's arithmetic: the masked word operation), and the casts that keep or mask the bits. A checked `+ - *` (signed, and unsigned since 1.6, RFC 0033) has an overflow test and a trap before it, so it is not a pure expression. `compile_pure_correct`: for a well-typed expression (with well-formed integer types, `ints_ok`), and Pancake locals holding the VIR environment's values as canonical 64-bit words (`locals_rel`, `enc`), the VIR expression evaluates to a value of its type, and the Pancake expression to that value's word. |
| `pancake/vir_to_pan_expScript.sml` | Expressions that need statements before them (M2b). `compile_exp` extends `compile_pure` as `FnEmit::expr` does: checked signed `+` and `-` (a range test below 64 bits, the sign test at 64), checked signed `*` up to 32 bits, signed negation, and `!`, comparisons, casts, `&&` and `\|\|` over such operands (a right side with statements runs under an `if`). Operands are made atoms in fresh temporaries (`atomize`); a failed check calls the FFI function `fc_trap` (`trap`). `compile_exp_correct`: for a well-typed expression and Pancake locals holding the VIR environment's values, if VIR gives a value the statements run to the end, change only the temporaries, and leave the expression evaluating to the value's word; if VIR traps, the statements stop at the call of `fc_trap`. On the way: `ovf_test_correct` and `checked_step` (the overflow tests decide VIR's range check; `add64_overflow_test` and `sub64_overflow_test` for the sign tests), `atomize_correct`, `compile_exp_skip` (no statement exactly when `compile_pure` applies). |
| `pancake/vir_qexecScript.sml` | VIR's runs with calls set apart (for the proof of calls). `qstmt` / `qblock` / `qloop` are `exec_stmt` / `exec_block` / `exec_loop` rule for rule, except that a call to a function with a modelled body takes its result from a predicate `Q` on the callee, the arguments and the result. `qexec_ext`: VIR's semantics only reads the environment, so a run from `s` is a run from any `t` that contains `s` (`ext`), to an environment that contains the first run's (with `eval_ext`, `clauses_ext`, `eval_args_ext`, `bind_dest_ext`). |
| `pancake/vir_to_pan_stmtScript.sml` | Statements (M2b), calls included. `compile_stmt` / `compile_block` transcribe `FnEmit::stmt` for assignment, evaluation, `if`, `return`, `while` in VIR's loop form (no `@invariant`, and not the flag form the backend uses when a body that continues has a step), `break`, `continue`, assumptions, operation checks, and calls to compiled functions (`compile_args`: each argument's statements, then the argument as an atom; then `f_callee(xs)` or `v = f_callee(xs)`); `compile_fun` is a whole function (parameters, declarations, body, the tail that returns 0). `compile_stmt_correct`: a forward simulation from `qexec` runs (all three of statements, blocks and loops, by induction) to `panSem.evaluate`: a run to an outcome other than a false assumption is matched, with enough clock, by the compiled code ending with the corresponding result (`res_rel`: normal, break, continue, the return of the value's word of the function's result type, or the `fc_trap` call when VIR traps), with only the locals and the clock changed. A call relies on `call_sim` (the callee's compiled body, run from the call frame, ends as the callee's VIR run does: `call_step`, with `compile_args_correct` and `evaluate_call`); `compile_qblock_correct` states it for a block. Hypotheses: the Pancake locals hold the VIR environment (`locals_rel`) and declare the temporaries (`temps_ok`), names are apart (`names_ok`), `fc_trap` does not return (`trap_stops`: an assumption about the FFI, which its C stub meets by exiting), the code table holds every function a call reaches, compiled and inside the translation (`code_rel`, `fun_ok`), the function has no `@ensures`, and the statements are well-typed in a type environment the VIR environment matches, with the callees' signatures and the function's result type (`stmt_ok`). |
| `pancake/vir_to_pan_funScript.sml` | The function prologue and calls (M2b). `prologue_correct`: from Pancake's call frame (the parameters bound to the arguments' words), the declarations reach locals that hold the callee's parameters and every other local at its type's zero (`init_env`), declare every temporary, and are well-typed; VIR's own start (the parameters alone) is contained in it. `exec_qexec`: by induction on VIR's derivation, so through callees of any depth, every VIR run is a `qexec` run whose calls satisfy `call_sim`, and every VIR call satisfies `call_sim` (`call_sim_holds`: the prologue, then the body's simulation, then the tail). `compile_fun_correct`: if VIR calls a function inside the translation with arguments of its parameter types, its compiled body, run from the call frame with enough clock, returns the word of the callee's result (0 for none) or stops at the `fc_trap` call when the callee traps. `compile_block_correct`, `compile_block_trap`, `compile_block_return`: the statement simulation for VIR's own runs, calls included. |

`pancake/check.sh` refuses a `cheat` as `check.sh` does, and checks the
tags of every theorem. Tags are inherited, so that also covers every
CakeML theorem the proofs use.

What is not yet proven: contract checks (`@requires`, `@ensures`,
`@assert`, `@invariant`: FFI calls that pass memory), the routines
through the backend's own `Call`, `fc_smul64`, `/` and `%`, shifts,
bitwise operators, signed narrowing casts, checked unsigned arithmetic,
unsigned negation, wrapping arithmetic outside `compile_pure`,
the flag form of loops, calls to the I/O
builtins, the entry point (`main`, the code table, the exit), and the
composition with the Pancake compiler's theorem. VIR's semantics was
changed for the proof of calls: `bind_dest_any` (in `formal/` and here)
now applies only to an unknown result, so a call whose callee returns a
value stores exactly that value (no evaluator-soundness proof changed).
That `compile_pure`, `compile_exp`, `compile_stmt` and `compile_fun`
match the Rust lowering is by transcription until M2c checks it; the
backend marks the functions inside the proven translation (their bodies
are in it, and they call only such functions:
`src/pancake/proven.rs`, a comment above each function in the `.pnk`),
and `tests/pancake_backend.rs` runs random programs inside it, calls
included, through both backends. RFC 0013's tracking table lists every
M2 obligation.

To build it you need a full HOL4 build (`bin/build`, about an hour) and a
CakeML checkout at the pinned commit; `CAKEMLDIR` points at it, and Holmake
builds the CakeML theories it needs (about 40 of them, including the
Pancake semantics' properties, `panPropsTheory`, for the clock lemmas) on
first use:

```sh
git init -q cakeml && cd cakeml
git remote add origin https://github.com/CakeML/cakeml.git
git fetch --depth 1 origin fdca1b784d46507b099f2641e32f013a042aacc4 && git checkout FETCH_HEAD
cd /path/to/fastC
HOLDIR=... CAKEMLDIR=/path/to/cakeml formal-hol4/pancake/check.sh
```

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
| `src/integer` and these theories | included above | about 1 min |
| `vir_eval` (the driver) | 175 MB | under 1 min to link |
| The differential test, 200 programs (18,787 runs) | | about 21 min on a heavily loaded machine (load average above 100) |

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

`check.sh` also builds `formal-hol4/vir_eval` (about 170 MB: a Poly/ML
heap with HOL4 and these theories), which needs a C compiler to link;
`NO_EXE=1` skips it.

CI does the same in `.github/workflows/formal-hol4.yml`, with Poly/ML and
HOL4 cached by version, then runs the differential test. It runs when
`formal-hol4/`, `crates/fastc/src/vir/` or the test changes.

[HOL4]: https://hol-theorem-prover.org
[CakeML]: https://cakeml.org
[Pancake]: https://github.com/CakeML/cakeml/tree/master/pancake
