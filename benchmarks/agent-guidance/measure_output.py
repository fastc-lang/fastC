#!/usr/bin/env python3
"""How much does the compiler say per verification round? (agent-guidance)

For each agent-harness task (t1-t6, each start file), creates a project
with `fastc new` and measures the bytes an agent reads back from one
verification round:

- before: what agents ran in the PR #242 transcripts, `fastc check`,
  `fastc prove --level V3 --output-format json`, `fastc build --level V3`,
  `fastc test`, `fastc run` (one call each);
- after: `fastc verify --level V3 --output-format json` and its text form.

Tokens are estimated at 2.33 bytes per token, the ratio measured on Claude
Code transcripts (cache-write tokens of a skill load / its bytes); treat
them as approximate.

    python3 -I benchmarks/agent-guidance/measure_output.py --before OLD_FASTC --after NEW_FASTC
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
TASKS = HERE.parent / "agent-harness" / "tasks"
BYTES_PER_TOKEN = 2.33


def out_bytes(fastc: Path, args: list[str], cwd: Path, env: dict) -> int:
    p = subprocess.run([str(fastc), *args], cwd=cwd, env=env, capture_output=True, text=True, timeout=600)
    return len(p.stdout) + len(p.stderr)


def project(fastc: Path, task: str, root: Path, env: dict) -> Path:
    subprocess.run([str(fastc), "new", "p"], cwd=root, env=env, capture_output=True, check=True)
    proj = root / "p"
    shutil.copy(TASKS / task / "start.fc", proj / "src" / "main.fc")
    for extra in (TASKS / task).glob("*.c"):
        shutil.copy(extra, proj / extra.name)
    return proj


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--before", type=Path, required=True)
    ap.add_argument("--after", type=Path, required=True)
    args = ap.parse_args()
    env = dict(os.environ, NO_COLOR="1")
    tasks = sorted(p.name for p in TASKS.iterdir() if p.name.startswith("t") and (p / "start.fc").exists())
    before_cmds = [["check"], ["prove", "--level", "V3", "--output-format", "json"], ["build", "--level", "V3"],
                   ["test"], ["run"]]
    print("| task | before: check + prove json + build + test + run (bytes) | of which prove json | "
          "after: verify json | after: verify text |")
    print("|---|---|---|---|---|")
    tot_b = tot_p = tot_j = tot_t = 0
    for t in tasks:
        with tempfile.TemporaryDirectory() as tmp:
            proj = project(args.before, t, Path(tmp), env)
            sizes = [out_bytes(args.before, c, proj, env) for c in before_cmds]
        with tempfile.TemporaryDirectory() as tmp:
            proj = project(args.after, t, Path(tmp), env)
            j = out_bytes(args.after, ["verify", "--level", "V3", "--output-format", "json"], proj, env)
            x = out_bytes(args.after, ["verify", "--level", "V3"], proj, env)
        b, pj = sum(sizes), sizes[1]
        tot_b, tot_p, tot_j, tot_t = tot_b + b, tot_p + pj, tot_j + j, tot_t + x
        print(f"| {t} | {b} | {pj} | {j} | {x} |")
    tok = lambda n: f"{n / BYTES_PER_TOKEN:,.0f}"  # noqa: E731
    print(f"| **total** | {tot_b} (~{tok(tot_b)} tok) | {tot_p} (~{tok(tot_p)} tok) | {tot_j} (~{tok(tot_j)} tok) | "
          f"{tot_t} (~{tok(tot_t)} tok) |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
