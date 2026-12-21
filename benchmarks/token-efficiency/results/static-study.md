# Static token study: compact fastC bodies

Generated 2026-12-21 by `token_study.py`. Corpus: the prelude plus 117 files under `examples/` (827 function bodies, 11586 lines after removing comments).

Tokenizers: `o200k_base` and `cl100k_base` (tiktoken). These are OpenAI BPEs, used as public stand-ins; Claude, Gemini and open-weight models tokenize differently, so read the percentages, not the absolute counts.

| Corpus | o200k_base | cl100k_base | chars | lexical |
|---|---|---|---|---|
| Source with comments | 145,042 | 145,528 | 496,629 | 93,834 |
| Code (comments removed): the baseline | 99,819 | 99,704 | 326,176 | 93,834 |
| of which function bodies | 75,616 (75.8%) | 75,546 (75.8%) | 252,065 (77.3%) | 71,073 (75.7%) |
| of which the prelude | 55,493 (55.6%) | 55,450 (55.6%) | 189,941 (58.2%) | 52,768 (56.2%) |

Savings are against the comment-free baseline. "% of bodies" divides by the body tokens, since only bodies change (C4 and C8 also touch signatures).

| ID | Candidate | Sites | Saved o200k_base | % of code | % of bodies | % of code, examples only | Saved cl100k_base | % of code | Compatibility |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| C2 | contextual literal typing (`cast(T, 5)` -> `5`) | 1,483 | 6,032 | 6.0% | 8.0% | 2.6% | 6,032 | 6.0% | additive 1.x |
| C1 | let inference, full (also calls, variables, arithmetic) | 1,051 | 3,053 | 3.1% | 4.0% | 3.7% | 3,043 | 3.1% | additive 1.x |
| C7m | implicit `addr` and `addrm` at call sites | 1,037 | 1,647 | 1.6% | 2.2% | 2.8% | 1,645 | 1.6% | additive 1.x |
| C5 | paren-free `if`/`while`/`switch` conditions | 1,016 | 1,506 | 1.5% | 2.0% | 1.3% | 1,509 | 1.5% | additive 1.x |
| C9 | compound assignment `x += y` (found by hotspot scan) | 433 | 1,506 | 1.5% | 2.0% | 1.3% | 1,505 | 1.5% | additive 1.x |
| C11 | implicit `deref` on reads (found by hotspot scan) | 624 | 1,290 | 1.3% | 1.7% | 0.1% | 1,290 | 1.3% | additive 1.x |
| C1a | let inference, initializer shows the type (literal, cast, struct literal) | 477 | 1,240 | 1.2% | 1.6% | 1.3% | 1,241 | 1.2% | additive 1.x |
| C10 | index sugar `a[i]` for `at(a, i)` (found by hotspot scan) | 431 | 701 | 0.7% | 0.9% | 0.2% | 735 | 0.7% | additive 1.x |
| C7 | implicit `addr` at call sites (ref only) | 443 | 458 | 0.5% | 0.6% | 0.9% | 457 | 0.5% | additive 1.x |
| C4 | optional `-> void` | 156 | 328 | 0.3% | 0.4% | 0.2% | 328 | 0.3% | additive 1.x |
| C8 | capability sugar: `c: CapX` params, no `addr` on cap fields | 82 | 139 | 0.1% | 0.2% | 0.1% | 139 | 0.1% | additive 1.x (spec layer) |
| C3b | C3 plus mixed `+`/`-` chains | 64 | 45 | 0.0% | 0.1% | 0.1% | 45 | 0.0% | additive 1.x |
| C3 | same-operator chains `a + b + c` (left-nested only) | 48 | 37 | 0.0% | 0.0% | 0.1% | 37 | 0.0% | additive 1.x |
| C6 | `for i in a..b` over ranges | 2 | 35 | 0.0% | 0.0% | 0.1% | 35 | 0.0% | additive 1.x |

Bundles (applied in sequence, so overlaps are counted once):

| Bundle | Candidates | Saved o200k_base | % of code | % of bodies | % of code, examples only | Saved cl100k_base | % of code | Tokens per function (o200k_base), before -> after |
|---|---|---:|---:|---:|---:|---:|---:|---|
| eval | C4, C9, C3, C5, C1, C2 | 10,703 | 10.7% | 14.2% | 8.3% | 10,695 | 10.7% | 121 -> 108 |
| all | C4, C9, C3b, C5, C6, C1, C2, C7m, C8, C10, C11 | 14,431 | 14.5% | 19.1% | 11.5% | 14,422 | 14.5% | 121 -> 103 |

Prompt side: the reference text each eval variant sends with every request.

| Reference | o200k_base | cl100k_base | chars | lexical |
|---|---|---|---|---|
| current | 7,883 | 7,869 | 27,015 | 7,578 |
| compact | 2,387 | 2,380 | 8,323 | 2,350 |

Hotspots: occurrences in the comment-free corpus.

| Construct | Occurrences |
|---|---:|
| `cast(T, literal)` | 1,910 |
| `let x: T = (annotation)` | 1,654 |
| `if/while ( ... ) {` | 1,006 |
| `deref(...)` | 679 |
| `addrm(...)` | 597 |
| `addr(...)` | 450 |
| `at(...)` | 431 |
| `x = (x op y)` | 381 |
| `vec::/str::/hashmap:: qualified call` | 375 |
| `cast(T, expr) (non-literal)` | 270 |
| `while loops` | 204 |
| `-> void` | 164 |
| `discard(...)` | 111 |
| `for loops` | 9 |

Most frequent lexical tokens in bodies (71,073 in all):

| Token | Count | Share |
|---|---:|---:|
| `(` | 10,057 | 14.1% |
| `)` | 10,057 | 14.1% |
| `;` | 4,740 | 6.7% |
| `,` | 3,860 | 5.4% |
| `=` | 2,517 | 3.5% |
| `{` | 2,391 | 3.4% |
| `}` | 2,391 | 3.4% |
| `cast` | 2,029 | 2.9% |
| `:` | 1,836 | 2.6% |
| `let` | 1,629 | 2.3% |
| `usize` | 1,432 | 2.0% |
| `return` | 1,206 | 1.7% |
| `i` | 928 | 1.3% |
| `.` | 866 | 1.2% |
| `if` | 860 | 1.2% |

Caveats:

- Static estimate: model-written code may use these constructs at different rates than the examples and the prelude.
- The compact text is not compiled. The `eval` bundle is checked another way: compact -> `desugar.py` -> `fastc compile` emits the same C as the original for every example that compiles today (test_token_efficiency.py).
- C2 only drops a cast where the context fixes the type (other operand, annotated `let`, assignment, `return`, argument of a non-generic function, `at` index).
- The prelude is a large share of the corpus and is written in one uniform style; the "examples only" column shows the savings without it.
