# Static token study: compact fastC bodies

Generated 2026-12-20 by `token_study.py`. Corpus: the prelude plus 90 files under `examples/` (547 function bodies, 6851 lines after removing comments).

Tokenizers: `o200k_base` and `cl100k_base` (tiktoken). These are OpenAI BPEs, used as public stand-ins; Claude, Gemini and open-weight models tokenize differently, so read the percentages, not the absolute counts.

| Corpus | o200k_base | cl100k_base | chars | lexical |
|---|---|---|---|---|
| Source with comments | 85,240 | 85,664 | 294,087 | 50,950 |
| Code (comments removed): the baseline | 54,768 | 54,683 | 177,052 | 50,950 |
| of which function bodies | 41,608 (76.0%) | 41,551 (76.0%) | 136,552 (77.1%) | 38,780 (76.1%) |
| of which the prelude | 27,419 (50.1%) | 27,397 (50.1%) | 93,821 (53.0%) | 26,130 (51.3%) |

Savings are against the comment-free baseline. "% of bodies" divides by the body tokens, since only bodies change (C4 and C8 also touch signatures).

| ID | Candidate | Sites | Saved o200k_base | % of code | % of bodies | % of code, examples only | Saved cl100k_base | % of code | Compatibility |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| C2 | contextual literal typing (`cast(T, 5)` -> `5`) | 764 | 3,103 | 5.7% | 7.5% | 1.7% | 3,103 | 5.7% | additive 1.x |
| C1 | let inference, full (also calls, variables, arithmetic) | 646 | 1,863 | 3.4% | 4.5% | 3.9% | 1,857 | 3.4% | additive 1.x |
| C9 | compound assignment `x += y` (found by hotspot scan) | 287 | 902 | 1.6% | 2.2% | 1.7% | 902 | 1.6% | additive 1.x |
| C5 | paren-free `if`/`while`/`switch` conditions | 587 | 898 | 1.6% | 2.2% | 1.6% | 901 | 1.6% | additive 1.x |
| C7m | implicit `addr` and `addrm` at call sites | 554 | 844 | 1.5% | 2.0% | 2.6% | 843 | 1.5% | additive 1.x |
| C1a | let inference, initializer shows the type (literal, cast, struct literal) | 274 | 737 | 1.3% | 1.8% | 1.5% | 737 | 1.3% | additive 1.x |
| C11 | implicit `deref` on reads (found by hotspot scan) | 269 | 577 | 1.1% | 1.4% | 0.1% | 577 | 1.1% | additive 1.x |
| C10 | index sugar `a[i]` for `at(a, i)` (found by hotspot scan) | 176 | 319 | 0.6% | 0.8% | 0.1% | 327 | 0.6% | additive 1.x |
| C7 | implicit `addr` at call sites (ref only) | 273 | 282 | 0.5% | 0.7% | 0.9% | 281 | 0.5% | additive 1.x |
| C4 | optional `-> void` | 82 | 175 | 0.3% | 0.4% | 0.2% | 175 | 0.3% | additive 1.x |
| C8 | capability sugar: `c: CapX` params, no `addr` on cap fields | 33 | 54 | 0.1% | 0.1% | 0.1% | 54 | 0.1% | additive 1.x (spec layer) |
| C3b | C3 plus mixed `+`/`-` chains | 39 | 33 | 0.1% | 0.1% | 0.1% | 33 | 0.1% | additive 1.x |
| C3 | same-operator chains `a + b + c` (left-nested only) | 32 | 32 | 0.1% | 0.1% | 0.1% | 32 | 0.1% | additive 1.x |
| C6 | `for i in a..b` over ranges | 1 | 16 | 0.0% | 0.0% | 0.1% | 16 | 0.0% | additive 1.x |

Bundles (applied in sequence, so overlaps are counted once):

| Bundle | Candidates | Saved o200k_base | % of code | % of bodies | % of code, examples only | Saved cl100k_base | % of code | Tokens per function (o200k_base), before -> after |
|---|---|---:|---:|---:|---:|---:|---:|---|
| eval | C4, C9, C3, C5, C1, C2 | 6,179 | 11.3% | 14.9% | 9.0% | 6,176 | 11.3% | 100 -> 89 |
| all | C4, C9, C3b, C5, C6, C1, C2, C7m, C8, C10, C11 | 7,966 | 14.5% | 19.1% | 11.8% | 7,964 | 14.6% | 100 -> 86 |

Prompt side: the reference text each eval variant sends with every request.

| Reference | o200k_base | cl100k_base | chars | lexical |
|---|---|---|---|---|
| current | 2,009 | 2,006 | 7,176 | 1,994 |
| compact | 2,387 | 2,380 | 8,323 | 2,350 |

Hotspots: occurrences in the comment-free corpus.

| Construct | Occurrences |
|---|---:|
| `let x: T = (annotation)` | 1,025 |
| `cast(T, literal)` | 886 |
| `if/while ( ... ) {` | 576 |
| `deref(...)` | 300 |
| `addrm(...)` | 281 |
| `x = (x op y)` | 277 |
| `addr(...)` | 275 |
| `at(...)` | 176 |
| `cast(T, expr) (non-literal)` | 165 |
| `while loops` | 114 |
| `discard(...)` | 98 |
| `-> void` | 84 |
| `vec::/str::/hashmap:: qualified call` | 29 |
| `for loops` | 1 |

Most frequent lexical tokens in bodies (38,780 in all):

| Token | Count | Share |
|---|---:|---:|
| `(` | 5,346 | 13.8% |
| `)` | 5,346 | 13.8% |
| `;` | 2,799 | 7.2% |
| `,` | 1,895 | 4.9% |
| `=` | 1,486 | 3.8% |
| `{` | 1,425 | 3.7% |
| `}` | 1,425 | 3.7% |
| `:` | 1,187 | 3.1% |
| `let` | 1,043 | 2.7% |
| `cast` | 994 | 2.6% |
| `return` | 754 | 1.9% |
| `usize` | 611 | 1.6% |
| `i` | 569 | 1.5% |
| `i32` | 498 | 1.3% |
| `if` | 480 | 1.2% |

Caveats:

- Static estimate: model-written code may use these constructs at different rates than the examples and the prelude.
- The compact text is not compiled. The `eval` bundle is checked another way: compact -> `desugar.py` -> `fastc compile` emits the same C as the original for every example that compiles today (test_token_efficiency.py).
- C2 only drops a cast where the context fixes the type (other operand, annotated `let`, assignment, `return`, argument of a non-generic function, `at` index).
- The prelude is a large share of the corpus and is written in one uniform style; the "examples only" column shows the savings without it.
