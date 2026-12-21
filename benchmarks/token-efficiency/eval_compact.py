#!/usr/bin/env python3
"""Model eval for RFC 0010: the same tasks, written in current fastC or
in the compact dialect, compiled, proved and run with today's fastc.

Two arms that differ only in the reference text appended to the prompt:

- `current`: the fastC Agent Skill (skills/fastc/SKILL.md), as run.py's
  verify mode sends it;
- `compact`: references/compact.md, the same text with the syntax section
  rewritten for the compact dialect.

Compact-arm answers go through desugar.py before compiling, so they are
judged by the real compiler and prover. The current arm is compiled as
written: a current-arm model that writes `let x = 5;` fails, as it would
today.

A trial passes when the program compiles, `fastc prove` reports nothing
disproved, the task's required contracts are intact (run.py's check),
and the binary prints the expected output. With --repair N a failing
trial gets up to N more turns with the compiler, prover or output
feedback.

Per trial (records/<arm>/<task>/<llm>/<NN>.json): every turn's provider
token usage, the answer's code size in o200k tokens (if tiktoken is
importable) and characters, whether desugaring changed it, compile /
prove / output results, repairs and time to pass. summary.md and
summary.csv give per-cell rates with Wilson 95% intervals and the
compact-minus-current comparison with a Newcombe interval and Fisher's
exact test, checked against the pre-registered adoption criteria.

    python3 eval_compact.py --dry-run                     # fake model, offline
    OLLAMA_API_URL=http://localhost:11434 python3 eval_compact.py \\
        --ollama-model granite=granite4:micro-h --llms granite \\
        --tasks T1 V1 V2 --n 3 --repair 2 --out results/pilot

Since fastC 1.6 implements the shorthand, `--native` judges compact-arm
answers with the compiler itself instead of desugar.py, and each arm can
have its own compiler and reference text: the 1.5 compiler with the 1.5
skill (`--current-fastc`, `--current-reference`) against the 1.6 compiler
with the skill that teaches the compact form (`--compact-reference`):

    python3 eval_compact.py --llms claude-code --native \\
        --current-fastc /path/to/1.5/fastc --current-reference SKILL-1.5.md \\
        --compact-reference ../../skills/fastc/SKILL.md --tasks T1 T2 V3 --n 10

`claude-code` runs Claude Code headless (`claude -p`) with no tools, no
CLAUDE.md, skills, plugins or MCP servers (`--safe-mode`), and the account's
default model; repair turns resume the same session.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
import re
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent
REPO = BASE.parent.parent
FIRST_COMPILE = REPO / "benchmarks" / "cross-lang" / "first-compile"
sys.path.insert(0, str(BASE))
sys.path.insert(0, str(FIRST_COMPILE))
import run  # noqa: E402  (first-compile/run.py: providers, compile, prove)
from desugar import desugar  # noqa: E402

ARMS = ("current", "compact")
DEFAULT_TASKS = ["T1", "V1", "V2", "V3"]
COMPACT_MARKER = "compact fastC dialect"

# Pre-registered adoption criteria (RFC 0010, "Measurement plan").
TOKEN_DROP_MIN = 0.10      # code tokens must fall by at least 10%
ALPHA = 0.05               # no significant drop in pass rate (Fisher, two-sided)
NI_MARGIN = 0.10           # and the 95% CI of the difference stays above -10 pp
MIN_N_PER_CELL = 10


# ----- prompts ------------------------------------------------------------------------


# Per-arm settings (main() may override them): the reference text appended
# to the prompt, and the compiler that judges the answers (None: run.FASTC).
REFERENCES: dict[str, Path | None] = {"current": None, "compact": BASE / "references" / "compact.md"}
COMPILERS: dict[str, Path | None] = {"current": None, "compact": None}
# Judge compact answers with the compiler itself (fastC 1.6) rather than
# desugar.py.
NATIVE = False


def _strip_frontmatter(text: str) -> str:
    return re.sub(r"\A---\n.*?\n---\n", "", text, count=1, flags=re.DOTALL).lstrip()


def reference_text(arm: str) -> str:
    path = REFERENCES.get(arm)
    if path is None:
        return run.skill_text()
    return _strip_frontmatter(path.read_text())


def build_prompt(task: str, arm: str) -> str:
    task_text = (FIRST_COMPILE / "prompts" / f"{task}.md").read_text()
    return task_text.replace("{LANG}", "fastC") + "\n\n---\n\n" + reference_text(arm)


def expected_output(task: str) -> str | None:
    text = (FIRST_COMPILE / "prompts" / f"{task}.md").read_text()
    m = re.search(r"Expected output:\s*```\n(.*?)```", text, re.DOTALL)
    return m.group(1).strip() if m else None


# ----- code size ------------------------------------------------------------------------

try:
    import tiktoken
    _ENC = tiktoken.get_encoding("o200k_base")
except Exception:  # noqa: BLE001
    _ENC = None


def code_size(code: str | None) -> dict:
    if not code:
        return {"code_chars": 0, "code_o200k": None}
    return {"code_chars": len(code),
            "code_o200k": len(_ENC.encode(code, disallowed_special=())) if _ENC else None}


# ----- fake model -------------------------------------------------------------------------

_FAKE_COMPACT = {
    "V1": """use io::print_int;

@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn withdraw(balance: i32, amount: i32) -> i32 {
    return balance - amount;
}

fn show(x: i32) {
    print_int(x);
}

fn main() -> i32 {
    let r = withdraw(100, 30);
    show(r);
    return 0;
}
""",
    "V2": """use io::print_int;

@ensures(result >= a)
fn add_nonneg(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() -> i32 {
    let r = add_nonneg(40, 2);
    print_int(r);
    return 0;
}
""",
    "V3": """use io::print_int;

@requires(w >= 0)
@requires(h >= 0)
@requires(w <= 1000)
@requires(h <= 1000)
@ensures(result >= 0)
@ensures(result <= 1000000)
fn area(w: i32, h: i32) -> i32 {
    let a = w * h;
    return a;
}

fn main() -> i32 {
    print_int(area(30, 40));
    return 0;
}
""",
    "T1": """use io::print_int;

fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = 0;
    let i: usize = 0;
    while i < vec::len(v) {
        total += cast(i64, vec::get(v, i));
        i += 1;
    }
    return total;
}

fn main() -> i32 {
    let v = vec::new(0);
    for (let k = 1; k <= 10; k += 1) {
        vec::push(addrm(v), k);
    }
    print_int(cast(i32, sum(addr(v))));
    return 0;
}
""",
}
_FAKE_COMPACT_FIX = {
    "V1": ("@ensures(result >= 0)", "@requires(amount <= balance)\n@ensures(result >= 0)"),
    "V2": ("@ensures(result >= a)", "@requires(b >= 0)\n@ensures(result >= a)"),
}


def call_fake(messages: run.Messages) -> run.Completion:
    """Deterministic stand-in. Current arm: run.py's fake model. Compact
    arm: the same programs (and the same first-answer mistakes) written
    with the shorthand."""
    if COMPACT_MARKER not in messages[0]["content"]:
        return run.call_fake(messages)
    task = run._fake_task(messages)
    turn = sum(1 for m in messages if m["role"] == "assistant")
    body = _FAKE_COMPACT.get(task)
    if body is None:
        text = "The fake model only answers T1 and V1..V3."
    else:
        if turn > 0 and task in _FAKE_COMPACT_FIX:
            body = body.replace(*_FAKE_COMPACT_FIX[task])
        text = "```fastc\n" + body + "```\n"
    prompt_chars = sum(len(m["content"]) for m in messages)
    return run.Completion(text, prompt_chars // 4, len(text) // 4, 0.0, estimated=True)


# ----- Claude Code headless ----------------------------------------------------------------

CLAUDE_CODE_SYSTEM = "You are a careful programmer."
_CC_SESSION: dict = {"id": None}
_CC_CWD = Path(tempfile.mkdtemp(prefix="token_eff_cc_"))


def call_claude_code(messages: run.Messages) -> run.Completion:
    """One turn through `claude -p`: a new session for the first message
    of a trial, the same session (`--resume`) for each repair. No tools,
    no CLAUDE.md, skills, plugins or MCP servers; the default model."""
    cmd = ["claude", "-p", "--output-format", "json", "--tools", "", "--safe-mode",
           "--strict-mcp-config", "--system-prompt", CLAUDE_CODE_SYSTEM]
    if len(messages) > 1:
        cmd += ["--resume", _CC_SESSION["id"]]
    t0 = time.monotonic()
    r = subprocess.run(cmd, input=messages[-1]["content"], capture_output=True, text=True,
                       cwd=str(_CC_CWD), timeout=900)
    try:
        data = json.loads(r.stdout)
    except json.JSONDecodeError as e:
        raise RuntimeError(f"claude -p exit {r.returncode}: {r.stderr[-500:] or r.stdout[-500:]}") from e
    if data.get("is_error"):
        raise RuntimeError(f"claude -p: {data.get('result') or data.get('subtype')}")
    _CC_SESSION["id"] = data["session_id"]
    u = data.get("usage", {})
    prompt_tokens = (u.get("input_tokens", 0) + u.get("cache_creation_input_tokens", 0)
                     + u.get("cache_read_input_tokens", 0))
    models = ",".join(sorted(data.get("modelUsage", {})))
    if models:
        run.OLLAMA_MODEL_IDS.setdefault("claude-code", f"Claude Code ({models})")
    return run.Completion(data.get("result", ""), prompt_tokens, u.get("output_tokens"),
                          time.monotonic() - t0)


# ----- one trial ---------------------------------------------------------------------------


def run_binary(workdir: Path) -> str | None:
    exe = workdir / "prog"
    if not exe.exists():
        return None
    try:
        r = subprocess.run([str(exe)], capture_output=True, text=True, timeout=10)
    except subprocess.TimeoutExpired:
        return None
    return r.stdout


def evaluate(task: str, arm: str, code: str | None, workdir: Path) -> dict:
    """Desugar (compact arm), compile, prove, run. A turn record with
    `passed` and, if it failed, `feedback` for the next turn."""
    turn: dict = {**code_size(code), "desugared": False, "desugar_notes": [],
                  "desugar_sugar": {}, "output_ok": None}
    src = code
    if code is not None and arm == "compact" and not NATIVE:
        d = desugar(code)
        src = d.text
        turn.update(desugared=d.changed, desugar_notes=d.notes, desugar_sugar=d.sugar)
    default_fastc = run.FASTC
    run.FASTC = COMPILERS.get(arm) or default_fastc
    try:
        rec = run.evaluate_fastc(task, src, workdir)
    finally:
        run.FASTC = default_fastc
    turn.update(rec)
    note = ""
    if turn["desugar_notes"]:
        note = "Notes on your program:\n" + "\n".join(f"- {n}" for n in turn["desugar_notes"]) + "\n\n"
    if not rec["passed"]:
        if note and rec.get("feedback"):
            turn["feedback"] = note + rec["feedback"]
        return turn
    want = expected_output(task)
    if want is None:
        return turn
    got = run_binary(workdir)
    turn["output_ok"] = got is not None and got.strip() == want
    if not turn["output_ok"]:
        turn["passed"] = False
        shown = "(no output; it crashed or timed out)" if not got else got.strip()[:500]
        turn["feedback"] = (f"The program compiles and proves, but it printed:\n\n```\n{shown}\n```\n\n"
                            f"Expected:\n\n```\n{want}\n```\n\nFix it and reply with the complete "
                            "corrected program in exactly one fenced code block.")
    return turn


def run_trial(task: str, arm: str, llm: str, trial: int, max_repairs: int,
              provider, rec_path: Path, work: Path) -> dict:
    messages: run.Messages = [{"role": "user", "content": build_prompt(task, arm)}]
    record: dict = {"task": task, "arm": arm, "llm": llm,
                    "model": run.OLLAMA_MODEL_IDS.get(llm, llm), "trial": trial,
                    "max_repairs": max_repairs, "turns": [], "passed": False,
                    "repairs": None, "time_to_pass_s": None}
    t0 = time.monotonic()
    for k in range(max_repairs + 1):
        try:
            comp = provider(messages)
        except Exception as e:  # noqa: BLE001 - provider errors are data
            record["error"] = f"{type(e).__name__}: {e}"
            break
        rec_path.with_suffix(f".turn{k}.txt").write_text(comp.text)
        result = evaluate(task, arm, run.extract_code(comp.text, "fastc"), work / f"turn{k}")
        feedback = result.pop("feedback", None)
        record["turns"].append({**comp.usage(), **result})
        if result["passed"]:
            record.update(passed=True, repairs=k,
                          time_to_pass_s=round(time.monotonic() - t0, 3))
            break
        messages += [{"role": "assistant", "content": comp.text},
                     {"role": "user", "content": feedback or "Try again."}]
    turns = record["turns"]
    record["elapsed_s"] = round(time.monotonic() - t0, 3)
    record["input_tokens"] = sum(t["input_tokens"] or 0 for t in turns)
    record["output_tokens"] = sum(t["output_tokens"] or 0 for t in turns)
    record["tokens_estimated"] = any(t["estimated"] for t in turns)
    rec_path.write_text(json.dumps(record, indent=2) + "\n")
    return record


def run_all(tasks, arms, providers, n, max_repairs, out_root: Path, sleep_ms: int) -> list[dict]:
    work_root = Path(tempfile.mkdtemp(prefix="token_eff_work_"))
    records = []
    for task in tasks:
        for arm in arms:
            for llm, provider in providers.items():
                print(f"  {task} / {arm} / {llm}: ", end="", flush=True)
                d = out_root / "records" / arm / task / llm
                d.mkdir(parents=True, exist_ok=True)
                for trial in range(n):
                    path = d / f"{trial:02d}.json"
                    if path.exists():
                        cached = json.loads(path.read_text())
                        if "error" not in cached and cached.get("max_repairs") == max_repairs:
                            records.append(cached)
                            print("c", end="", flush=True)
                            continue
                    rec = run_trial(task, arm, llm, trial, max_repairs, provider, path,
                                    work_root / arm / task / llm / f"{trial:02d}")
                    records.append(rec)
                    print("!" if "error" in rec else (str(rec["repairs"]) if rec["passed"] else "x"),
                          end="", flush=True)
                    if sleep_ms:
                        time.sleep(sleep_ms / 1000)
                print()
    return records


# ----- statistics --------------------------------------------------------------------------


def wilson(k: int, n: int, z: float = 1.96) -> tuple[float, float]:
    if n == 0:
        return (0.0, 1.0)
    p = k / n
    den = 1 + z * z / n
    mid = (p + z * z / (2 * n)) / den
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / den
    return (max(0.0, mid - half), min(1.0, mid + half))


def newcombe(k1: int, n1: int, k2: int, n2: int) -> tuple[float, float, float]:
    """p1 - p2 with Newcombe's hybrid score 95% interval (method 10)."""
    p1, p2 = (k1 / n1 if n1 else 0.0), (k2 / n2 if n2 else 0.0)
    l1, u1 = wilson(k1, n1)
    l2, u2 = wilson(k2, n2)
    d = p1 - p2
    lo = d - math.sqrt((p1 - l1) ** 2 + (u2 - p2) ** 2)
    hi = d + math.sqrt((u1 - p1) ** 2 + (p2 - l2) ** 2)
    return d, lo, hi


def fisher_two_sided(k1: int, n1: int, k2: int, n2: int) -> float:
    """Fisher's exact test on [[k1, n1-k1], [k2, n2-k2]]."""
    K, N = k1 + k2, n1 + n2
    if N == 0:
        return 1.0

    def prob(x):
        return math.comb(n1, x) * math.comb(n2, K - x) / math.comb(N, K)

    p_obs = prob(k1)
    lo, hi = max(0, K - n2), min(K, n1)
    return min(1.0, sum(prob(x) for x in range(lo, hi + 1) if prob(x) <= p_obs * (1 + 1e-9)))


# ----- summary ------------------------------------------------------------------------------


def cell(recs: list[dict]) -> dict:
    n = len(recs)
    first = [r["turns"][0] for r in recs if r["turns"]]
    fc = sum(1 for t in first if t.get("compiled"))
    fp = sum(1 for t in first if t.get("passed"))
    ok = [r for r in recs if r["passed"]]
    tokens = sum(r["input_tokens"] + r["output_tokens"] for r in recs)
    sizes = [t["code_o200k"] for t in first if t.get("code_o200k") is not None]
    chars = [t["code_chars"] for t in first if t.get("code_chars")]
    times = [r["time_to_pass_s"] for r in ok if r["time_to_pass_s"] is not None]
    return {
        "trials": n, "first_compile": fc, "first_pass": fp, "passed": len(ok),
        "first_compile_ci": wilson(fc, n), "first_pass_ci": wilson(fp, n),
        "passed_ci": wilson(len(ok), n),
        "mean_repairs": statistics.mean(r["repairs"] for r in ok) if ok else None,
        "tokens_per_verified": tokens / len(ok) if ok else None,
        "mean_code_o200k": statistics.mean(sizes) if sizes else None,
        "mean_code_chars": statistics.mean(chars) if chars else None,
        "median_time_to_pass_s": statistics.median(times) if times else None,
        "desugared": sum(1 for t in first if t.get("desugared")),
        "estimated_tokens": any(r.get("tokens_estimated") for r in recs),
    }


def summarize(records: list[dict]) -> dict:
    groups: dict = {}
    for r in records:
        for task in (r["task"], "ALL"):
            groups.setdefault((r["llm"], task, r["arm"]), []).append(r)
    cells = {k: cell(v) for k, v in groups.items()}
    comparisons = []
    for (llm, task, arm), c in sorted(cells.items()):
        if arm != "compact" or (llm, task, "current") not in cells:
            continue
        b = cells[(llm, task, "current")]
        d, lo, hi = newcombe(c["first_pass"], c["trials"], b["first_pass"], b["trials"])
        p = fisher_two_sided(c["first_pass"], c["trials"], b["first_pass"], b["trials"])
        size_key = "mean_code_o200k" if c["mean_code_o200k"] and b["mean_code_o200k"] else "mean_code_chars"
        drop = None
        if c[size_key] and b[size_key]:
            drop = 1 - c[size_key] / b[size_key]
        enough = min(c["trials"], b["trials"]) >= MIN_N_PER_CELL
        if not enough:
            verdict = "insufficient N"
        elif drop is None or drop < TOKEN_DROP_MIN:
            verdict = "reject: token drop below threshold"
        elif d < 0 and p < ALPHA:
            verdict = "reject: significant pass-rate drop"
        elif lo < -NI_MARGIN:
            verdict = "inconclusive: CI includes a drop larger than the margin"
        else:
            verdict = "meets criteria"
        comparisons.append({"llm": llm, "task": task, "n_compact": c["trials"],
                            "n_current": b["trials"], "first_pass_compact": c["first_pass"],
                            "first_pass_current": b["first_pass"], "diff": d, "diff_ci": (lo, hi),
                            "fisher_p": p, "code_size_metric": size_key, "code_size_drop": drop,
                            "verdict": verdict})
    return {"cells": cells, "comparisons": comparisons}


def _f(x, fmt="{:.0f}"):
    return "-" if x is None else fmt.format(x)


def _rate(k, n, ci):
    return f"{k}/{n} [{100 * ci[0]:.0f}-{100 * ci[1]:.0f}%]"


def render(summary: dict, header: list[str]) -> str:
    lines = [f"<!-- {h} -->" for h in header] + [
        "", "| LLM | Task | Arm | Trials | First-try compile | First-try pass | Pass within repairs | "
        "Mean repairs | Code tokens (o200k, first answer) | Tokens per verified fn | Median time to pass (s) |",
        "|---|---|---|---:|---|---|---|---:|---:|---:|---:|"]
    for (llm, task, arm), c in sorted(summary["cells"].items(), key=lambda kv: (kv[0][0], kv[0][1] == "ALL", kv[0][1], kv[0][2])):
        lines.append(
            f"| {llm} | {task} | {arm} | {c['trials']} | "
            f"{_rate(c['first_compile'], c['trials'], c['first_compile_ci'])} | "
            f"{_rate(c['first_pass'], c['trials'], c['first_pass_ci'])} | "
            f"{_rate(c['passed'], c['trials'], c['passed_ci'])} | {_f(c['mean_repairs'], '{:.1f}')} | "
            f"{_f(c['mean_code_o200k'])} | {_f(c['tokens_per_verified'])}"
            f"{' (est.)' if c['estimated_tokens'] else ''} | {_f(c['median_time_to_pass_s'])} |")
    lines += ["", "Compact minus current, first-try pass rate:", "",
              "| LLM | Task | Compact | Current | Difference [95% CI] | Fisher p | Code size drop | Verdict |",
              "|---|---|---|---|---|---:|---:|---|"]
    for c in summary["comparisons"]:
        lo, hi = c["diff_ci"]
        lines.append(
            f"| {c['llm']} | {c['task']} | {c['first_pass_compact']}/{c['n_compact']} | "
            f"{c['first_pass_current']}/{c['n_current']} | {100 * c['diff']:+.0f} pp "
            f"[{100 * lo:+.0f}, {100 * hi:+.0f}] | {c['fisher_p']:.2f} | "
            f"{_f(c['code_size_drop'] and 100 * c['code_size_drop'], '{:.0f}%')} | {c['verdict']} |")
    lines.append("")
    return "\n".join(lines)


def write_csv(path: Path, summary: dict) -> None:
    cols = ["llm", "task", "arm", "trials", "first_compile", "first_pass", "passed",
            "mean_repairs", "tokens_per_verified", "mean_code_o200k", "mean_code_chars",
            "median_time_to_pass_s", "desugared"]
    with path.open("w", newline="") as f:
        w = csv.writer(f)
        w.writerow(cols)
        for (llm, task, arm), c in sorted(summary["cells"].items()):
            w.writerow([llm, task, arm] + [c[k] for k in cols[3:]])


def load_records(out_root: Path) -> list[dict]:
    return [json.loads(p.read_text()) for p in sorted((out_root / "records").rglob("*.json"))]


# ----- main -----------------------------------------------------------------------------------


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tasks", nargs="*", default=DEFAULT_TASKS)
    ap.add_argument("--arms", nargs="*", default=list(ARMS), choices=ARMS)
    ap.add_argument("--llms", nargs="*", default=None)
    ap.add_argument("--ollama-model", action="append", default=[], metavar="NAME=MODEL_ID")
    ap.add_argument("--n", type=int, default=MIN_N_PER_CELL)
    ap.add_argument("--repair", type=int, default=2)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--dry-run", action="store_true",
                    help="use the offline fake model and a temporary output directory")
    ap.add_argument("--summarize-only", action="store_true",
                    help="re-summarize the records already in --out; no model calls")
    ap.add_argument("--sleep-ms", type=int, default=0)
    ap.add_argument("--native", action="store_true",
                    help="compile compact answers as written (fastC 1.6), without desugar.py")
    ap.add_argument("--current-fastc", type=Path, default=None,
                    help="compiler for the current arm (default: target/release/fastc)")
    ap.add_argument("--compact-fastc", type=Path, default=None,
                    help="compiler for the compact arm (default: target/release/fastc)")
    ap.add_argument("--current-reference", type=Path, default=None,
                    help="reference text for the current arm (default: skills/fastc/SKILL.md)")
    ap.add_argument("--compact-reference", type=Path, default=None,
                    help="reference text for the compact arm (default: references/compact.md)")
    args = ap.parse_args(argv)
    global NATIVE
    NATIVE = args.native
    COMPILERS.update(current=args.current_fastc, compact=args.compact_fastc)
    if args.current_reference:
        REFERENCES["current"] = args.current_reference
    if args.compact_reference:
        REFERENCES["compact"] = args.compact_reference

    if args.summarize_only:
        if args.out is None:
            print("error: --summarize-only needs --out", file=sys.stderr)
            return 1
        records = load_records(args.out)
        old = args.out / "summary.md"
        header = [h[5:-4] for h in old.read_text().splitlines()
                  if h.startswith("<!-- ")] if old.exists() else []
        header = [h for h in header if not h.startswith("re-summarized")] + \
            ["re-summarized from records on disk"]
    else:
        for spec in args.ollama_model:
            name, sep, model_id = spec.partition("=")
            if not sep:
                print(f"error: --ollama-model expects NAME=MODEL_ID, got {spec!r}", file=sys.stderr)
                return 1
            run.register_ollama_model(name, model_id)
        llms = args.llms or (["fake"] if args.dry_run else [])
        if not llms:
            print("error: pass --llms (and --ollama-model for a local model) or --dry-run",
                  file=sys.stderr)
            return 1
        providers = {}
        keys = {"claude": "ANTHROPIC_API_KEY", "gpt": "OPENAI_API_KEY", "gemini": "GOOGLE_API_KEY"}
        for llm in llms:
            if args.dry_run or llm == "fake":
                providers[llm] = call_fake
            elif llm == "claude-code":
                providers[llm] = call_claude_code
            elif llm in run.OLLAMA_MODEL_IDS:
                if os.environ.get("OLLAMA_API_KEY") or run.ollama_is_local():
                    providers[llm] = run.PROVIDERS[llm]
                else:
                    print(f"skipping {llm}: Ollama endpoint is not local and OLLAMA_API_KEY "
                          "is not set", file=sys.stderr)
            elif llm in keys and os.environ.get(keys[llm]):
                providers[llm] = run.PROVIDERS[llm]
            else:
                print(f"skipping {llm}: unknown or no credentials", file=sys.stderr)
        if not providers:
            print("error: no provider available", file=sys.stderr)
            return 1
        if not run.FASTC.exists():
            print(f"error: {run.FASTC} not found; cargo build --release -p fastc", file=sys.stderr)
            return 1
        if args.out is None:
            args.out = Path(tempfile.mkdtemp(prefix="token_eff_dry_")) if args.dry_run \
                else BASE / "results" / "eval"
        args.out.mkdir(parents=True, exist_ok=True)
        print(f"out dir: {args.out}")
        records = run_all(args.tasks, args.arms, providers, args.n, args.repair, args.out,
                          args.sleep_ms)
        models = ", ".join(f"{k}={run.OLLAMA_MODEL_IDS.get(k, k)}" for k in providers)
        header = [f"Generated {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())}"
                  f"{' (dry run, fake model)' if args.dry_run else ''}",
                  f"LLMs: {models}; trials per cell: {args.n}; max repairs: {args.repair}",
                  f"code tokens: {'o200k_base' if _ENC else 'unavailable (tiktoken missing)'}",
                  f"compact answers: {'compiled natively (fastC 1.6)' if NATIVE else 'desugared by desugar.py'}",
                  "compilers: " + ", ".join(f"{a}={COMPILERS[a] or run.FASTC}" for a in ARMS),
                  "references: " + ", ".join(f"{a}={REFERENCES[a] or 'skills/fastc/SKILL.md'}" for a in ARMS)]
    summary = summarize(records)
    md = render(summary, header)
    (args.out / "summary.md").write_text(md)
    write_csv(args.out / "summary.csv", summary)
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
