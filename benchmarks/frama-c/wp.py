"""Collect per-function Frama-C WP logs for manual review, never infer a proof from exit 0."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from prepare import DEFAULT, SAMPLE, check


def collect(work, full, frama, prover="alt-ergo"):
    coverage = json.loads((work / "coverage.json").read_text(encoding="utf-8"))
    goals = {r["function"]: [g["id"] for g in r["goals"]]
             for key in ("demo", "fixture") for r in coverage[key] if "excluded" not in r}
    results = work / ("wp-all" if full else "wp-sample")
    results.mkdir()
    failed = []
    with (results / "runs.jsonl").open("w", encoding="utf-8") as runs:
        for unit in [*(sorted(goals) if full else SAMPLE), "mutant"]:
            name = "pick_larger" if unit == "mutant" else unit
            src = work / "units" / f"{unit}.c"
            text = src.read_text(encoding="utf-8")
            check(all(f"ensures {oid.replace('-', '_')}:" in text for oid in goals[name]), unit)
            cmd = [frama, "-machdep", "x86_64", "-main", name, "-lib-entry",
                   "-wp", "-wp-fct", name, "-wp-rte", "-warn-signed-overflow",
                   "-wp-prover", f"qed,{prover}", "-wp-timeout", "10", "-wp-print", str(src)]
            with (results / f"{unit}.log").open("wb") as log:
                start = time.monotonic()
                proc = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT)
                elapsed = time.monotonic() - start
            if proc.returncode:
                failed.append(unit)
            row = dict(unit=unit, function=name, negative_control=unit == "mutant",
                       obligations=goals[name], seconds=elapsed, exit_code=proc.returncode,
                       command=cmd, status="tool_error" if proc.returncode else "needs_review")
            print(json.dumps(row), file=runs, flush=True)
    print(f"Review the named goals and RTE checks in {results}. Agreement not computed.")
    if failed:
        raise SystemExit(f"Frama-C returned nonzero for: {failed}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=DEFAULT, help="directory from prepare.py")
    parser.add_argument("--all", action="store_true", help="run every selected function")
    parser.add_argument("--prover", choices=["alt-ergo", "cvc4"], default="alt-ergo",
                        help="Why3 prover to use after Qed")
    args = parser.parse_args()
    binary = shutil.which("frama-c")
    if not binary:
        raise SystemExit("frama-c unavailable: WP not run; no agreement measurement")
    collect(args.out.resolve(), args.all, binary, args.prover)
