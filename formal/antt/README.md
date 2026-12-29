# Can AnTT re-prove a VIR safety check? (#34)

Research only. This experiment takes four actual fastC verification conditions
from a proof bundle and emits AnTT theorem candidates. It runs outside the
compiler. Z3 still decides SMT discharge; this script cannot remove a check,
populate the normal proof cache or raise the verification level.

**Result:** the translation and Z3 replay passed locally. **Neither `antt`
nor `antt-core` ran.** The Windows host had neither tool nor a Linux
distribution under WSL. Upstream's default `proved` kernel requires Linux.
AnTT parsing, elaboration, kernel acceptance and the expected AnTT refusals
remain untested. There is no checked certificate or V4 guarantee here.

## Reproduce

From the repository root, Python 3.10+ with the standard library suffices for
the first command. Use a fresh output path or omit `--emit` for temporary files.

```sh
python -X utf8 formal/antt/spike.py --emit antt-projects
python -X utf8 formal/antt/spike.py --fastc fastc
```

The second command needs fastC and Z3 (`PATH` or `FASTC_Z3`). It runs
`fastc prove checks.fc --level V2 --bundle ...` with an empty temporary cache,
then `fastc recheck` on the whole bundle. It joins `report.json` checks to
manifest queries by obligation ID and requires exactly one primary script
per site, matching [the snapshots](queries/) including solver options (after
newline normalization). It also checks the goal, answer and removal decision.
Changes of encoding or tier require review. Model minimization and unrelated
queries are replayed but excluded from translation.

Observed with fastC reporting 1.6, Z3 4.15.4 x64 and Python 3.13.12: seven
queries agreed, including two extra minimizations and one unassigned query.
For each row the Python test enumerated all 2 × 256 × 256 inputs and compared
the emitted guard and safety predicate separately to a handwritten model of
[checks.fc](checks.fc), including inputs that skip the operation.

| Function | Obligation | Z3 / V2 | Violations | First `(enabled,x,y)` |
|---|---|---|---:|---|
| `difference` | `PO-0534635882` | unsat / removed | 0 | — |
| `quotient` | `PO-3ac7524227` | unsat / removed | 0 | — |
| `unsafe_difference` | `PO-f69a47cd8b` | sat / kept | 32,640 | `(1,0,1)` |
| `unsafe_quotient` | `PO-33c144de24` | sat / kept | 1 | `(0,0,0)` |

The controls reverse subtraction and drop the divisor guard's `x != y`.
The script also requires rejection of a width change, a signed comparison,
a mismatched branch guard, a false else goal and an extra assertion.

## Translation boundary

[`check_query`](../../crates/fastc/src/vir/vc.rs) generates the weakest
precondition at each VIR safety site. `Query::script` asks for a counterexample
by asserting its negation. The translator matches the whole tiny script,
removes that outer negation and simplifies `(g ⇒ safe) ∧ (¬g ⇒ true)` to
`g ⇒ safe`. It generates a fresh proof attempt with `omega`; it consumes
no solver proof term. The solver answer is used only in replay validation.

* `b : ℕ`, `b < 2` encodes the Boolean. `0 < b` selects true, `b < 1` false.
  `x,y : ℕ` below 256 are exactly the two unsigned byte domains.
* Unsigned comparisons preserve order. `x ≤ y` with `x ≠ y` reduces to `x < y`.
  The [VIR arithmetic checks](../../crates/fastc/src/discharge/bv.rs) require
  `x ≤ y` for `y - x` and `0 < y` for division by `y`. No quotient or
  truncated natural subtraction is substituted for a machine operation.

For example, the safe division produces:

```text
from Prim.Native.Nat use ℕ, ◌<◌, ◌≤◌

pub quotient : (b x y : ℕ) → b < 2 → x < 256 → y < 256 → b < 1 → x < y → 0 < y
quotient b x y hb hx hy flag order = omega
```

The matcher accepts only the displayed family of Boolean guards and unsigned
comparisons, with fixed declarations, names and script layout. It provides
no general SMT parser, signed or wrapping arithmetic, `usize`, casts, arrays,
calls, loops, aliasing, floats or quantifiers. Interval and syntactic proofs
have no bundle queries. The Python comparison checks the inequality text
against a source model; it cannot establish what AnTT elaborates.

## Optional checker run and trust

Reference: [anthropics/rattle at 3237c149](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt)
(Apache-2.0; see upstream notices). This is an unaudited, unmaintained
research preview. Use only trusted fixtures, tools and local storage.
No upstream code or binaries are vendored. On Linux with `antt` and
`antt-core` from that revision on `PATH` (upstream `antt/` build:
`cargo build --release -p antt -p antt-core`, keep overflow checks enabled):

```sh
python -X utf8 formal/antt/spike.py --fastc fastc --check
```

Each case has its own project and empty `ANTT_CACHE_DIR`. The script runs
`antt check src` on the **directory** so it writes checked objects. For each
positive it then requires exit zero from
`antt-core --kernel proved --allow-native-ext nat --show spike.NAME CACHE`.
Read the printed statement and dependencies against the generated theorem
and original query. No holes, allowed axioms or linked interfaces are requested.
Each negative must fail during elaboration with status 1 and `omega`'s
counterexample diagnostic; there is no accepted object to recheck for it.
Missing tools, timeouts and other errors fail the run.

The [core checker](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/core-checker.md)
can check terms separately from Z3 and the elaborator. Upstream describes
shared code and assumptions between its two kernels. Trust still includes
the source-to-VIR and VC generation, query/site correspondence, this
translation, review of the elaborated statement, the kernel and object
reader, [native numbers](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/native-extensions.md),
build toolchain and host. Upstream's kernel proof has limited scope and is
unpublished. A future certificate format would need to bind a reviewed
statement and checked object to the exact source, target, assumptions and
obligation, and account for every removed check. This spike covers four
sites and makes no claim about emitted C or executables.
