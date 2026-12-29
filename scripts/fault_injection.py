#!/usr/bin/env python3
"""Verifier fault injection (#186): how many planted verifier bugs do
fastC's test suites catch?

Builds the `fastc` test binaries once with the `fault-injection` feature
(profile `faults`: optimised, with debug assertions), runs them without a
fault (the baseline, which must pass), then once per fault in
`crates/fastc/src/fault.rs` with `FASTC_FAULT=<name>`. A fault is
*killed* when some test that passes on the baseline fails with it; each
test binary that fails is a *net* that caught it.

Writes a CSV (one row per fault) and a Markdown summary with the kill
rate. Usage:

    scripts/fault_injection.py                    # every fault, every suite
    scripts/fault_injection.py --faults bv-lt-as-le,iv-bounds-le
    scripts/fault_injection.py --suites lib,soundness_differential
    scripts/fault_injection.py --programs 200     # differential programs per run
    scripts/fault_injection.py --shard 2/6        # the second sixth of the faults (CI)

Needs z3 and a C compiler on PATH, like the suites themselves. See
docs/soundness-record.md.
"""

import argparse
import concurrent.futures
import csv
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "crates" / "fastc"
FAULT_RS = CRATE / "src" / "fault.rs"

# Faults whose wrong behaviour can only cost proofs, never produce a false
# "proven": surviving them is not a soundness gap, but the suites should
# still notice the lost proofs. Kept in sync with docs/soundness-record.md.
COMPLETENESS_ONLY = {"lower-drop-requires", "lower-prelude-reads-unknown", "lower-untyped-requires-off", "vir-address-through-deref-refused", "lower-nested-call-args-refused", "lower-call-arg-address-refused", "lower-places-off"}

# Faults that survive every suite because no program can tell them apart
# from the real verifier, with why (docs/soundness-record.md). Any other
# survivor fails the run (exit status 1): add a test that kills it, or a
# reason here.
HARMLESS: dict[str, str] = {
    "lower-narrow-cview-ignored": (
        "VIR's model of lowering's type inference agrees with the typechecker on every "
        "expression VIR lowers (a literal on the left is i32, a constant or a call its "
        "declared type), so the refusal never fires today; it guards against the two drifting"
    ),
    "elim-detail-ignored": (
        "a proven check's detail (type i32, len 4, slice s) always matches lowering's own view "
        "of the operation, because VIR refuses arithmetic whose C type would differ; the "
        "comparison is the backstop for that refusal"
    ),
    "elim-in-spec": (
        "VIR places safety checks only in body code, never in a clause, @assert, @invariant "
        "or ghost expression, so no proven check has a span inside a specification"
    ),
    "elim-duplicate-span": (
        "no two obligations of one function share a kind and a non-empty span (synthetic code "
        "gets an empty span, which never removes a check)"
    ),
}


def faults():
    """(name, layer, description) of every fault in fault.rs."""
    text = FAULT_RS.read_text()
    table = text.split("pub const FAULTS", 1)[1].split("];", 1)[0]
    found = re.findall(r'\(\s*"([^"]+)",\s*"([^"]+)",\s*"((?:[^"\\]|\\.)*)",?\s*\)', table)
    if not found:
        sys.exit("fault_injection: no faults found in fault.rs")
    return found


def build(cargo_args):
    """Build the test binaries; [(suite name, path)]."""
    cmd = [
        "cargo", "test", "-p", "fastc", "--profile", "faults",
        "--features", "fault-injection", "--no-run", "--message-format=json",
    ] + cargo_args
    out = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, check=True, text=True)
    bins = []
    for line in out.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-artifact" or not msg.get("executable"):
            continue
        if not msg.get("profile", {}).get("test"):
            continue
        target = msg["target"]
        kind = target["kind"][0]
        name = "lib" if kind == "lib" else ("bin" if kind == "bin" else target["name"])
        bins.append((name, msg["executable"]))
    return sorted(set(bins))


def run_suite(path, fault, env_extra, timeout):
    """Run one test binary; (failed test names, crashed, timed out, seconds)."""
    env = dict(os.environ)
    env.update(env_extra)
    env["CARGO_MANIFEST_DIR"] = str(CRATE)
    env["INSTA_UPDATE"] = "no"
    env.pop("FASTC_FAULT", None)
    if fault:
        env["FASTC_FAULT"] = fault
    start = time.time()
    try:
        p = subprocess.run(
            [path], cwd=CRATE, env=env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, timeout=timeout, text=True, errors="replace",
        )
    except subprocess.TimeoutExpired:
        return set(), False, True, time.time() - start
    failed = set(re.findall(r"^test (\S+) \.\.\. FAILED", p.stdout, re.M))
    crashed = p.returncode != 0 and not failed
    return failed, crashed, False, time.time() - start


def run_all(bins, fault, env_extra, timeout, jobs):
    """{suite: (failed, crashed, timed_out, secs)} for one fault."""
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        futs = {pool.submit(run_suite, path, fault, env_extra, timeout): name for name, path in bins}
        return {futs[f]: f.result() for f in concurrent.futures.as_completed(futs)}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--faults", help="comma-separated fault names (default: all)")
    ap.add_argument("--suites", help="comma-separated test binaries (default: all): lib, bin, soundness_differential, ...")
    ap.add_argument("--programs", type=int, default=150, help="FASTC_SOUNDNESS_PROGRAMS for the differential harness (default 150)")
    ap.add_argument("--seed", default="0x005eed93", help="FASTC_SOUNDNESS_SEED (default: the CI seed)")
    ap.add_argument("--timeout", type=int, default=1800, help="seconds per test binary (default 1800)")
    ap.add_argument("--jobs", type=int, default=3, help="test binaries run at once (default 3)")
    ap.add_argument("--shard", help="K/N: run only every N-th fault, starting with the K-th (1-based)")
    ap.add_argument("--out", default=str(ROOT / "target" / "fault-injection"), help="output directory")
    pilot = ap.add_mutually_exclusive_group()
    pilot.add_argument("--prepare-baseline", type=Path, help="write a passing full baseline tar for CI")
    pilot.add_argument("--reuse-baseline", type=Path, help="restore this run's digest-checked baseline tar")
    args = ap.parse_args()
    if args.prepare_baseline or args.reuse_baseline:
        import fault_bundle
        if args.suites or args.faults or (args.prepare_baseline and args.shard):
            ap.error("shared baselines require the full build; shard only on reuse")

    all_faults = faults()
    if args.faults:
        wanted = args.faults.split(",")
        unknown = set(wanted) - {f[0] for f in all_faults}
        if unknown:
            sys.exit(f"fault_injection: unknown faults: {', '.join(sorted(unknown))}")
        all_faults = [f for f in all_faults if f[0] in wanted]
    if args.shard:
        k, n = (int(x) for x in args.shard.split("/"))
        if not 1 <= k <= n:
            sys.exit("fault_injection: --shard K/N needs 1 <= K <= N")
        all_faults = all_faults[k - 1::n]

    env_extra = {
        "FASTC_SOUNDNESS_PROGRAMS": str(args.programs),
        "FASTC_SOUNDNESS_SEED": args.seed,
    }
    if args.prepare_baseline or args.reuse_baseline:
        context = fault_bundle.context(ROOT, env_extra, args.jobs, args.timeout)
    if args.reuse_baseline:
        bins = fault_bundle.restore(ROOT, args.reuse_baseline, context)
    else:
        bins = build(["--locked"] if args.prepare_baseline else [])
    if args.suites:
        keep = set(args.suites.split(","))
        bins = [b for b in bins if b[0] in keep]
    if not bins:
        sys.exit("fault_injection: no test binaries selected")
    out = Path(args.out)
    if not args.prepare_baseline:
        out.mkdir(parents=True, exist_ok=True)
    if not args.reuse_baseline:
        baseline(bins, env_extra, args.timeout, args.jobs)
    if args.prepare_baseline:
        fault_bundle.pack(ROOT, args.prepare_baseline, context, bins)
        return 0

    rows = []
    for name, layer, desc in all_faults:
        t0 = time.time()
        res = run_all(bins, name, env_extra, args.timeout, args.jobs)
        nets = sorted(n for n, (failed, crashed, to, _) in res.items() if failed or crashed)
        timeouts = sorted(n for n, r in res.items() if r[2])
        tests = sorted(f"{n}::{t}" for n, r in res.items() for t in r[0])
        if nets:
            status = "killed"
        elif timeouts:
            status = "timeout"
        elif name in HARMLESS:
            status = "harmless"
        else:
            status = "survived"
        rows.append({
            "fault": name, "layer": layer, "status": status,
            "nets": " ".join(nets), "timeouts": " ".join(timeouts),
            "failed_tests": len(tests), "examples": " ".join(tests[:5]),
            "completeness_only": "yes" if name in COMPLETENESS_ONLY else "no",
            "seconds": round(time.time() - t0), "description": desc,
        })
        print(f"{status:9} {name:34} {' '.join(nets) or '-'}", flush=True)

    with open(out / "faults.csv", "w", newline="") as fh:
        w = csv.DictWriter(fh, fieldnames=list(rows[0].keys()))
        w.writeheader()
        w.writerows(rows)

    killed = sum(r["status"] == "killed" for r in rows)
    timeouts = sum(r["status"] == "timeout" for r in rows)
    harmless = sum(r["status"] == "harmless" for r in rows)
    total = len(rows)
    nets = {}
    for r in rows:
        for n in r["nets"].split():
            nets[n] = nets.get(n, 0) + 1
    lines = [
        f"# Fault injection: {killed} of {total} faults killed"
        + (f", {harmless} survived but can't change a verdict" if harmless else "")
        + (f", {timeouts} timed out" if timeouts else ""),
        "",
        f"Suites: {len(bins)} test binaries; differential harness: "
        f"{args.programs} programs, seed {args.seed}.",
        "",
        "| Fault | Layer | Status | Caught by |",
        "|---|---|---|---|",
    ]
    for r in rows:
        why = HARMLESS.get(r["fault"], "") if r["status"] == "harmless" else ""
        lines.append(f"| `{r['fault']}` | {r['layer']} | {r['status']} | {r['nets'] or why or '-'} |")
    lines += ["", "| Net | Faults caught |", "|---|---|"]
    for n, c in sorted(nets.items(), key=lambda x: (-x[1], x[0])):
        lines.append(f"| {n} | {c} |")
    (out / "summary.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines[:1]))
    print(f"wrote {out / 'faults.csv'} and {out / 'summary.md'}")
    unexplained = [r["fault"] for r in rows if r["status"] not in ("killed", "harmless")]
    if unexplained:
        print(f"not killed, and not known to be harmless: {', '.join(unexplained)}", file=sys.stderr)
        return 1
    return 0


def baseline(bins, env_extra, timeout, jobs):
    print(f"baseline: {len(bins)} test binaries", flush=True)
    base = run_all(bins, None, env_extra, timeout, jobs)
    broken = {n: r for n, r in base.items() if r[0] or r[1] or r[2]}
    if broken:
        for n, (failed, crashed, to, _) in broken.items():
            print(f"  baseline failure in {n}: {sorted(failed)} crashed={crashed} timeout={to}")
        sys.exit("fault_injection: the baseline must pass")


if __name__ == "__main__":
    sys.exit(main())
