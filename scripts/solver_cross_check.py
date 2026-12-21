#!/usr/bin/env python3
"""Cross-check every obligation of the examples with Z3 and cvc5 (#90).

Runs `fastc prove FILE --solver cross-check --output-format json` on every
`.fc` file under the given directories (default: examples/, which holds
the showcase) and tallies what each solver answered per obligation and
safety check. Fails when the two solvers disagree anywhere (one `unsat`,
the other `sat`: `fastc` reports it as an error naming the obligation and
saves the query), or when a file that proved with Z3 alone cannot be
cross-checked.

Usage:
    python3 scripts/solver_cross_check.py [--fastc PATH] [DIR ...]

Needs `z3` and `cvc5` (on PATH, or FASTC_Z3 / FASTC_CVC5). With
GITHUB_STEP_SUMMARY set, the tally is also written there.
"""

from __future__ import annotations

import argparse
import collections
import json
import os
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent


def prove(fastc: str, path: Path, solver: str) -> tuple[int, dict | None, float]:
    start = time.monotonic()
    out = subprocess.run(
        [fastc, "prove", str(path), "--solver", solver, "--output-format", "json"],
        capture_output=True,
        text=True,
        env={k: v for k, v in os.environ.items() if k != "FASTC_SOLVER"},
    )
    took = time.monotonic() - start
    try:
        report = json.loads(out.stdout)
    except json.JSONDecodeError:
        report = None
    return out.returncode, report, took


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--fastc", default=str(REPO / "target" / "release" / "fastc"))
    ap.add_argument("dirs", nargs="*", default=[str(REPO / "examples")])
    args = ap.parse_args()

    files = sorted(p for d in args.dirs for p in Path(d).rglob("*.fc"))
    answers: collections.Counter = collections.Counter()
    statuses: collections.Counter = collections.Counter()
    disagreements: list[str] = []
    broken: list[str] = []
    skipped = 0
    seconds = 0.0
    for f in files:
        code, report, took = prove(args.fastc, f, "cross-check")
        seconds += took
        if report is None or "obligations" not in report:
            # Not a program on its own (a module, a deliberate compile
            # error): fine if Z3 alone cannot prove it either.
            _, alone, _ = prove(args.fastc, f, "z3")
            if alone is not None and "obligations" in alone:
                broken.append(f"{f}: cross-check gave no report (exit {code})")
            else:
                skipped += 1
            continue
        for o in report.get("obligations", []) + report.get("checks", []):
            s = o.get("solvers")
            statuses[o["status"]] += 1
            if not s:
                answers[("(no solver: " + (o.get("tier") or o["status"]) + ")", "")] += 1
                continue
            answers[(s.get("z3", "-"), s.get("cvc5", "-"))] += 1
            if str(o.get("reason", "")).startswith("solver disagreement"):
                disagreements.append(f"{f}: {o['id']} {o.get('function')}: {o['reason']}")

    lines = [
        f"Solver cross-check over {len(files)} files ({skipped} not programs on their own), "
        f"{seconds:.1f} s",
        "",
        "| Z3 | cvc5 | obligations and checks |",
        "|---|---|---|",
    ]
    for (z3, cvc5), n in sorted(answers.items()):
        lines.append(f"| {z3} | {cvc5} | {n} |")
    lines.append("")
    lines.append("Statuses: " + ", ".join(f"{k} {v}" for k, v in sorted(statuses.items())))
    lines.append(f"Disagreements: {len(disagreements)}")
    lines.extend(f"- {d}" for d in disagreements + broken)
    text = "\n".join(lines) + "\n"
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(text)
    return 1 if disagreements or broken else 0


if __name__ == "__main__":
    sys.exit(main())
