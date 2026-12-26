#!/usr/bin/env python3
"""Incremental-build-at-scale measurements (#231, #99).

Generates the deterministic `scale_*` fixtures with
`fastc bench --write-fixture` and measures, per size:

* `fastc check`: cold, no-op re-run, after a one-function-body edit and
  after a one-contract edit;
* `fastc prove`: cold (empty caches), no-op re-run, after each edit kind;
* `fastc build --level V3` (fastC only) and the C compiler on its output,
  cold and after each edit kind, plus a no-op `fastc build --cc`;
* peak RSS of each fastc run and the size of the emitted C.

Every time is the minimum of --runs runs (wall clock, one process per
run). Each edit run uses a fresh edit number, so its SMT queries are new.
Prints a JSON document; `report.py` turns it into tables.

Usage: run.py --fastc target/release/fastc --work /tmp/fastc-scale \
              [--sizes 10k,50k,100k,250k] [--runs 3] [--cold-runs 1] \
              [--generator FASTC]

--generator is the fastc that writes and edits the fixtures (default
--fastc): pass a current one to measure a compiler older than
`fastc bench --write-fixture`.

z3 must be on PATH. The global build cache is redirected (XDG_CACHE_HOME)
into --work, so the user's cache is not touched.
"""
import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time


def run(cmd, cwd, env, check=True):
    """Run cmd; return (wall seconds, CPU seconds, peak RSS in MB,
    stdout+stderr)."""
    start = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT)
    out = p.stdout.read()
    _, status, usage = os.wait4(p.pid, 0)
    elapsed = time.perf_counter() - start
    p.returncode = os.waitstatus_to_exitcode(status)
    text = out.decode(errors="replace")
    if check and p.returncode != 0:
        sys.exit(f"command failed ({p.returncode}): {' '.join(cmd)}\n{text[-3000:]}")
    return elapsed, usage.ru_utime + usage.ru_stime, usage.ru_maxrss / 1024.0, text


def isolated_env(work):
    env = dict(os.environ)
    for key in ("FASTC_CACHE_DIR", "FASTC_DAEMON", "FASTC_INCREMENTAL",
                "FASTC_CACHE_READONLY", "FASTC_BUILD_CACHE"):
        env.pop(key, None)
    home = os.path.abspath(os.path.join(work, "xdg-cache"))
    env.update(XDG_CACHE_HOME=home, FASTC_USER_CACHE_HOME=home)
    return env


class Bench:
    def __init__(self, args):
        self.fastc = os.path.abspath(args.fastc)
        self.generator = os.path.abspath(args.generator or args.fastc)
        self.work = os.path.abspath(args.work)
        self.runs = args.runs
        self.cold_runs = args.cold_runs
        self.env = isolated_env(self.work)
        self.edit_n = 1

    def fixture(self, name):
        subprocess.run([self.generator, "bench", "--write-fixture", name,
                        "--fixture-dir", self.work], check=True,
                       stdout=subprocess.DEVNULL, env=self.env)
        return os.path.join(self.work, name)

    def edit(self, name, kind):
        args = [self.generator, "bench", "--write-fixture", name, "--fixture-dir",
                self.work, "--edit", kind, "--edit-n", str(self.edit_n)]
        self.edit_n += 1
        subprocess.run(args, check=True, stdout=subprocess.DEVNULL, env=self.env)

    def measure(self, cmd, cwd, runs, before=None):
        """min seconds and max RSS over `runs` runs; `before` runs untimed
        before each run."""
        times, cpu, rss, out = [], [], [], ""
        for _ in range(runs):
            if before:
                before()
            t, c, m, out = run(cmd, cwd, self.env)
            times.append(round(t, 3))
            cpu.append(round(c, 3))
            rss.append(m)
        return {"s": min(times), "cpu_s": min(cpu), "all": times,
                "rss_mb": round(max(rss), 1)}, out

    def clear_caches(self, root):
        for path in [os.path.join(root, ".fastc"), os.path.join(root, "build"),
                     self.env["FASTC_USER_CACHE_HOME"]]:
            if os.path.lexists(path):
                shutil.rmtree(path)

    def size(self, size):
        res = {}
        name = f"scale_{size}"
        root = self.fixture(name)
        main = "src/main.fc"
        lines = 0
        for dirpath, _, files in os.walk(os.path.join(root, "src")):
            for f in files:
                with open(os.path.join(dirpath, f)) as fh:
                    lines += sum(1 for _ in fh)
        res["lines"] = lines
        res["modules"] = len(os.listdir(os.path.join(root, "src"))) - 1
        check = [self.fastc, "check", main]
        res["check_cold"], _ = self.measure(
            check, root, self.cold_runs, before=lambda: self.clear_caches(root))
        res["check_noop"], _ = self.measure(check, root, self.runs)
        for kind in ["body", "contract"]:
            res[f"check_{kind}"], _ = self.measure(
                check, root, self.runs, before=lambda k=kind: self.edit(name, k))
        self.edit(name, "reset")

        prove = [self.fastc, "prove", main]
        res["prove_cold"], out = self.measure(
            prove, root, self.cold_runs, before=lambda: self.clear_caches(root))
        res["prove_summary"] = [l for l in out.splitlines() if "obligations:" in l][-1:]
        res["prove_noop"], _ = self.measure(prove, root, self.runs)
        for kind in ["body", "contract"]:
            res[f"prove_{kind}"], _ = self.measure(
                prove, root, self.runs, before=lambda k=kind: self.edit(name, k))
        self.edit(name, "reset")
        shutil.rmtree(root)

        # `fastc build`: the _nospec variant (the spec gate needs a
        # person-approved specs.lock, which a generator must not write).
        bname = f"scale_{size}_nospec"
        broot = self.fixture(bname)
        build = [self.fastc, "build", "--level", "V3"]
        cc = ["cc", "build/main.c", "-o", "build/main", "-g", "-O0", "-lm"]
        res["build_cold"], _ = self.measure(
            build, broot, self.cold_runs, before=lambda: self.clear_caches(broot))
        res["cc_O0"], _ = self.measure(cc, broot, self.cold_runs)
        res["cc_O2"], _ = self.measure(
            ["cc", "build/main.c", "-o", "build/main", "-O2", "-lm"], broot, 1)
        with open(os.path.join(broot, "build", "main.c"), "rb") as fh:
            c = fh.read()
        res["c_bytes"] = len(c)
        res["c_lines"] = c.count(b"\n")
        res["build_noop_cc"], _ = self.measure(build + ["--cc"], broot, self.runs)
        for kind in ["body", "contract"]:
            res[f"build_{kind}"], _ = self.measure(
                build, broot, self.runs, before=lambda k=kind: self.edit(bname, k))
        shutil.rmtree(broot)
        return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fastc", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--sizes", default="10k,50k,100k,250k")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--cold-runs", type=int, default=1)
    ap.add_argument("--generator")
    args = ap.parse_args()
    if not all(re.fullmatch(r"[0-9]+k", s) for s in args.sizes.split(",")):
        ap.error("expected comma-separated fixture sizes, e.g. 10k,100k")
    if min(args.runs, args.cold_runs) < 1:
        ap.error("run counts must be positive")
    os.makedirs(args.work, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.work) as work:
        args.work = work
        measure_sizes(args)


def measure_sizes(args):
    b = Bench(args)
    z3 = subprocess.run(["z3", "--version"], capture_output=True, text=True).stdout.strip()
    cc = subprocess.run(["cc", "--version"], capture_output=True, text=True).stdout.splitlines()[0]
    out = {
        "machine": platform.processor() or platform.machine(),
        "cpus": os.cpu_count(),
        "z3": z3,
        "cc": cc,
        "fastc": subprocess.run([b.fastc, "--version"], capture_output=True,
                                text=True).stdout.strip(),
        "load_before": os.getloadavg(),
        "runs": args.runs,
        "cold_runs": args.cold_runs,
        "sizes": {},
    }
    for size in args.sizes.split(","):
        print(f"measuring {size} ...", file=sys.stderr)
        out["sizes"][size] = b.size(size)
        out["sizes"][size]["load_after"] = os.getloadavg()
        print(json.dumps(out["sizes"][size]), file=sys.stderr)
    out["load_after"] = os.getloadavg()
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
