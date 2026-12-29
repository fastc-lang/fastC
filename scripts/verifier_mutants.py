"""Run one reproducible cargo-mutants shard for #222 in a disposable checkout."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
SHARDS = 2048
SUITES = ("check_elimination", "soundness_differential", "vir", "discharge",
          "refinement_differential", "verifier_semantics", "adversarial")
FILES = ("vir/**", "discharge/**", "refine.rs", "lower/checks.rs", "lower/mod.rs")
INCLUDE = (r"^crates/fastc/src/((vir|discharge)/|refine\.rs:|lower/(checks\.rs:|"
           r"mod\.rs:.*::(proven_at|elide_check|safety_check_removed|spec_check_kept)\b))")


def command(shard):
    if not 0 <= shard < SHARDS:
        raise ValueError(f"expected shard 0..{SHARDS - 1}")
    return [
        "cargo", "mutants", "-p", "fastc", "--profile", "faults", "--no-shuffle",
        "--sharding", "round-robin", "--shard", f"{shard}/{SHARDS}",
        *(f"--file=crates/fastc/src/{path}" for path in FILES),
        "--re", INCLUDE, "--cargo-arg=--locked", "--cargo-arg=--lib",
        *(f"--cargo-arg=--test={name}" for name in SUITES),
    ]


def report(planned, outcomes):
    """Count only complete, baseline-validated results from the expected shard."""
    rows = outcomes["outcomes"]
    if not rows or rows[0]["scenario"] != "Baseline" or rows[0]["summary"] != "Success":
        raise ValueError("missing or failed clean baseline")
    names = [m["name"] for m in planned]
    actual = [row["scenario"]["Mutant"]["name"] for row in rows[1:]]
    if not names or len(set(names)) != len(names) or Counter(actual) != Counter(names):
        raise ValueError("empty, duplicate or incomplete mutation results")
    counts = Counter(row["summary"] for row in rows[1:])
    if set(counts) - {"CaughtMutant", "MissedMutant", "Unviable"}:
        raise ValueError(f"incomplete testing; no rate computed: {dict(counts)}")
    caught = counts["CaughtMutant"]
    viable = caught + counts["MissedMutant"]
    rate = f"{caught}/{viable} ({caught / viable:.1%})" if viable else "no viable mutants"
    lines = [f"Generated verifier mutants: {rate} caught; {counts['Unviable']} unviable.",
             "This rate covers this shard only. Review each survivor before classifying it."]
    for name, row in zip(actual, rows[1:]):
        if row["summary"] == "MissedMutant":
            lines.append(f"- Unclassified: `{name}`")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--shard", required=True, type=int, help="zero-based shard number")
    ap.add_argument("--run", action="store_true", help="mutate a clean Linux checkout in place")
    args = ap.parse_args()
    cmd = command(args.shard)
    planned = json.loads(subprocess.check_output([*cmd, "--list", "--json"], cwd=ROOT))
    if not planned:
        sys.exit("no verifier mutants in shard")
    for mutant in planned:
        print(mutant["name"], flush=True)
    if not args.run:
        return 0
    if not sys.platform.startswith("linux") or not all(shutil.which(t) for t in ("cc", "z3")):
        sys.exit("execution requires Linux, cc and Z3")
    if subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT):
        sys.exit("use a clean disposable checkout for in-place mutations")
    out = ROOT / "target" / "verifier-mutants" / str(args.shard)
    out.mkdir(parents=True, exist_ok=False)
    (out / "plan.json").write_text(json.dumps(planned, indent=2), encoding="utf-8")
    env = {k: v for k, v in os.environ.items() if not k.startswith("FASTC_SOUNDNESS_")}
    env.pop("FASTC_FAULT", None)
    env.update(FASTC_SOUNDNESS_PROGRAMS="60", FASTC_SOUNDNESS_SEED="0x005eed93",
               INSTA_UPDATE="no")
    result = subprocess.run([*cmd, "--in-place", "--timeout=3600", "--output", str(out)],
                            cwd=ROOT, env=env)
    path = out / "mutants.out" / "outcomes.json"
    summary = report(planned, json.loads(path.read_text(encoding="utf-8")))
    heading = f"### Generated verifier mutants: shard {args.shard}/{SHARDS}\n\n"
    print(summary)
    if dest := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(dest, "a", encoding="utf-8") as fh:
            fh.write(heading + summary + "\n")
    return result.returncode


if __name__ == "__main__":
    sys.exit(main())
