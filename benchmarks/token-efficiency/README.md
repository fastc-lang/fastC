# Token-efficiency harness (RFC 0010)

Measurement for [RFC 0010: token-efficient bodies, explicit specs](../../docs/rfcs/0010-token-efficient-bodies.md).
It answers two questions: how many tokens would each proposed shorthand save
(static study), and does writing the shorthand change how often a model gets a
compiling, proving, correct program (model eval).

| File | What it does |
|---|---|
| `fclex.py` | Lossless fastC lexer and bracket tree shared by the scripts |
| `corpus.py` | The corpus: `examples/**/*.fc` plus the prelude from `prelude.rs` |
| `compact.py` | Rewrites current fastC into the compact dialect, one candidate (C1..C11) at a time |
| `desugar.py` | Rewrites the compact dialect back into fastC 1.1, using `fastc check` as a type oracle |
| `token_study.py` | Static study: tokens saved per candidate; writes `results/static-study.{md,json}` |
| `fmt_compact_study.py` | What fastC 1.6 saves: the corpus through `fastc fmt` and `fastc fmt --compact` |
| `paired_sizes.py` | Post-hoc code sizes of an eval run, including each answer in both forms |
| `eval_compact.py` | Model eval: current vs compact reference text, same tasks, compile + prove + run |
| `references/compact.md` | The compact arm's reference: `skills/fastc/SKILL.md` with the syntax section rewritten |
| `test_token_efficiency.py` | Offline tests |

## Static study

```bash
python3 -m venv /tmp/tokvenv && /tmp/tokvenv/bin/pip install tiktoken
/tmp/tokvenv/bin/python token_study.py --print
```

With tiktoken it counts `o200k_base` and `cl100k_base` tokens. Without it the
report says so and only has the proxy columns (characters, fastC lexical tokens).
Comments are removed before counting. The compact text does not need to compile.
The `eval` bundle is checked anyway: the tests run every example through
compact -> desugar -> `fastc compile` and compare the C with the original's.

## Model eval

```bash
cargo build --release -p fastc          # and z3 on PATH for fastc prove
python3 eval_compact.py --dry-run       # offline fake model, temp dir

OLLAMA_API_URL=http://localhost:11434 OLLAMA_NUM_CTX=16384 \
  python3 eval_compact.py --ollama-model granite=granite4:micro-h --llms granite \
  --tasks T1 V1 V2 --n 3 --repair 2 --out results/pilot-granite4-micro-h
```

Since fastC 1.6 implements the shorthand (RFC 0010, "Implementation in
1.6"), the eval can judge compact answers with the compiler itself and give
each arm its own compiler and reference text. The run in
`results/eval-claude-code/` was:

```bash
cargo build --release -p fastc                       # 1.6, this branch
# the 1.5 compiler, built from origin/main, and the 1.5 skill:
git show origin/main:skills/fastc/SKILL.md > /tmp/skill-1.5.md
PATH=/tmp/z3env/bin:$PATH /tmp/tokvenv/bin/python eval_compact.py \
  --llms claude-code --native \
  --current-fastc /tmp/fcbase/fastc --current-reference /tmp/skill-1.5.md \
  --compact-reference ../../skills/fastc/SKILL.md \
  --tasks T1 T5 V1 --n 10 --repair 2 --out results/eval-claude-code
/tmp/tokvenv/bin/python paired_sizes.py results/eval-claude-code
/tmp/tokvenv/bin/python fmt_compact_study.py
```

`claude-code` runs Claude Code headless (`claude -p --tools "" --safe-mode
--strict-mcp-config`) with the account's default model: no tools, no
CLAUDE.md, skills, plugins or MCP servers, a one-line system prompt, and
repair turns in the same session.

The tasks and the provider plumbing are reused from
`../cross-lang/first-compile` (`prompts/`, `run.py`). The two arms differ only
in the reference text. Compact-arm answers are desugared before compiling; the
current arm is compiled as written. A trial passes when it compiles, nothing is
disproved, the task's contracts are intact and the program prints the expected
output. Records go to `<out>/records/<arm>/<task>/<llm>/NN.json`, the summary
to `<out>/summary.{md,csv}`, with Wilson intervals per cell and, for compact vs
current, a Newcombe interval and Fisher's exact test checked against the
pre-registered criteria in the RFC. Re-running skips trials already on disk;
`--summarize-only --out DIR` rebuilds the summary.

`desugar.py` is a measurement shim, not a design for the feature. When it
cannot type something it leaves it alone, so the compiler reports the error.

## Tests

```bash
PATH=/tmp/z3env/bin:$PATH python3 test_token_efficiency.py
```

Tests that need `target/release/fastc`, z3 or a C compiler skip when those are
missing.
