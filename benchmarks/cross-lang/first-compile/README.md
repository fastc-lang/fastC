# First-compile and agent-efficiency benchmark

Two questions, one harness (`run.py`):

- **Compile mode** (default): does an LLM writing fastC produce code that
  compiles on the first try as reliably as the same LLM writing C, Rust,
  Zig or Go?
- **Verify mode** (`--mode verify`): how much does it cost an agent to get
  a fastC function that compiles *and* proves, i.e. `fastc prove` reports
  nothing disproved? Measured as tokens per verified function, repair
  iterations, % of obligations discharged automatically, and time to pass.

## How it works

For each (task, language, LLM) triple, the harness:

1. Builds a prompt that names the language and includes a per-language syntax cheat sheet (cheatsheets/`<lang>.md`).
2. Sends the prompt to the LLM `N` times (default 10).
3. Extracts the code block from each response.
4. Tries to compile it with the language's standard release-mode invocation.
5. Records pass/fail per trial and aggregates per cell.

Per-trial responses are archived to `responses/<task>/<lang>/<llm>/<trial>.txt` so reviewers can audit the LLM output without re-spending API budget.

## Tasks

- **T1 — sum_array.** Sum an array of i32 and return an i64. Output `55`.
- **T2 — is_prime.** Read N from stdin; output `YES` if prime else `NO`. Handles N up to 2^31-1.
- **T3 — json_token.** Tokenize a small JSON-like input. Six token kinds, one per line of output.

Prompts live in `prompts/`. The `{LANG}` placeholder is substituted at runtime so every language sees the same task description with only the language name (and cheat sheet) differing.

## Setup

```bash
# 1. Pick which providers to use. The harness skips any provider
#    whose key isn't set.
export ANTHROPIC_API_KEY=...
export OPENAI_API_KEY=...
export GOOGLE_API_KEY=...
# Ollama Cloud (GLM, Kimi, DeepSeek, Qwen, ...) goes through one key:
export OLLAMA_API_KEY=...    # https://ollama.com/settings/keys
# Or a local Ollama server, which needs no key:
export OLLAMA_API_URL=http://localhost:11434/api/chat

# 2. Install the per-provider SDKs (only the ones you'll use).
#    Ollama Cloud does NOT need an SDK — the harness calls the HTTP
#    endpoint via stdlib urllib.
pip install anthropic openai google-genai

# 3. Build fastc in release mode.
cargo build --release -p fastc

# 4. Run.
cd benchmarks/cross-lang/first-compile
python3 run.py --n 10
```

### Local Ollama models

Point `OLLAMA_API_URL` at a local server (`http://localhost:11434` or the
full `/api/chat` URL) and register the model on the command line; no key
is needed for `localhost`:

```bash
OLLAMA_API_URL=http://localhost:11434 \
  python3 run.py --mode verify --ollama-model local=qwen3.5:latest --llms local --n 3 --repair 3
```

`--ollama-model NAME=MODEL_ID` can be repeated. Local models on a CPU are
slow; raise `OLLAMA_TIMEOUT_S` (default 300) if calls time out. Ollama's
default context may be only 4096 tokens and it truncates silently; set
`OLLAMA_NUM_CTX=16384` so repair turns (which carry the prove report) fit.
For thinking models such as qwen3.5, `OLLAMA_THINK=false` skips the
reasoning phase, which can otherwise take many minutes per turn on a CPU.

### Ollama Cloud models

The Ollama Cloud catalog is large and changes fast. The harness reads its model list from `ollama_models.json` next to the script:

```json
{
  "glm": "glm-5.1",
  "kimi": "kimi-k2.6",
  "deepseek": "deepseek-v4-pro",
  "qwen": "qwen3.5"
}
```

Each entry registers one logical LLM (the JSON key, e.g. `glm`) backed by the Ollama Cloud model ID (the value). The logical name appears in `--llms` flags, in `results.csv`, and under `responses/<task>/<lang>/<llm>/`. Edit the JSON to add, remove, or update models — no Python changes needed. Comments live as `_comment_*` keys, which the loader strips.

To verify the full provider list the harness sees:

```bash
python3 run.py --dry-run --tasks T1 --langs fastc --llms claude gpt gemini glm kimi deepseek qwen
```

To run *only* a couple of Ollama models against the C variant:

```bash
OLLAMA_API_KEY=... python3 run.py --llms glm kimi --langs c --n 5
```

For a quick sanity check use:

```bash
python3 run.py --dry-run --n 2 --tasks T1 --langs fastc c
```

To run a single cell:

```bash
python3 run.py --tasks T1 --langs fastc --llms claude --n 5
```

## Verify mode: tokens per verified function

```bash
python3 run.py --mode verify --llms claude --n 5 --repair 3
python3 summarize.py --verify            # re-summarize what is on disk
```

Tasks `V1`..`V3` (in `prompts/`) each ask for one function with given
contracts, using the [fastC Agent Skill](../../../skills/fastc/SKILL.md) as
the reference text:

| Task | Function | Required contracts | Needs the model to |
|---|---|---|---|
| V1 | `withdraw(balance, amount)` | `balance >= 0`, `amount >= 0` / `result >= 0` | add `@requires(amount <= balance)` |
| V2 | `add_nonneg(a, b)` | `result >= a` | add `@requires(b >= 0)` |
| V3 | `area(w, h)` | `w`, `h` in 0..=1000 / `0 <= result <= 1000000` | write it correctly |

A trial **passes** when the program compiles (fastC and the C compiler),
`fastc prove` reports nothing `disproved`, and every required contract is
still present. The last condition stops a model from "passing" by deleting
or weakening the specification. With `--repair N`, a failing trial gets up
to N more turns; each turn sends back the compiler errors or the
`fastc prove --output-format json` report (proven obligations omitted).

Each trial is written to `verify/<task>/<llm>/<NN>.json` (every turn's
token usage, latency, obligation counts by status and tier, and the
reason it failed), with the raw responses next to it as
`<NN>.turnK.txt`. `verify-results.csv` aggregates them:

| Column | Meaning |
|---|---|
| `verified` | Trials that passed within the repair budget |
| `tokens_per_verified` | All input + output tokens spent on the cell, failed trials included, divided by `verified` |
| `mean_repairs` | Mean repair turns among verified trials (0 = first answer passed) |
| `auto_discharged_pct` | Proven obligations / all obligations in the verified programs; the rest are runtime checks |
| `median_time_to_pass_s` | Wall-clock from the first request to a verified program, LLM latency included |
| `token_note` | `estimated` (fake model) or `partial` (a provider did not report usage) |

Token usage is recorded for every provider: Anthropic `usage`, OpenAI
`usage`, Gemini `usage_metadata`, and Ollama `prompt_eval_count` /
`eval_count`.

### Offline check

```bash
python3 run.py --mode verify --dry-run --repair 2   # fake model, temp dir
python3 test_harness.py                             # unit tests, no network
```

`--dry-run` swaps every selected LLM for a deterministic fake model whose
first V1/V2 answers leave an obligation disproved and whose repair turn
fixes it, so the whole pipeline (compile, prove, feedback, repair, summary)
runs with no network and writes only to a temporary directory.

### Results so far

Local models only; no paid API was used, so there is no frontier-model
row yet. Run on a CPU (i9-12950HX, no GPU), so the times measure the
hardware more than the language. Raw records are in `verify/`.

| Model | Trials | Verified | First try | Tokens / verified fn | Mean repairs | Auto-discharged | Median time to pass |
|---|---|---|---|---|---|---|---|
| granite4:micro-h (3.2B), up to 3 repairs | 9 (3 per task) | 2 | 2 | 39,319 | 0 | 60% | 110 s |
| qwen3.5:latest (9.7B, `OLLAMA_THINK=false`), up to 2 repairs | 3 (1 per task) | 1 | 0 | 25,351 | 2 | 57% | 370 s |

What happened:

- **granite4:micro-h** (run before the skill's rule about contract
  placement was added) failed mostly by writing `let result = f(...)`
  without a type, and repeated it after seeing the compiler error; once it
  dropped a required contract in every turn. No repair turn turned a
  failure into a pass.
- **qwen3.5** first put the `@requires` / `@ensures` lines inside the
  function body in all three tasks (0/3; the parse error, "expected
  expression", has no hint). After that rule was added to the skill it
  verified V1 through the whole loop: turn 0 a parse error, turn 1
  compiled with `result >= 0` disproved, turn 2 added the prover's
  suggested `@requires((balance - amount) >= 0)` and the postcondition
  became `proven (smt)`. V2 and V3 still failed on syntax.
- "Auto-discharged" is about 60% because each `@requires` is reported as a
  runtime check by design; every `@ensures` and call site in the verified
  programs was proven.

Three verified functions in twelve trials is far too few to estimate
anything. These rows show the pipeline works against real models and
already caught two gaps in the skill; they are not a measure of how fastC
compares. A frontier model and N >= 10 are needed before quoting a number.

## Cost & wall-clock

| Mode | Cells | Trials | API cost | Wall-clock |
|---|---|---|---|---|
| Stdlib three, N=10 (claude / gpt / gemini) | 3 × 5 × 3 = 45 | 450 | ~$5–8 | ~60–90 min |
| Stdlib + 4 Ollama models, N=10 | 3 × 5 × 7 = 105 | 1050 | ~$10–20 | ~2.5–4 hr |
| Single LLM, N=10 | 3 × 5 × 1 = 15 | 150 | ~$0.50–$2 | ~15–25 min |
| Sanity run, --dry-run | n/a | 0 | $0 | < 1 sec |

Ollama Cloud pricing is per-model and not fixed in this doc — check [ollama.com](https://ollama.com/) for current rates. The "~$10–20" figure assumes mid-range pricing across the four default Ollama models.

The harness is **idempotent on responses**: if a trial's response file already exists, the LLM is not re-called. This lets you resume a partial run without paying twice and lets you re-compile (e.g., after fixing a compiler bug) without re-prompting.

### Rate-limit throttle

Ollama Cloud doesn't publish a per-key rate limit in the public docs. If you hit `HTTPError 429` (or similar) during a run, throttle with:

```bash
python3 run.py --llms glm kimi --sleep-ms 500
```

`--sleep-ms` pauses N milliseconds between LLM calls. Per-trial response files are still written for errored trials (with a `# ERROR:` header) so you can `cat responses/T1/c/glm/03.txt` to see exactly which trial failed and why. Re-running with `--sleep-ms` set higher will pick up where the previous run left off — error-marked files don't count as "already done", so they'll be retried.

## Honest framing

- **N=10 is small.** Pass-rate uncertainty at N=10 is ±15 percentage points at 95% confidence. The benchmark gives a directional answer — "fastC pass rate is meaningfully above / below Rust" — not a research-grade one.
- **"First compile" means the language's release-mode invocation exits 0.** It does not check the program produces the right output. A program that compiles but returns the wrong answer counts as a pass here. Correctness-on-first-try is the next benchmark axis.
- **Prompt design matters.** We give every language the same task description plus a one-screen cheat sheet at the end. Cheat sheets are normalized for length and depth across languages so no language is unfairly helped or starved.
- **Cheat sheet quality directly affects pass rate.** A bad cheat sheet for fastC would tank its number unfairly. The current cheat sheets are the best honest summary we can write; if you spot a bug or missing detail, fix the cheat sheet in `cheatsheets/<lang>.md` and re-run.
- **LLM nondeterminism.** Two runs of the same cell can produce different pass rates. The committed `results.csv` is one run's golden data, with date and provider list at the top. Re-running gives results within ±20pp per cell.
- **Ollama Cloud latency variance.** The four default Ollama models (GLM, Kimi, DeepSeek, Qwen) are open-weight and routed through a shared inference fleet. Per-request latency varies more than the proprietary three; the harness uses a per-request timeout (`OLLAMA_TIMEOUT_S`, default 300 s), after which the trial counts as a failure rather than hanging the run. If a single model is consistently timing out, exclude it via `--llms` or check its dedicated status page.

## Current results

`results.csv` holds one run against four Ollama Cloud models (GLM, Kimi,
DeepSeek, Qwen) with N=3 trials per cell, some cells smaller because
requests errored. fastC compiled 3/3 for every model on T1 sum_array.

### Sample size: what "12 of 12 on T1" does and does not show

The project README and docs cite fastC's T1 result as 12/12. That is four
models x N=3 trials on one easy task. It is a real result, but a small
one:

- **3/3 per model** is consistent with a true pass rate as low as 29%
  (95% Clopper-Pearson lower bound). Pooled, **12/12** is consistent with
  a rate as low as 74%, and pooling assumes the four models behave alike.
- **C also scored 12/12** on T1 in the same run, so T1 cannot separate
  fastC from C. Rust was 9/10 and Zig 8/10 with failed requests excluded.
- **The harness checks compilation**, not output: a program that compiles
  and prints the wrong sum counts as a pass.
- **Harder tasks were run on fewer models** and are worse for fastC:
  T4 0/3 (GLM) and T5 2/6 (DeepSeek, GLM, Kimi), against 3/3 for C on both.
- The 0/9 to 12/12 change came from rewriting the cheatsheet, so it
  measures cheatsheet quality as much as the language.

Read it as "with a faithful cheatsheet, capable models write trivial fastC
as reliably as trivial C", not as evidence that fastC is easier to get
right. Re-baselining needs N >= 10 per cell and the harder tasks for every
model; verify mode above is the start of that.

## Reproducing without API keys

If you want to audit the harness logic without paying for LLM calls, every committed per-trial response under `responses/<task>/<lang>/<llm>/<trial>.txt` is re-compilable from local — the script's idempotency means you can edit a response file and re-run to see whether your edit compiles. This lets reviewers verify the compile-check logic independently of LLM behavior.

(Currently no responses are committed; once the headline run happens they'll be checked in or, for large runs, lz4-compressed and committed as one archive — decision in the commit that lands the data.)
