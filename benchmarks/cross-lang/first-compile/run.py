#!/usr/bin/env python3
"""First-compile and agent-efficiency harness.

Two modes:

- ``--mode compile`` (default): for each (task, language, LLM) triple,
  send the prompt N times, extract the code block from each response,
  compile it and record pass/fail. Writes per-cell aggregates to
  results.csv and per-trial responses to
  responses/<task>/<lang>/<llm>/<trial>.txt (token usage next to each
  response in <trial>.usage.json).

- ``--mode verify``: fastC only, on the contract tasks V1..V3. A trial
  passes when the program compiles AND ``fastc prove`` reports nothing
  disproved AND the contracts the task requires are still there. With
  ``--repair N`` a failing trial gets up to N more turns, each fed the
  compiler errors or the ``fastc prove --output-format json`` report.
  Every trial is recorded in verify/<task>/<llm>/<trial>.json (turns,
  tokens, obligation counts by status, time to pass); summarize.py
  --verify turns those into tokens per verified function, repair
  iterations, % auto-discharged and time to pass.

LLM providers (the script skips providers with unset keys):
- Claude via ANTHROPIC_API_KEY (anthropic SDK)
- GPT-4o via OPENAI_API_KEY (openai SDK)
- Gemini 2.5 Pro via GOOGLE_API_KEY (google-genai SDK)
- Ollama models, one logical LLM per entry in ollama_models.json or per
  ``--ollama-model NAME=MODEL_ID``. The endpoint is OLLAMA_API_URL
  (default https://ollama.com/api/chat, which needs OLLAMA_API_KEY). A
  local server needs no key:
      OLLAMA_API_URL=http://localhost:11434/api/chat
- ``fake``: a deterministic offline model with canned answers, for
  testing the pipeline. ``--dry-run`` swaps every selected LLM for it and
  writes to a temporary directory, so nothing is called or overwritten.

Every provider reports token usage (input and output) per call.

Run:
    python3 run.py --tasks T1 --langs fastc --llms claude --n 3
    OLLAMA_API_KEY=... python3 run.py --llms glm kimi --n 5
    OLLAMA_API_URL=http://localhost:11434/api/chat \\
        python3 run.py --mode verify --ollama-model local=qwen3.5:latest \\
        --llms local --n 3 --repair 3
    python3 run.py --mode verify --dry-run --repair 2     # offline
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable
from urllib.parse import urlparse

BASE = Path(__file__).resolve().parent
REPO = BASE.parent.parent.parent
RUNTIME = REPO / "runtime"
FASTC = REPO / "target" / "release" / "fastc"
SKILL = REPO / "skills" / "fastc" / "SKILL.md"

TASKS = ["T1", "T2", "T3", "T4", "T5"]
VERIFY_TASKS = ["V1", "V2", "V3"]
LANGS = ["fastc", "c", "rust", "zig", "go"]
# Built-in providers; Ollama models from ollama_models.json are
# appended after the file loads.
LLMS = ["claude", "gpt", "gemini"]

# Contracts each verify task must still carry when it passes, as
# (function, clause, goal). Goals are compared after normalising
# whitespace and outer parentheses, against the `goal` that
# `fastc prove --output-format json` reports.
VERIFY_REQUIRED: dict[str, list[tuple[str, str, str]]] = {
    "V1": [("withdraw", "requires", "balance >= 0"),
           ("withdraw", "requires", "amount >= 0"),
           ("withdraw", "ensures", "result >= 0")],
    "V2": [("add_nonneg", "ensures", "result >= a")],
    "V3": [("area", "requires", "w >= 0"),
           ("area", "requires", "h >= 0"),
           ("area", "requires", "w <= 1000"),
           ("area", "requires", "h <= 1000"),
           ("area", "ensures", "result >= 0"),
           ("area", "ensures", "result <= 1000000")],
}

DEFAULT_OLLAMA_URL = "https://ollama.com/api/chat"


def ollama_api_url() -> str:
    """OLLAMA_API_URL, accepting either the full /api/chat endpoint or
    a server base such as http://localhost:11434."""
    url = os.environ.get("OLLAMA_API_URL", DEFAULT_OLLAMA_URL).rstrip("/")
    if not url.endswith("/api/chat"):
        url += "/api/chat"
    return url


def ollama_is_local(url: str | None = None) -> bool:
    host = urlparse(url or ollama_api_url()).hostname or ""
    return host in ("localhost", "127.0.0.1", "::1")


# The long fastC cheatsheet + json_tokenizer task (T3) regularly pushes
# Ollama Cloud's response time past 2 minutes; local models on a CPU can
# be slower still. Override with OLLAMA_TIMEOUT_S.
OLLAMA_TIMEOUT_S = int(os.environ.get("OLLAMA_TIMEOUT_S", "300"))

LANG_FILE_EXT = {"fastc": "fc", "c": "c", "rust": "rs", "zig": "zig", "go": "go"}
LANG_NAME = {"fastc": "fastC", "c": "C", "rust": "Rust", "zig": "Zig", "go": "Go"}
CHEATSHEET = {"fastc": "fc.md", "c": "c.md", "rust": "rs.md", "zig": "zig.md", "go": "go.md"}


# ----- Prompt assembly -------------------------------------------------------


def skill_text() -> str:
    """SKILL.md without its YAML frontmatter: the verify-mode reference."""
    text = SKILL.read_text()
    return re.sub(r"\A---\n.*?\n---\n", "", text, count=1, flags=re.DOTALL).lstrip()


def build_prompt(task: str, lang: str, reference: str = "cheatsheet") -> str:
    task_text = (BASE / "prompts" / f"{task}.md").read_text()
    if reference == "skill":
        ref_text = skill_text()
    else:
        ref_text = (BASE / "cheatsheets" / CHEATSHEET[lang]).read_text()
    return task_text.replace("{LANG}", LANG_NAME[lang]) + "\n\n---\n\n" + ref_text


# ----- Provider calls --------------------------------------------------------


@dataclass
class Completion:
    text: str
    input_tokens: int | None
    output_tokens: int | None
    seconds: float
    estimated: bool = False   # token counts guessed, not reported by the API

    def usage(self) -> dict:
        return {"input_tokens": self.input_tokens, "output_tokens": self.output_tokens,
                "seconds": round(self.seconds, 3), "estimated": self.estimated}


Messages = list[dict]
Provider = Callable[[Messages], Completion]


def call_claude(messages: Messages) -> Completion:
    import anthropic

    t0 = time.monotonic()
    msg = anthropic.Anthropic().messages.create(
        model="claude-sonnet-4-6", max_tokens=4096, messages=messages)
    return Completion(msg.content[0].text, msg.usage.input_tokens,
                      msg.usage.output_tokens, time.monotonic() - t0)


def call_gpt(messages: Messages) -> Completion:
    from openai import OpenAI

    t0 = time.monotonic()
    resp = OpenAI().chat.completions.create(
        model="gpt-4o", max_tokens=4096, messages=messages)
    u = resp.usage
    return Completion(resp.choices[0].message.content,
                      u.prompt_tokens if u else None,
                      u.completion_tokens if u else None, time.monotonic() - t0)


def call_gemini(messages: Messages) -> Completion:
    from google import genai

    contents = [{"role": "model" if m["role"] == "assistant" else "user",
                 "parts": [{"text": m["content"]}]} for m in messages]
    t0 = time.monotonic()
    resp = genai.Client().models.generate_content(model="gemini-2.5-pro", contents=contents)
    u = getattr(resp, "usage_metadata", None)
    return Completion(resp.text,
                      getattr(u, "prompt_token_count", None),
                      getattr(u, "candidates_token_count", None), time.monotonic() - t0)


def ollama_call(model_id: str, messages: Messages) -> Completion:
    """POST to an Ollama /api/chat endpoint with stdlib urllib.

    Sends OLLAMA_API_KEY as a bearer token when it is set (required by
    Ollama Cloud, not by a local server), OLLAMA_NUM_CTX as the context
    size when set, and `think: false` when OLLAMA_THINK=false. Token usage comes from the response's
    prompt_eval_count / eval_count.

    Enforces a hard wall-clock cap via SIGALRM because urllib's
    `timeout=` only bounds individual socket reads; a server that
    dribbles bytes could otherwise hang the call indefinitely."""
    import signal
    import urllib.request

    headers = {"Content-Type": "application/json"}
    if os.environ.get("OLLAMA_API_KEY"):
        headers["Authorization"] = f"Bearer {os.environ['OLLAMA_API_KEY']}"
    body: dict = {"model": model_id, "messages": messages, "stream": False}
    if os.environ.get("OLLAMA_NUM_CTX"):
        # Ollama's default context can be as small as 4096 tokens and it
        # truncates silently; repair turns with a prove report can exceed it.
        body["options"] = {"num_ctx": int(os.environ["OLLAMA_NUM_CTX"])}
    if os.environ.get("OLLAMA_THINK", "").lower() in ("0", "false", "no"):
        # Thinking models (qwen3.5, ...) can spend many minutes reasoning on
        # a CPU; `think: false` asks Ollama to skip that.
        body["think"] = False
    payload = json.dumps(body).encode("utf-8")
    req = urllib.request.Request(ollama_api_url(), data=payload,
                                 headers=headers, method="POST")

    def _alarm_handler(signum, frame):
        raise TimeoutError(f"ollama_call wall-clock timeout after {OLLAMA_TIMEOUT_S}s")

    prev_handler = signal.signal(signal.SIGALRM, _alarm_handler)
    signal.alarm(OLLAMA_TIMEOUT_S)
    t0 = time.monotonic()
    try:
        with urllib.request.urlopen(req, timeout=OLLAMA_TIMEOUT_S) as resp:
            body = json.loads(resp.read().decode("utf-8"))
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGALRM, prev_handler)
    return Completion(body["message"]["content"], body.get("prompt_eval_count"),
                      body.get("eval_count"), time.monotonic() - t0)


def make_ollama_caller(model_id: str) -> Provider:
    def call(messages: Messages) -> Completion:
        return ollama_call(model_id, messages)
    return call


# ----- Fake model (offline pipeline test) -----------------------------------

_FAKE_FIRST = {
    # First answers are realistic mistakes: they compile but leave an
    # obligation disproved, so a repair turn is needed.
    "V1": """@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn withdraw(balance: i32, amount: i32) -> i32 {
    return (balance - amount);
}
""",
    "V2": """@ensures(result >= a)
fn add_nonneg(a: i32, b: i32) -> i32 {
    return (a + b);
}
""",
    "V3": """@requires(w >= 0)
@requires(h >= 0)
@requires(w <= 1000)
@requires(h <= 1000)
@ensures(result >= 0)
@ensures(result <= 1000000)
fn area(w: i32, h: i32) -> i32 {
    return (w * h);
}
""",
}
_FAKE_FIX = {
    "V1": ("@ensures(result >= 0)", "@requires(amount <= balance)\n@ensures(result >= 0)"),
    "V2": ("@ensures(result >= a)", "@requires(b >= 0)\n@ensures(result >= a)"),
}
_FAKE_MAIN = {
    "V1": "withdraw(100, 30)", "V2": "add_nonneg(40, 2)", "V3": "area(30, 40)",
}


def _fake_task(messages: Messages) -> str | None:
    m = re.search(r"# Task (\w+):", messages[0]["content"])
    return m.group(1) if m else None


def call_fake(messages: Messages) -> Completion:
    """Deterministic stand-in for an LLM. Verify tasks: the first answer
    has a disproved obligation (V1, V2) or is already right (V3); any
    later turn returns the fix. T1 fastC: the verified cheatsheet
    program. Anything else: an answer with no code block."""
    task = _fake_task(messages)
    turn = sum(1 for m in messages if m["role"] == "assistant")
    if task in _FAKE_FIRST:
        body = _FAKE_FIRST[task]
        if turn > 0 and task in _FAKE_FIX:
            body = body.replace(*_FAKE_FIX[task])
        text = ("```fastc\nuse io::print_int;\n\n" + body +
                f"\nfn main() -> i32 {{\n    print_int({_FAKE_MAIN[task]});\n"
                "    return 0;\n}\n```\n")
    elif task == "T1" and "write a self-contained fastc" in messages[0]["content"].lower():
        text = ("```fastc\nuse io::print_int;\n\nfn sum(v: ref(Vec[i32])) -> i64 {\n"
                "    let total: i64 = cast(i64, 0);\n    let i: usize = cast(usize, 0);\n"
                "    while (i < vec::len(v)) {\n"
                "        total = (total + cast(i64, vec::get(v, i)));\n"
                "        i = (i + cast(usize, 1));\n    }\n    return total;\n}\n\n"
                "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n"
                "    for (let k: i32 = 1; (k <= 10); k = (k + 1)) {\n"
                "        vec::push(addrm(v), k);\n    }\n"
                "    print_int(cast(i32, sum(addr(v))));\n    return 0;\n}\n```\n")
    else:
        text = "The fake model only answers fastC tasks."
    prompt_chars = sum(len(m["content"]) for m in messages)
    # ~4 characters per token; marked estimated in the records.
    return Completion(text, prompt_chars // 4, len(text) // 4, 0.0, estimated=True)


PROVIDERS: dict[str, Provider] = {
    "claude": call_claude,
    "gpt": call_gpt,
    "gemini": call_gemini,
    "fake": call_fake,
}
OLLAMA_MODEL_IDS: dict[str, str] = {}


# ----- Ollama model registry -------------------------------------------------


def load_ollama_models() -> dict[str, str]:
    """Read ollama_models.json next to this script. Each non-underscore
    key is a logical LLM name (appears in --llms / results.csv /
    responses/); the value is the Ollama model ID sent in the request.
    Returns {} if the file is missing."""
    cfg = BASE / "ollama_models.json"
    if not cfg.exists():
        return {}
    raw = json.loads(cfg.read_text())
    return {k: v for k, v in raw.items() if not k.startswith("_")}


def register_ollama_model(logical: str, model_id: str) -> None:
    PROVIDERS[logical] = make_ollama_caller(model_id)
    OLLAMA_MODEL_IDS[logical] = model_id
    if logical not in LLMS:
        LLMS.append(logical)


OLLAMA_MODELS = load_ollama_models()
for _logical, _model_id in OLLAMA_MODELS.items():
    register_ollama_model(_logical, _model_id)


# ----- Code extraction -------------------------------------------------------


CODE_BLOCK_RE = re.compile(r"```[a-zA-Z0-9_+\-]*\n(.*?)```", re.DOTALL)


def extract_code(response: str, lang: str) -> str | None:
    # Prefer a fenced block tagged with the language, then any fenced
    # block, then the whole response.
    for m in CODE_BLOCK_RE.finditer(response):
        head = response[: m.start()]
        if LANG_NAME[lang].lower() in head.lower()[-200:]:
            return m.group(1)
    matches = CODE_BLOCK_RE.findall(response)
    if matches:
        return matches[0]
    return response.strip() or None


# ----- Compile attempts ------------------------------------------------------


def try_compile(code: str, lang: str, workdir: Path) -> tuple[bool, str]:
    """Return (passed, stderr)."""
    ext = LANG_FILE_EXT[lang]
    src = workdir / f"prog.{ext}"
    src.write_text(code)
    out = workdir / "prog"

    if lang == "fastc":
        c_out = workdir / "prog.c"
        r = subprocess.run(
            [str(FASTC), "compile", str(src), "-o", str(c_out)],
            capture_output=True, text=True, timeout=30,
        )
        if r.returncode != 0:
            return False, r.stderr
        r = subprocess.run(
            ["cc", "-O2", f"-I{RUNTIME}", str(c_out), "-o", str(out)],
            capture_output=True, text=True, timeout=30,
        )
        return r.returncode == 0, r.stderr
    if lang == "c":
        r = subprocess.run(
            ["gcc", "-O2", str(src), "-o", str(out)],
            capture_output=True, text=True, timeout=30,
        )
        return r.returncode == 0, r.stderr
    if lang == "rust":
        r = subprocess.run(
            ["rustc", "-O", str(src), "-o", str(out)],
            capture_output=True, text=True, timeout=60,
        )
        return r.returncode == 0, r.stderr
    if lang == "zig":
        r = subprocess.run(
            ["zig", "build-exe", "-O", "ReleaseFast", "-lc",
             "--name", "prog", str(src)],
            cwd=str(workdir), capture_output=True, text=True, timeout=60,
        )
        return r.returncode == 0, r.stderr
    if lang == "go":
        go_bin = os.environ.get("GO_BIN")
        if not go_bin:
            for cand in ["/opt/homebrew/Cellar/go/1.26.3/bin/go",
                         "/usr/local/go/bin/go"]:
                if Path(cand).exists():
                    go_bin = cand
                    break
        if not go_bin:
            return False, "go binary not found"
        gosrc = workdir / "main.go"
        gosrc.write_text(code)
        r = subprocess.run(
            [go_bin, "build", "-o", str(out), str(gosrc)],
            cwd=str(workdir), capture_output=True, text=True, timeout=60,
        )
        return r.returncode == 0, r.stderr
    raise ValueError(f"unknown lang: {lang}")


# ----- Verification ----------------------------------------------------------


def _norm_goal(goal: str) -> str:
    """Collapse whitespace and strip parentheses that wrap the whole goal."""
    g = re.sub(r"\s+", " ", goal.strip())
    while g.startswith("(") and g.endswith(")"):
        depth = 0
        for i, ch in enumerate(g):
            depth += ch == "("
            depth -= ch == ")"
            if depth == 0 and i < len(g) - 1:
                return g
        g = g[1:-1].strip()
    return g


def run_prove(workdir: Path, src_name: str = "prog.fc") -> dict | None:
    """`fastc prove --output-format json` in `workdir`; the parsed report,
    or None if fastc could not produce one."""
    r = subprocess.run([str(FASTC), "prove", src_name, "--output-format", "json"],
                       cwd=str(workdir), capture_output=True, text=True, timeout=120)
    try:
        return json.loads(r.stdout)
    except json.JSONDecodeError:
        return None


def obligation_counts(report: dict) -> dict:
    obs = report.get("obligations", [])
    counts = {s: sum(1 for o in obs if o.get("status") == s)
              for s in ("proven", "runtime", "unknown", "disproved")}
    counts["total"] = len(obs)
    counts["proven_syntactic"] = sum(1 for o in obs if o.get("tier") == "syntactic")
    counts["proven_smt"] = sum(1 for o in obs if o.get("tier") == "smt")
    counts["proven_interval"] = sum(1 for o in obs if o.get("tier") == "interval")
    return counts


def missing_contracts(task: str, report: dict) -> list[str]:
    have = {(o.get("function"), o.get("clause"), _norm_goal(o.get("goal", "")))
            for o in report.get("obligations", [])}
    return [f"@{clause}({goal}) on {fn}"
            for fn, clause, goal in VERIFY_REQUIRED.get(task, [])
            if (fn, clause, _norm_goal(goal)) not in have]


def evaluate_fastc(task: str, code: str | None, workdir: Path) -> dict:
    """Compile, link and prove one candidate. Returns a turn record
    with `passed` and, when it failed, the `feedback` to send back."""
    workdir.mkdir(parents=True, exist_ok=True)
    rec: dict = {"compiled": False, "passed": False, "obligations": None,
                 "missing_contracts": []}
    if code is None:
        rec["feedback"] = ("Your reply had no fenced code block. Reply with the complete "
                           "program in exactly one fenced code block.")
        return rec
    ok, err = try_compile(code, "fastc", workdir)
    if not ok:
        rec["compile_error"] = err[-3000:]
        rec["feedback"] = ("The program does not compile. Compiler output:\n\n```\n"
                           f"{err.strip()[-3000:]}\n```\n\nFix it and reply with the complete "
                           "corrected program in exactly one fenced code block.")
        return rec
    rec["compiled"] = True
    report = run_prove(workdir)
    if report is None:
        rec["feedback"] = "fastc prove failed to run on the program."
        return rec
    counts = obligation_counts(report)
    rec["obligations"] = counts
    rec["missing_contracts"] = missing_contracts(task, report)
    if counts["disproved"] == 0 and not rec["missing_contracts"]:
        rec["passed"] = True
        return rec
    parts = []
    if counts["disproved"]:
        unresolved = dict(report)
        unresolved["obligations"] = [o for o in report["obligations"]
                                     if o.get("status") != "proven"]
        parts.append("`fastc prove --output-format json` reports disproved obligations "
                     "(proven ones omitted):\n\n```json\n"
                     + json.dumps(unresolved, indent=2) + "\n```\n\n"
                     "For each disproved obligation, read its `counterexample` and "
                     "`suggestion`. Fix the code or add the suggested `@requires`. "
                     "Do not weaken or remove the contracts the task requires.")
    if rec["missing_contracts"]:
        parts.append("These required contracts are missing or were changed: "
                     + "; ".join(rec["missing_contracts"]) + ". Restore them exactly.")
    rec["feedback"] = "\n\n".join(parts) + ("\n\nReply with the complete corrected program "
                                            "in exactly one fenced code block.")
    return rec


def run_verify_trial(task: str, llm: str, trial: int, max_repairs: int,
                     provider: Provider, rec_path: Path, work: Path) -> dict:
    """One verify-mode trial: initial answer plus up to `max_repairs`
    repair turns. Writes the record (and each turn's raw response)
    next to `rec_path` and returns it."""
    prompt = build_prompt(task, "fastc", reference="skill")
    messages: Messages = [{"role": "user", "content": prompt}]
    record: dict = {"task": task, "llm": llm, "model": OLLAMA_MODEL_IDS.get(llm, llm),
                    "trial": trial, "max_repairs": max_repairs, "turns": [],
                    "passed": False, "repairs": None, "time_to_pass_s": None}
    t0 = time.monotonic()
    for turn in range(max_repairs + 1):
        try:
            comp = provider(messages)
        except Exception as e:  # noqa: BLE001 - provider errors are data here
            record["error"] = f"{type(e).__name__}: {e}"
            break
        rec_path.with_suffix(f".turn{turn}.txt").write_text(comp.text)
        result = evaluate_fastc(task, extract_code(comp.text, "fastc"), work / f"turn{turn}")
        feedback = result.pop("feedback", None)
        record["turns"].append({**comp.usage(), **result})
        if result["passed"]:
            record["passed"] = True
            record["repairs"] = turn
            record["time_to_pass_s"] = round(time.monotonic() - t0, 3)
            break
        messages += [{"role": "assistant", "content": comp.text},
                     {"role": "user", "content": feedback}]
    record["elapsed_s"] = round(time.monotonic() - t0, 3)
    turns = record["turns"]
    record["input_tokens"] = sum(t["input_tokens"] or 0 for t in turns)
    record["output_tokens"] = sum(t["output_tokens"] or 0 for t in turns)
    record["tokens_complete"] = all(t["input_tokens"] is not None and
                                    t["output_tokens"] is not None for t in turns)
    record["tokens_estimated"] = any(t["estimated"] for t in turns)
    rec_path.write_text(json.dumps(record, indent=2) + "\n")
    return record


def run_verify(tasks: list[str], providers: dict[str, Provider], n: int,
               max_repairs: int, out_root: Path, work_root: Path,
               sleep_ms: int) -> list[dict]:
    records = []
    for task in tasks:
        for llm, provider in providers.items():
            print(f"  {task} / fastc / {llm}: ", end="", flush=True)
            rec_dir = out_root / "verify" / task / llm
            rec_dir.mkdir(parents=True, exist_ok=True)
            for trial in range(n):
                rec_path = rec_dir / f"{trial:02d}.json"
                if rec_path.exists():
                    cached = json.loads(rec_path.read_text())
                    if "error" not in cached and cached.get("max_repairs") == max_repairs:
                        records.append(cached)
                        print("c", end="", flush=True)
                        continue
                rec = run_verify_trial(task, llm, trial, max_repairs, provider,
                                       rec_path, work_root / task / llm / f"{trial:02d}")
                records.append(rec)
                mark = "!" if "error" in rec else (str(rec["repairs"]) if rec["passed"] else "x")
                print(mark, end="", flush=True)
                if sleep_ms > 0:
                    time.sleep(sleep_ms / 1000.0)
            print()
    return records


# ----- Compile mode ----------------------------------------------------------


@dataclass
class CellResult:
    task: str
    lang: str
    llm: str
    trials: int
    passes: int
    input_tokens: int = 0
    output_tokens: int = 0
    trials_with_usage: int = 0

    @property
    def pass_rate(self) -> float:
        return self.passes / self.trials if self.trials else 0.0


def read_usage(usage_file: Path) -> tuple[int, int] | None:
    """(input, output) tokens from a <trial>.usage.json, if recorded."""
    if not usage_file.exists():
        return None
    u = json.loads(usage_file.read_text())
    if u.get("input_tokens") is None or u.get("output_tokens") is None:
        return None
    return u["input_tokens"], u["output_tokens"]


def run_cell(task: str, lang: str, llm: str, n: int, provider: Provider,
             out_root: Path, work_root: Path, sleep_ms: int = 0) -> CellResult:
    print(f"  {task} / {lang} / {llm}: ", end="", flush=True)
    prompt = build_prompt(task, lang)
    cell = CellResult(task=task, lang=lang, llm=llm, trials=0, passes=0)
    resp_dir = out_root / "responses" / task / lang / llm
    resp_dir.mkdir(parents=True, exist_ok=True)
    for trial in range(n):
        resp_file = resp_dir / f"{trial:02d}.txt"
        usage_file = resp_dir / f"{trial:02d}.usage.json"
        # Error-marked response files are cache misses so a rerun (with
        # --sleep-ms, or after a key swap) retries them.
        cached = resp_file.exists() and not resp_file.read_text().startswith("# ERROR:")
        if cached:
            response = resp_file.read_text()
        else:
            try:
                comp = provider([{"role": "user", "content": prompt}])
            except Exception as e:  # noqa: BLE001
                print("!", end="", flush=True)
                resp_file.write_text(f"# ERROR: {type(e).__name__}: {e}\n")
                if sleep_ms > 0:
                    time.sleep(sleep_ms / 1000.0)
                continue
            response = comp.text
            resp_file.write_text(response)
            usage_file.write_text(json.dumps(comp.usage()) + "\n")
            if sleep_ms > 0:
                time.sleep(sleep_ms / 1000.0)
        usage = read_usage(usage_file)
        if usage:
            cell.input_tokens += usage[0]
            cell.output_tokens += usage[1]
            cell.trials_with_usage += 1
        code = extract_code(response, lang)
        cell.trials += 1
        if code is None:
            print("-", end="", flush=True)
            continue
        work = work_root / f"trial_{trial:02d}"
        work.mkdir(parents=True, exist_ok=True)
        ok, _err = try_compile(code, lang, work)
        if ok:
            cell.passes += 1
            print("+", end="", flush=True)
        else:
            print("x", end="", flush=True)
    print(f"  ({cell.passes}/{cell.trials})")
    return cell


RESULTS_HEADER = ["task", "language", "llm", "trials", "passes", "pass_rate",
                  "input_tokens", "output_tokens", "trials_with_usage"]


def write_results_csv(path: Path, results: list[CellResult], header: list[str]) -> None:
    with path.open("w", newline="") as f:
        for line in header:
            f.write(f"# {line}\n")
        w = csv.writer(f)
        w.writerow(RESULTS_HEADER)
        for r in results:
            w.writerow([r.task, r.lang, r.llm, r.trials, r.passes, f"{r.pass_rate:.2f}",
                        r.input_tokens, r.output_tokens, r.trials_with_usage])


# ----- Main ------------------------------------------------------------------


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mode", choices=["compile", "verify"], default="compile")
    ap.add_argument("--n", type=int, default=10)
    ap.add_argument("--tasks", nargs="*", default=None,
                    help=f"default: {' '.join(TASKS)} (compile) or "
                         f"{' '.join(VERIFY_TASKS)} (verify)")
    ap.add_argument("--langs", nargs="*", default=LANGS)
    ap.add_argument("--llms", nargs="*", default=None)
    ap.add_argument("--ollama-model", action="append", default=[], metavar="NAME=MODEL_ID",
                    help="register an extra Ollama model, e.g. local=qwen3.5:latest")
    ap.add_argument("--repair", type=int, default=0, metavar="N",
                    help="verify mode: up to N repair turns fed with fastc errors "
                         "or the fastc prove JSON report")
    ap.add_argument("--out", type=Path, default=None,
                    help="where responses/, verify/ and the CSVs go (default: next to "
                         "this script; a temporary directory with --dry-run)")
    ap.add_argument("--dry-run", action="store_true",
                    help="run the whole pipeline with the offline fake model instead "
                         "of the selected LLMs; writes to a temporary directory")
    ap.add_argument("--sleep-ms", type=int, default=0,
                    help="sleep this many milliseconds between LLM calls")
    args = ap.parse_args(argv)

    for spec in args.ollama_model:
        logical, sep, model_id = spec.partition("=")
        if not sep or not logical or not model_id:
            print(f"error: --ollama-model expects NAME=MODEL_ID, got {spec!r}",
                  file=sys.stderr)
            return 1
        register_ollama_model(logical, model_id)

    if args.tasks is None:
        args.tasks = VERIFY_TASKS if args.mode == "verify" else TASKS
    if args.llms is None:
        args.llms = ["fake"] if args.dry_run else list(LLMS)

    provider_key = {"claude": "ANTHROPIC_API_KEY", "gpt": "OPENAI_API_KEY",
                    "gemini": "GOOGLE_API_KEY"}
    providers: dict[str, Provider] = {}
    for llm in args.llms:
        if llm not in PROVIDERS:
            print(f"error: unknown LLM '{llm}'. Known: {', '.join(sorted(PROVIDERS))}",
                  file=sys.stderr)
            return 1
        if args.dry_run or llm == "fake":
            providers[llm] = call_fake
        elif llm in OLLAMA_MODEL_IDS:
            if os.environ.get("OLLAMA_API_KEY") or ollama_is_local():
                providers[llm] = PROVIDERS[llm]
            else:
                print(f"skipping {llm}: OLLAMA_API_KEY not set and OLLAMA_API_URL "
                      f"({ollama_api_url()}) is not local", file=sys.stderr)
        elif os.environ.get(provider_key[llm]):
            providers[llm] = PROVIDERS[llm]
        else:
            print(f"skipping {llm}: {provider_key[llm]} not set", file=sys.stderr)
    if not providers:
        print("error: no LLM provider available, nothing to run", file=sys.stderr)
        return 1

    if not FASTC.exists():
        print(f"error: {FASTC} not found. run: cargo build --release -p fastc",
              file=sys.stderr)
        return 1

    if args.out is not None:
        out_root = args.out
    elif args.dry_run:
        out_root = Path(tempfile.mkdtemp(prefix="first_compile_dry_"))
    else:
        out_root = BASE
    out_root.mkdir(parents=True, exist_ok=True)
    work_root = Path(tempfile.mkdtemp(prefix="first_compile_work_"))
    print(f"out dir: {out_root}\nwork dir: {work_root}")
    if not args.dry_run and any(llm in OLLAMA_MODEL_IDS for llm in providers):
        print(f"ollama endpoint: {ollama_api_url()}")

    stamp = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    dry = " (dry run, fake model)" if args.dry_run else ""
    if args.mode == "verify":
        unknown = [t for t in args.tasks if t not in VERIFY_REQUIRED]
        if unknown:
            print(f"error: verify mode tasks are {', '.join(VERIFY_TASKS)}; got {unknown}",
                  file=sys.stderr)
            return 1
        records = run_verify(args.tasks, providers, args.n, args.repair,
                             out_root, work_root, args.sleep_ms)
        import summarize  # local import: summarize imports this module
        rows = summarize.verify_rows(records)
        csv_path = out_root / "verify-results.csv"
        models = ", ".join(f"{k}={OLLAMA_MODEL_IDS.get(k, k)}" for k in providers)
        summarize.write_verify_csv(csv_path, rows, [
            "fastC agent-efficiency benchmark (verify mode)",
            f"Generated: {stamp}{dry}",
            f"LLMs: {models}",
            f"Trials per cell: {args.n}; max repair turns: {args.repair}",
        ])
        print(summarize.verify_table(rows))
        print(f"results: {csv_path}")
        return 0

    results = [
        run_cell(task, lang, llm, args.n, providers[llm], out_root,
                 work_root / task / lang / llm, sleep_ms=args.sleep_ms)
        for task in args.tasks for lang in args.langs for llm in providers
    ]
    out_csv = out_root / "results.csv"
    write_results_csv(out_csv, results, [
        "fastC first-compile-success-rate benchmark",
        f"Generated: {stamp}{dry}",
        f"Providers: {', '.join(providers)}",
        f"Trials per cell: {args.n}",
    ])
    print(f"results: {out_csv}")
    return 0


sys.path.insert(0, str(BASE))

if __name__ == "__main__":
    sys.exit(main())
