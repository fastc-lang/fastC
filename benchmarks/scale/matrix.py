#!/usr/bin/env python3
"""The edit matrix at scale (#231): `fastc check`, `fastc prove` and
`fastc build --cc` at V2 and V3, cold, as a no-op and after each kind of
edit, for one or more compilers, interleaved.

Usage: matrix.py --fastc before=OLD --fastc after=NEW --work /tmp/fastc-matrix
                 [--sizes 10k,100k] [--runs 3] [--generator NEW]
                 [--commands check,prove,build_v2,build_v3]
                 [--edits cold,noop,body,signature,contract,newfn] > out.json
       matrix.py --report out.json      (markdown tables)

Edits (`fastc bench --write-fixture NAME --edit KIND`), all to `g0_grow`
of the middle module, each run a new one (so its SMT queries are new):

  body       its `return` changes; signature and contracts stay
  signature  its parameter is renamed: its interface changes, so the
             modules that may call it are checked again
  contract   its `@requires` changes: its callers' proofs change too
  newfn      a new function with a contract is added to the module

Each round runs every measurement with each compiler in turn (each on its
own copy of the fixture and its own caches), so they see the same machine
load. A label ending in `+daemon` (`--fastc new+daemon=NEW`) runs the
checks and builds through `fastc daemon` (RFC 0015 phase 4): the daemon is started on
its fixture and those commands run with `FASTC_DAEMON=1`; their CPU time is
the daemon's (and its children's, the C compiler and Z3) plus the
client's. Daemon rows record resident size after each request and the
daemon's lifetime high-water mark separately. Wall and CPU time (user + sys of fastc and its children: Z3, the C
compiler) and peak RSS come from `wait4`; the minimum over the rounds is
reported for times and the maximum for peak RSS, with every run in the
JSON on stdout. Windows measures wall time and fastc's peak working set;
CPU and load are null. Daemon measurements require Linux /proc.

`check` and `prove` run on `scale_<size>`; the builds on
`scale_<size>_nospec` (the spec gate refuses specs no person approved).
"""
import argparse
import contextlib
import json
import os
import platform
import runpy
import shutil
import subprocess
import sys
import tempfile
import time



def load():
    return os.getloadavg() if hasattr(os, "getloadavg") else None


def cc_version():
    for name in (["clang-cl", "clang", "gcc"] if os.name == "nt" else ["cc"]):
        if shutil.which(name):
            version = subprocess.run([name, "--version"], capture_output=True, text=True)
            if version.stdout.strip():
                return version.stdout.splitlines()[0]
    return None


_memory = runpy.run_path(os.path.join(os.path.dirname(__file__), "..", "process_memory.py"))
wait_usage = _memory["wait_usage"]
windows_peak_mb = _memory["windows_peak_mb"]


def daemon_memory(lines):
    """Linux /proc status: current and lifetime maximum RSS in MiB."""
    values = {}
    for line in lines:
        if line.startswith(("VmRSS:", "VmHWM:")):
            name, size, unit = line.split()
            if unit != "kB":
                raise ValueError(f"unexpected unit for {name}: {unit}")
            values[name] = int(size) / 1024.0
    return values.get("VmRSS:"), values.get("VmHWM:")


def run(cmd, cwd, env):
    """Run cmd; return (exit code, wall s, CPU s, peak RSS MB, output)."""
    start = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT)
    with p.stdout:
        output = p.stdout.read()
    cpu, peak = wait_usage(p)
    elapsed = time.perf_counter() - start
    return p.returncode, elapsed, cpu, peak, output.decode(errors="replace")

COMMANDS = {
    "check": (False, ["check", "src/main.fc"]),
    "prove": (False, ["prove", "src/main.fc"]),
    "build_v2": (True, ["build", "--level", "V2", "--cc"]),
    "build_v3": (True, ["build", "--level", "V3", "--cc"]),
}
EDITS = ["cold", "noop", "body", "signature", "contract", "newfn"]


class Side:
    def __init__(self, label, exe, work, gen, env, index=0):
        self.label = label
        self.exe = os.path.abspath(exe)
        self.work = os.path.join(work, f"compiler-{index}")
        self.gen = gen
        self.env = dict(env, XDG_CACHE_HOME=os.path.join(self.work, "xdg-cache"))
        self.env["FASTC_USER_CACHE_HOME"] = os.path.abspath(self.env["XDG_CACHE_HOME"])
        # Never pick up a shared proof cache or daemon from the caller.
        self.env.pop("FASTC_CACHE_DIR", None)
        self.env.pop("FASTC_DAEMON", None)
        self.env.pop("FASTC_INCREMENTAL", None)
        self.daemon = label.endswith("+daemon")
        self.proc = None

    def start(self, root):
        """Start the daemon on `root` (a `+daemon` side)."""
        self.stop(root)
        self.daemon_root = root
        self.log_path = os.path.join(self.work, "daemon.log")
        self.log_offset = 0
        with open(self.log_path, "wb") as log:
            self.proc = subprocess.Popen([self.exe, "daemon"], cwd=root, env=self.env,
                                         stdout=subprocess.DEVNULL, stderr=log)
        sock = os.path.join(root, ".fastc", "daemon.sock")
        for _ in range(400):
            if os.path.exists(sock):
                return
            time.sleep(0.025)
        self.stop(root)
        sys.exit(f"{self.label}: the daemon did not start")

    def close(self):
        if self.proc:
            self.stop(self.daemon_root)

    def stop(self, root):
        if self.proc:
            subprocess.run([self.exe, "daemon", "--stop"], cwd=root, env=self.env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                # Its socket went with the caches (a cold run).
                self.proc.kill()
                self.proc.wait()
            self.proc = None

    def require_served(self):
        # Older compilers silently run checks locally. The daemon writes
        # this line before returning the status to the client.
        with open(self.log_path, "rb") as log:
            log.seek(self.log_offset)
            lines = log.readlines()
            self.log_offset = log.tell()
        if sum(line.startswith(b"fastc daemon: served `") for line in lines) != 1:
            sys.exit(f"{self.label}: expected one daemon request; refusing fallback timing")

    def daemon_usage(self):
        """Daemon and child CPU seconds, daemon RSS and lifetime peak MiB."""
        with open(f"/proc/{self.proc.pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        tick = os.sysconf("SC_CLK_TCK")
        cpu = sum(int(x) for x in fields[11:15]) / tick
        with open(f"/proc/{self.proc.pid}/status") as f:
            rss, peak = daemon_memory(f)
        return cpu, rss, peak

    def fixture(self, name):
        subprocess.run([self.gen, "bench", "--write-fixture", name, "--fixture-dir",
                        self.work], check=True, stdout=subprocess.DEVNULL, env=self.env)
        return os.path.join(self.work, name)

    def edit(self, name, kind, n=0):
        cmd = [self.gen, "bench", "--write-fixture", name, "--fixture-dir", self.work,
               "--edit", kind]
        if kind != "reset":
            cmd += ["--edit-n", str(n)]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, env=self.env)

    def clear(self, root):
        for d in [os.path.join(root, ".fastc"), os.path.join(root, "build"),
                  self.env["XDG_CACHE_HOME"]]:
            if os.path.exists(d):
                shutil.rmtree(d)


def report(path):
    """Markdown tables (minimum wall and CPU, maximum peak RSS) of a
    JSON document this script printed."""
    with open(path, encoding="utf-8-sig") as stream:
        doc = json.load(stream)
    for size, res in doc["sizes"].items():
        if size.endswith("_load_after"):
            continue
        labels = list(res)
        keys = list(res[labels[0]])
        print(f"\n#### {size}\n")
        head = "| | " + " | ".join(f"{l} wall | {l} CPU" for l in labels) + " | RSS (MiB) |"
        if any(l.endswith("+daemon") for l in labels):
            print("Fresh: peak RSS. Daemon: post-request RSS (lifetime peak in parentheses).\n")
        print(head)
        print("|---|" + "---:|" * (2 * len(labels) + 1))
        for k in keys:
            cells = []
            for l in labels:
                r = res[l].get(k)
                if not r or "failed" in r:
                    cells += ["failed", ""]
                else:
                    cpu = r["min_cpu_s"]
                    cells += [f"{r['min_s']:.2f} s", "n/a" if cpu is None else f"{cpu:.2f} s"]
            memory = []
            for label in labels:
                row = res[label].get(k, {})
                m = row.get("max_rss_mb")
                peak = row.get("max_daemon_hwm_mb")
                cell = "n/a" if m is None else f"{m:.0f}"
                memory.append(cell if peak is None else f"{cell} ({peak:.0f})")
            rss = " / ".join(memory)
            print(f"| `{k}` | " + " | ".join(cells) + f" | {rss} |")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--report":
        report(sys.argv[2])
        return
    ap = argparse.ArgumentParser()
    ap.add_argument("--fastc", action="append", required=True,
                    help="LABEL=PATH (repeat to compare compilers)")
    ap.add_argument("--work", required=True)
    ap.add_argument("--sizes", default="10k,100k")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--cold-runs", type=int, default=1)
    ap.add_argument("--generator", help="the fastc that writes and edits fixtures "
                    "(default: the last --fastc)")
    ap.add_argument("--commands", default=",".join(COMMANDS))
    ap.add_argument("--edits", default=",".join(EDITS))
    args = ap.parse_args()
    work = os.path.abspath(args.work)
    pairs = [f.split("=", 1) if "=" in f else (f"c{i}", f)
             for i, f in enumerate(args.fastc)]
    if any(not label or not exe for label, exe in pairs):
        ap.error("expected a nonempty compiler label and path")
    if len({label for label, _ in pairs}) != len(pairs):
        ap.error("compiler labels must be unique")
    sizes = args.sizes.split(",")
    if not all(size in ("10k", "50k", "100k", "250k", "1000k") for size in sizes):
        ap.error("expected fixture sizes 10k,50k,100k,250k,1000k")
    if len(set(sizes)) != len(sizes):
        ap.error("fixture sizes must be unique")
    os.makedirs(work, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=work, prefix="m-") as scratch, contextlib.ExitStack() as stack:
        gen = os.path.abspath(args.generator or pairs[-1][1])
        sides = [Side(label, exe, scratch, gen, os.environ, i)
                 for i, (label, exe) in enumerate(pairs)]
        for side in sides:
            stack.callback(side.close)
        measure(ap, args, sides)


def measure(ap, args, sides):
    if any(s.daemon for s in sides) and not sys.platform.startswith("linux"):
        ap.error("+daemon requires Linux /proc")
    if min(args.runs, args.cold_runs) < 1:
        ap.error("run counts must be positive")
    commands = args.commands.split(",")
    edits = args.edits.split(",")
    if not sys.platform.startswith("linux") and any(c.startswith("build_") for c in commands):
        ap.error("build cache isolation requires Linux; use --commands check,prove")
    for c in commands:
        if c not in COMMANDS:
            sys.exit(f"unknown command {c!r}; known: {', '.join(COMMANDS)}")
    for e in edits:
        if e not in EDITS:
            sys.exit(f"unknown edit {e!r}; known: {', '.join(EDITS)}")
    out = {
        "machine": platform.processor() or platform.machine(),
        "platform": platform.platform(),
        "cpus": os.cpu_count(),
        "z3": subprocess.run(["z3", "--version"], capture_output=True,
                             text=True).stdout.strip(),
        "cc": cc_version(),
        "compilers": {s.label: subprocess.run([s.exe, "--version"], capture_output=True,
                                              text=True).stdout.strip() for s in sides},
        "runs": args.runs,
        "load_before": load(),
        "sizes": {},
    }
    n = 100
    failed = False
    for size in args.sizes.split(","):
        res = {s.label: {} for s in sides}
        for cmd_name in commands:
            nospec, cmd = COMMANDS[cmd_name]
            name = f"scale_{size}" + ("_nospec" if nospec else "")
            roots = {s.label: s.fixture(name) for s in sides}
            for s in sides:
                if s.daemon and (nospec or cmd_name == "check"):
                    s.start(roots[s.label])
            for edit in edits:
                rounds = args.cold_runs if edit == "cold" else args.runs
                for _ in range(rounds):
                    n += 1
                    for s in sides:
                        root = roots[s.label]
                        through = s.daemon and (nospec or cmd_name == "check")
                        if edit == "cold":
                            if through:
                                s.stop(root)
                            s.clear(root)
                            if through:
                                s.start(root)
                        elif edit != "noop":
                            s.edit(name, edit, n)
                        env = dict(s.env, FASTC_DAEMON="1") if through else s.env
                        before = s.daemon_usage()[0] if through else 0.0
                        code, t, c, m, text = run([s.exe] + cmd, root, env)
                        if through:
                            s.require_served()
                            after, m, peak = s.daemon_usage()
                            c += after - before
                        r = res[s.label].setdefault(f"{cmd_name}/{edit}",
                                                    {"s": [], "cpu_s": [], "rss_mb": []})
                        if code != 0:
                            failed = True
                            r["failed"] = text[-2000:]
                            print(f"FAILED ({code}): {' '.join(cmd)}\n{text[-2000:]}",
                                  file=sys.stderr)
                        r["s"].append(round(t, 3))
                        r["cpu_s"].append(None if c is None else round(c, 3))
                        r["rss_mb"].append(None if m is None else round(m, 1))
                        if through:
                            r.setdefault("daemon_hwm_mb", []).append(
                                None if peak is None else round(peak, 1))
                        if edit not in ("cold", "noop"):
                            s.edit(name, "reset")
                        usage = "" if c is None else f", {c:.2f} s CPU"
                        if m is not None:
                            usage += f", {m:.0f} MiB"
                        if through and peak is not None:
                            usage += f" (daemon lifetime peak {peak:.0f} MiB)"
                        print(f"{size} {cmd_name}/{edit} {s.label}: {t:.2f} s wall{usage}",
                              file=sys.stderr)
            for s in sides:
                s.stop(roots[s.label])
                shutil.rmtree(roots[s.label], ignore_errors=True)
        for s in sides:
            for r in res[s.label].values():
                r["min_s"] = min(r["s"])
                r["min_cpu_s"] = min((x for x in r["cpu_s"] if x is not None), default=None)
                r["max_rss_mb"] = max((x for x in r["rss_mb"] if x is not None), default=None)
                if "daemon_hwm_mb" in r:
                    r["max_daemon_hwm_mb"] = max(
                        (x for x in r["daemon_hwm_mb"] if x is not None), default=None)
        out["sizes"][size] = res
        out["sizes"][size + "_load_after"] = load()
    out["load_after"] = load()
    print(json.dumps(out, indent=1))
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
