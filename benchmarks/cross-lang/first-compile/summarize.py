#!/usr/bin/env python3
"""Summarize cached benchmark runs. Reads only what's on disk; no LLM calls.

Compile mode (default) walks responses/<task>/<lang>/<llm>/<NN>.txt,
runs each response through the same extraction + compile pipeline
run.py uses, adds the token usage recorded next to each response, and
writes results.csv.

Verify mode (--verify) reads verify/<task>/<llm>/<NN>.json records
written by `run.py --mode verify` and reports, per task and LLM:

- verified: trials that compiled, had nothing disproved and kept the
  required contracts (within the repair budget)
- tokens per verified function: all input + output tokens spent on the
  cell, failed trials included, divided by the number verified
- repair iterations: mean repair turns among verified trials
- auto-discharged: proven / total obligations in the verified programs
  (the rest are runtime checks; none are disproved by definition)
- time to pass: median wall-clock from the first request to a verified
  program, LLM latency included

Usage:
    python3 summarize.py
    python3 summarize.py --tasks T1 T2
    python3 summarize.py --verify [--out DIR]
"""

from __future__ import annotations

import argparse
import csv
import json
import statistics
import sys
import time
from pathlib import Path

# Reuse run.py's helpers so the compile logic stays in one place.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import run as runpy   # noqa: E402

VERIFY_COLUMNS = ["task", "llm", "trials", "verified", "verify_rate", "first_try",
                  "mean_repairs", "input_tokens", "output_tokens",
                  "tokens_per_verified", "obligations", "proven", "auto_discharged_pct",
                  "median_time_to_pass_s", "token_note"]


def _verify_row(task: str, llm: str, recs: list[dict]) -> dict:
    ok = [r for r in recs if r.get("passed")]
    tokens = sum(r.get("input_tokens", 0) + r.get("output_tokens", 0) for r in recs)
    final = [r["turns"][-1]["obligations"] for r in ok if r["turns"][-1].get("obligations")]
    total = sum(c["total"] for c in final)
    proven = sum(c["proven"] for c in final)
    if any(r.get("tokens_estimated") for r in recs):
        note = "estimated"
    elif not all(r.get("tokens_complete", False) for r in recs):
        note = "partial"
    else:
        note = ""
    return {
        "task": task, "llm": llm, "trials": len(recs), "verified": len(ok),
        "verify_rate": round(len(ok) / len(recs), 2) if recs else 0.0,
        "first_try": sum(1 for r in ok if r.get("repairs") == 0),
        "mean_repairs": round(statistics.mean(r["repairs"] for r in ok), 2) if ok else None,
        "input_tokens": sum(r.get("input_tokens", 0) for r in recs),
        "output_tokens": sum(r.get("output_tokens", 0) for r in recs),
        "tokens_per_verified": round(tokens / len(ok)) if ok else None,
        "obligations": total, "proven": proven,
        "auto_discharged_pct": round(100.0 * proven / total, 1) if total else None,
        "median_time_to_pass_s": (round(statistics.median(r["time_to_pass_s"] for r in ok), 2)
                                  if ok else None),
        "token_note": note,
    }


def verify_rows(records: list[dict]) -> list[dict]:
    """One row per (task, llm), then one ALL row per llm."""
    cells: dict[tuple[str, str], list[dict]] = {}
    for r in records:
        cells.setdefault((r["task"], r["llm"]), []).append(r)
    rows = [_verify_row(t, m, recs) for (t, m), recs in sorted(cells.items())]
    by_llm: dict[str, list[dict]] = {}
    for r in records:
        by_llm.setdefault(r["llm"], []).append(r)
    rows += [_verify_row("ALL", m, recs) for m, recs in sorted(by_llm.items())]
    return rows


def write_verify_csv(path: Path, rows: list[dict], header: list[str]) -> None:
    with path.open("w", newline="") as f:
        for line in header:
            f.write(f"# {line}\n")
        w = csv.DictWriter(f, fieldnames=VERIFY_COLUMNS)
        w.writeheader()
        for row in rows:
            w.writerow({k: ("" if row[k] is None else row[k]) for k in VERIFY_COLUMNS})


def verify_table(rows: list[dict]) -> str:
    def fmt(v):
        return "n/a" if v is None else str(v)
    lines = ["| Task | LLM | Verified | Tokens / verified fn | Mean repairs | "
             "Auto-discharged | Median time to pass |",
             "|---|---|---|---|---|---|---|"]
    for r in rows:
        tok = fmt(r["tokens_per_verified"]) + (f" ({r['token_note']})" if r["token_note"] else "")
        pct = "n/a" if r["auto_discharged_pct"] is None else f"{r['auto_discharged_pct']}%"
        t = "n/a" if r["median_time_to_pass_s"] is None else f"{r['median_time_to_pass_s']} s"
        lines.append(f"| {r['task']} | {r['llm']} | {r['verified']}/{r['trials']} | {tok} | "
                     f"{fmt(r['mean_repairs'])} | {pct} | {t} |")
    return "\n".join(lines)


def load_verify_records(root: Path, tasks: list[str] | None,
                        llms: list[str] | None) -> list[dict]:
    recs = []
    for p in sorted((root / "verify").glob("*/*/*.json")):
        r = json.loads(p.read_text())
        if (tasks and r["task"] not in tasks) or (llms and r["llm"] not in llms):
            continue
        recs.append(r)
    return recs


def summarize_verify(args) -> int:
    root = args.out or runpy.BASE
    records = load_verify_records(root, args.tasks, args.llms)
    if not records:
        print(f"no verify records under {root / 'verify'}", file=sys.stderr)
        return 1
    rows = verify_rows(records)
    out_csv = root / "verify-results.csv"
    write_verify_csv(out_csv, rows, [
        "fastC agent-efficiency benchmark (verify mode)",
        f"Generated: {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())} (via summarize.py)",
        "LLMs: " + ", ".join(sorted({f"{r['llm']}={r['model']}" for r in records})),
        "Max repair turns: " + ", ".join(sorted({str(r["max_repairs"]) for r in records})),
    ])
    print(verify_table(rows))
    print(f"\nwrote {out_csv} ({len(rows)} rows)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--verify", action="store_true",
                    help="summarize verify-mode records instead of compile responses")
    ap.add_argument("--out", type=Path, default=None,
                    help="directory holding responses/ or verify/ (default: next to run.py)")
    ap.add_argument("--tasks", nargs="*", default=None)
    ap.add_argument("--langs", nargs="*", default=runpy.LANGS)
    ap.add_argument("--llms", nargs="*", default=None,
                    help="default: every LLM with at least one response on disk")
    args = ap.parse_args()

    if args.verify:
        return summarize_verify(args)
    if args.tasks is None:
        args.tasks = runpy.TASKS

    root = args.out or runpy.BASE
    resp_root = root / "responses"
    if args.llms is None:
        args.llms = sorted({p.parent.name for p in resp_root.glob("*/*/*/*.txt")})

    if not runpy.FASTC.exists():
        print(f"error: {runpy.FASTC} not found", file=sys.stderr)
        return 1

    work_root = Path("/tmp") / f"summarize_{int(time.time())}"
    work_root.mkdir(parents=True, exist_ok=True)

    results = []
    for task in args.tasks:
        for lang in args.langs:
            for llm in args.llms:
                cell_dir = resp_root / task / lang / llm
                if not cell_dir.is_dir():
                    continue
                cell = runpy.CellResult(task=task, lang=lang, llm=llm, trials=0, passes=0)
                for resp_file in sorted(cell_dir.glob("*.txt")):
                    text = resp_file.read_text()
                    if text.startswith("# ERROR:"):
                        continue
                    usage = runpy.read_usage(resp_file.with_suffix(".usage.json"))
                    if usage:
                        cell.input_tokens += usage[0]
                        cell.output_tokens += usage[1]
                        cell.trials_with_usage += 1
                    cell.trials += 1
                    code = runpy.extract_code(text, lang)
                    if code is None:
                        continue
                    work = work_root / task / lang / llm / resp_file.stem
                    work.mkdir(parents=True, exist_ok=True)
                    ok, _err = runpy.try_compile(code, lang, work)
                    if ok:
                        cell.passes += 1
                results.append(cell)

    out_csv = root / "results.csv"
    runpy.write_results_csv(out_csv, results, [
        "fastC first-compile-success-rate benchmark",
        f"Generated: {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())} (via summarize.py)",
        f"LLMs included: {', '.join(args.llms)}",
    ])
    print(f"wrote {out_csv} ({len(results)} cells)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
