#!/usr/bin/env python3
"""Before/after on one scale fixture, interleaved: each round runs every
measurement with the old compiler, then with the new one, so both see the
same machine load. Reports the minimum wall and CPU time per side.

Usage: ab.py --before OLD_FASTC --after NEW_FASTC --size 100k \
             --work /tmp/fastc-ab [--rounds 5] [--steps check,check_body,...]

The fixtures are written and edited by the --after compiler (the
--before one may predate `fastc bench --write-fixture`).
"""
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from run import isolated_env, run  # noqa: E402


# label: (edit before the run, command)
STEPS = {
    "check": (None, ["check", "src/main.fc"]),
    "check_body": ("body", ["check", "src/main.fc"]),
    "check_contract": ("contract", ["check", "src/main.fc"]),
    "prove_noop": (None, ["prove", "src/main.fc"]),
    "prove_body": ("body", ["prove", "src/main.fc"]),
    "prove_contract": ("contract", ["prove", "src/main.fc"]),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--before", required=True)
    ap.add_argument("--after", required=True)
    ap.add_argument("--size", default="100k")
    ap.add_argument("--work", required=True)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--steps", default="check,prove_noop,prove_body,prove_contract",
                    help="comma-separated, from: " + ", ".join(STEPS))
    args = ap.parse_args()
    wanted = args.steps.split(",")
    for w in wanted:
        if w not in STEPS:
            sys.exit(f"unknown step {w!r}; known: {', '.join(STEPS)}")
    if not re.fullmatch(r"[0-9]+k", args.size):
        ap.error("expected a fixture size, e.g. 100k")
    if args.rounds < 1:
        ap.error("rounds must be positive")
    os.makedirs(args.work, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.work) as work:
        compare(args, work, wanted)


def compare(args, parent, wanted):
    name = f"scale_{args.size}"
    sides = {}
    gen = os.path.abspath(args.after)
    for side, exe in [("before", args.before), ("after", args.after)]:
        exe = os.path.abspath(exe)
        work = os.path.join(os.path.abspath(parent), side)
        env = isolated_env(work)
        subprocess.run([gen, "bench", "--write-fixture", name, "--fixture-dir", work],
                       check=True, stdout=subprocess.DEVNULL, env=env)
        root = os.path.join(work, name)
        # Warm the proof caches once.
        run([exe, "prove", "src/main.fc"], root, env)
        sides[side] = (exe, work, root, env)
    results = {s: {} for s in sides}
    n = 1000
    for _ in range(args.rounds):
        for side, (exe, work, root, env) in sides.items():
            def edit(kind):
                subprocess.run([gen, "bench", "--write-fixture", name, "--fixture-dir", work,
                                "--edit", kind, "--edit-n", str(n)],
                               check=True, stdout=subprocess.DEVNULL, env=env)
            for label in wanted:
                kind, cmd = STEPS[label]
                if kind:
                    edit(kind)
                t, c, m, _ = run([exe] + cmd, root, env)
                r = results[side].setdefault(label, {"s": [], "cpu_s": [], "rss_mb": []})
                r["s"].append(round(t, 3))
                r["cpu_s"].append(round(c, 3))
                r["rss_mb"].append(round(m, 1))
            edit("reset")
        n += 1
    out = {"size": args.size, "rounds": args.rounds, "load": os.getloadavg(), "results": {}}
    for side, rs in results.items():
        out["results"][side] = {k: {"s": min(v["s"]), "cpu_s": min(v["cpu_s"]),
                                    "rss_mb": max(v["rss_mb"]), "all": v["s"]}
                                for k, v in rs.items()}
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
