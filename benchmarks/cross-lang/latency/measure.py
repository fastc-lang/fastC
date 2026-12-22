#!/usr/bin/env python3
"""Edit-to-binary latency (#64): fastC against Rust on shared fixtures,
with the edits RattleProof uses for Rattle (benchmarks/lib/incremental.sh).

Fixtures
- track-a: RattleProof's Track A program (Rust, 732 lines: rng, lz77,
  graph, a stack machine), fetched at a pinned commit, and its fastC port in
  track-a/fastc/ (same output byte for byte).
- a1..a6: the agent-task reference solutions (benchmarks/agent-tasks/),
  fastC and Rust, each a small library with hidden tests.

Edits (applied to a scratch copy, timed, then reverted and rebuilt
untimed), as in incremental.sh, except that each run's edit is different
(the run number is part of it): fastC's build and proof caches are keyed on
content, so repeating one edit would measure a cache hit, not an edit.
  const  change the seed constant (track-a only)
  body   add one statement at the top of a function
  fn     append a new function

Each measurement is one process run, start-up included, timed with
time.perf_counter around subprocess.run: WARMUPS unrecorded runs, then RUNS
recorded ones. Every row is kept in latency.csv; summary.md has the medians.

    python3 -I benchmarks/cross-lang/latency/measure.py --out /tmp/latency
    python3 -I benchmarks/cross-lang/latency/measure.py --summarize /tmp/latency/latency.csv

Standard library only. Needs fastc (target/release), z3 (Z3_DIR), cc, cargo,
rustc; Kani with --kani-home (see RESULTS.md).
"""

from __future__ import annotations

import argparse
import csv
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
TASKS = REPO / "benchmarks" / "agent-tasks" / "tasks"
RATTLEPROOF_URL = "https://gitlab.com/rattleproof/rattleproof.git"
RATTLEPROOF_COMMIT = "64c30477dbda54ea35cde98f0a38a266806daada"
KANI_TASKS = ["a1_parse_u32", "a3_find_sorted", "a5_utf8_valid"]
FIELDS = ["fixture", "lang", "tool", "edit", "phase", "run", "ms", "exit"]
CARGO_TOML = '[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n'

FC_BODY_LINE = "    let rp_edit: u8 = cast(u8, {n});"
FC_FN = "\nfn rattleproof_added_fn(x: u64) -> u64 {{\n    return (x * cast(u64, {n}));\n}}\n"
RS_BODY_LINE = "    let _rattleproof_edit = {n}u8;"
RS_FN = "\nfn rattleproof_added_fn(x: u64) -> u64 {{\n    x.wrapping_mul({n})\n}}\n"
CONST_FROM = "0x5A2_2026_1219"


def const_to(n: int) -> str:
    return f"0x5A2_2026_{1220 + n:04d}"


def sh(cmd: list[str], cwd: Path, env: dict, timeout: int = 900) -> tuple[float, int, str]:
    t0 = time.perf_counter()
    try:
        p = subprocess.run(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           text=True, timeout=timeout)
        rc, out = p.returncode, p.stdout
    except subprocess.TimeoutExpired:
        rc, out = 124, "timeout"
    return (time.perf_counter() - t0) * 1000.0, rc, out


def insert_after_first(path: Path, pattern: str, line: str) -> None:
    src = path.read_text()
    m = re.search(pattern, src, re.M)
    if not m:
        raise RuntimeError(f"no {pattern!r} in {path}")
    path.write_text(src[:m.end()] + "\n" + line + src[m.end():])


def fastc_edit(kind: str, proj: Path, n: int) -> None:
    main = proj / "src" / "main.fc"
    if kind == "const":
        main.write_text(main.read_text().replace(CONST_FROM, const_to(n)))
    elif kind == "body":
        insert_after_first(main, r"^fn main\(\) -> i32 \{", FC_BODY_LINE.format(n=n) + "\n    discard(rp_edit);")
    elif kind == "fn":
        main.write_text(main.read_text() + FC_FN.format(n=n))


def rust_edit(kind: str, src: Path, binary: bool, n: int) -> None:
    if kind == "const":
        src.write_text(src.read_text().replace(CONST_FROM, const_to(n)))
    elif kind == "body":
        # As incremental.sh: the top of main() in a binary; else the first fn.
        pat = r"^fn main\(\) \{" if binary else r"^\s*(pub )?fn [a-z_0-9]+\([^)]*\)[^{]*\{"
        insert_after_first(src, pat, RS_BODY_LINE.format(n=n))
    elif kind == "fn":
        src.write_text(src.read_text() + RS_FN.format(n=n))


class Bench:
    def __init__(self, out: Path, runs: int, warmups: int, env: dict, kani_env: dict | None):
        self.out, self.runs, self.warmups, self.env, self.kani_env = out, runs, warmups, env, kani_env
        self.serial = 0  # makes every edit unique within a run
        self.csv = out / "latency.csv"
        new = not self.csv.exists()
        self.f = self.csv.open("a", newline="")
        self.w = csv.DictWriter(self.f, fieldnames=FIELDS)
        if new:
            self.w.writeheader()

    def record(self, **row) -> None:
        self.w.writerow(row)
        self.f.flush()

    def loop(self, fixture: str, lang: str, tool: str, edit: str, work: Path, pristine: Path,
             apply, cmd: list[str], cwd: Path, env: dict, rebuild: list[str] | None = None,
             cold: list[Path] | None = None) -> None:
        """Edit -> timed build -> restore -> untimed rebuild, WARMUPS + RUNS
        times. `cold` lists cache paths removed before every timed run (a
        cold build); otherwise caches stay warm (incremental)."""
        for i in range(1, self.warmups + self.runs + 1):
            self.serial += 1
            apply(edit, self.serial % 200 + 2)
            for c in cold or []:
                shutil.rmtree(c, ignore_errors=True)
            ms, rc, out = sh(cmd, cwd, env)
            phase = "warmup" if i <= self.warmups else "measured"
            self.record(fixture=fixture, lang=lang, tool=tool, edit=edit, phase=phase, run=i, ms=f"{ms:.1f}", exit=rc)
            if rc != 0 and i == 1:
                (self.out / f"fail-{fixture}-{lang}-{tool}-{edit}.log").write_text(out[-4000:])
            restore(work, pristine)
            sh(rebuild or cmd, cwd, env)
        print(f"  {fixture} {lang} {tool} {edit}: done", flush=True)


def restore(work: Path, pristine: Path) -> None:
    for f in pristine.rglob("*"):
        if f.is_file():
            dst = work / f.relative_to(pristine)
            dst.parent.mkdir(parents=True, exist_ok=True)
            if not dst.exists() or dst.read_bytes() != f.read_bytes():
                shutil.copy2(f, dst)


FASTC_TOOLS = {
    # tool: (command, cold caches?)
    "fastc check": (["fastc", "check", "src/main.fc"], False),
    "fastc build V1 (unproved) --cc": (["fastc", "build", "--level", "V1", "--cc"], False),
    "fastc prove": (["fastc", "prove", "src/main.fc"], False),
    "fastc build V3 --cc": (["fastc", "build", "--level", "V3", "--cc"], False),
    "fastc build V3 --cc, cold cache": (["fastc", "build", "--level", "V3", "--cc"], True),
}


def bench_fastc(b: Bench, fixture: str, proj_src: Path, edits: list[str], work_root: Path) -> None:
    work = work_root / f"{fixture}-fastc"
    pristine = work_root / f"{fixture}-fastc-pristine"
    for d in (work, pristine):
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(proj_src, d, ignore=shutil.ignore_patterns("build", ".fastc"))
    for tool, (cmd, cold) in FASTC_TOOLS.items():
        sh(["fastc", "build", "--level", "V3", "--cc"], work, b.env)  # warm caches
        for edit in edits:
            b.loop(fixture, "fastc", tool, edit, work, pristine, lambda k, n: fastc_edit(k, work, n), cmd, work, b.env,
                   cold=[work / ".fastc", work / "build", Path(b.env["XDG_CACHE_HOME"]) / "fastc"] if cold else None)


def bench_rust(b: Bench, fixture: str, crate: Path, entry: str, binary: bool, edits: list[str], work_root: Path,
               kani: bool) -> None:
    work = work_root / f"{fixture}-rust"
    pristine = work_root / f"{fixture}-rust-pristine"
    for d in (work, pristine):
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(crate, d, ignore=shutil.ignore_patterns("target", "incr", "bin"))
    src = work / "src" / entry
    tools: dict[str, list[str]] = {
        "cargo check": ["cargo", "check", "--offline", "-q"],
        "cargo build": ["cargo", "build", "--offline", "-q"],
    }
    if binary:
        tools["rustc -C incremental"] = ["rustc", "--edition", "2024", "-C", f"incremental={work / 'incr'}",
                                         str(src), "-o", str(work / "bin")]
    else:
        tools["cargo test (build + run)"] = ["cargo", "test", "--offline", "-q"]
    for tool, cmd in tools.items():
        sh(cmd, work, b.env)
        for edit in edits:
            b.loop(fixture, "rust", tool, edit, work, pristine, lambda k, n: rust_edit(k, src, binary, n), cmd, work, b.env)
    if kani and b.kani_env:
        cmd = ["cargo", "kani"]
        sh(cmd, work, b.kani_env, timeout=1800)
        saved = (b.runs, b.warmups)
        b.runs, b.warmups = b.kani_runs, 1
        for edit in edits:
            b.loop(fixture, "rust", "cargo kani", edit, work, pristine, lambda k, n: rust_edit(k, src, binary, n), cmd, work,
                   b.kani_env)
        b.runs, b.warmups = saved


def track_a_rust(work_root: Path, rattleproof: Path | None) -> Path:
    if rattleproof is None:
        rattleproof = work_root / "rattleproof"
        if not rattleproof.exists():
            subprocess.run(["git", "clone", "-q", RATTLEPROOF_URL, str(rattleproof)], check=True)
            subprocess.run(["git", "-C", str(rattleproof), "checkout", "-q", RATTLEPROOF_COMMIT], check=True)
    src = rattleproof / "benchmarks" / "track-a-same-source"
    crate = work_root / "track-a-rust-src"
    shutil.rmtree(crate, ignore_errors=True)
    (crate / "src").mkdir(parents=True)
    for f in (src / "src").glob("*.rs"):
        shutil.copy(f, crate / "src" / f.name)
    shutil.copy(src / "Cargo.toml", crate / "Cargo.toml")
    return crate


def task_crates(work_root: Path) -> dict[str, tuple[Path, Path]]:
    """Per agent task: (fastC project, Rust crate with hidden tests [+ Kani])."""
    out = {}
    for t in sorted(p.name for p in TASKS.iterdir() if (p / "task.json").exists()):
        fc = work_root / "src-fixtures" / t / "fastc"
        rs = work_root / "src-fixtures" / t / "rust"
        for d in (fc, rs):
            shutil.rmtree(d, ignore_errors=True)
        (fc / "src").mkdir(parents=True)
        (fc / "fastc.toml").write_text(f'[package]\nname = "{t}"\nversion = "0.1.0"\ntype = "binary"\n')
        shutil.copy(TASKS / t / "fastc" / "solution.fc", fc / "src" / "main.fc")
        (rs / "src").mkdir(parents=True)
        (rs / "tests").mkdir()
        (rs / "Cargo.toml").write_text(CARGO_TOML.format(name="solution"))
        lib = (TASKS / t / "rust" / "solution.rs").read_text()
        k = HERE / "kani" / f"{t}.rs"
        if k.exists():
            lib += k.read_text()
        (rs / "src" / "lib.rs").write_text(lib)
        shutil.copy(TASKS / t / "rust" / "hidden.rs", rs / "tests" / "hidden.rs")
        out[t] = (fc, rs)
    return out


def summarize(csv_path: Path) -> str:
    with csv_path.open(newline="") as f:
        rows = [r for r in csv.DictReader(f) if r["phase"] == "measured"]
    keys = []
    for r in rows:
        k = (r["fixture"], r["lang"], r["tool"], r["edit"])
        if k not in keys:
            keys.append(k)
    lines = ["| fixture | lang | tool | edit | runs | failed | median ms | min ms | max ms |",
             "|---|---|---|---|---|---|---|---|---|"]
    for k in keys:
        rs = [r for r in rows if (r["fixture"], r["lang"], r["tool"], r["edit"]) == k]
        ms = [float(r["ms"]) for r in rs]
        bad = sum(1 for r in rs if r["exit"] != "0")
        lines.append(f"| {k[0]} | {k[1]} | {k[2]} | {k[3]} | {len(rs)} | {bad} | {statistics.median(ms):,.0f} | "
                     f"{min(ms):,.0f} | {max(ms):,.0f} |")
    return "\n".join(lines) + "\n"


def versions(env: dict, kani_env: dict | None) -> str:
    def v(cmd, e=env):
        try:
            return subprocess.run(cmd, env=e, capture_output=True, text=True, timeout=120).stdout.strip().splitlines()[0]
        except (OSError, IndexError, subprocess.TimeoutExpired):
            return "unavailable"
    cpu = ""
    try:
        cpu = next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                   if line.startswith("model name"))
    except (OSError, StopIteration):
        pass
    lines = [f"- machine: {cpu}, {os.cpu_count()} hardware threads, {platform.system()} {platform.release()}",
             "- load average at start (1, 5, 15 min): " + ", ".join(f"{x:.1f}" for x in os.getloadavg()),
             f"- fastc: {v(['fastc', '--version'])}; z3: {v(['z3', '--version'])}; cc: {v(['cc', '--version'])}",
             f"- rustc: {v(['rustc', '--version'])}; cargo: {v(['cargo', '--version'])}"]
    if kani_env:
        lines.append(f"- kani: {v(['cargo', 'kani', '--version'], kani_env)}")
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--out", type=Path)
    ap.add_argument("--runs", type=int, default=10)
    ap.add_argument("--warmups", type=int, default=2)
    ap.add_argument("--fastc", type=Path, default=REPO / "target" / "release" / "fastc")
    ap.add_argument("--rattleproof", type=Path, help="a RattleProof checkout (default: clone it)")
    ap.add_argument("--fixtures", nargs="*", help="track-a and/or task ids (default: all)")
    ap.add_argument("--kani-home", type=Path,
                    help="isolated Kani install (CARGO_HOME, RUSTUP_HOME, KANI_HOME under it); no Kani rows without it")
    ap.add_argument("--kani-runs", type=int, default=5)
    ap.add_argument("--summarize", type=Path, help="print the summary of a latency.csv and exit")
    args = ap.parse_args(argv)
    if args.summarize:
        sys.stdout.write(summarize(args.summarize))
        return 0
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    bindir = out / "bin"
    bindir.mkdir(exist_ok=True)
    shutil.copy2(args.fastc, bindir / "fastc")
    env = dict(os.environ, NO_COLOR="1")
    env["PATH"] = os.pathsep.join([str(bindir)] + ([os.environ["Z3_DIR"]] if os.environ.get("Z3_DIR") else [])
                                  + [env.get("PATH", "")])
    # fastC's per-user build cache (~/.cache/fastc) goes here, so the cold
    # rows can clear it and nothing is written to the user's cache.
    env["XDG_CACHE_HOME"] = str(out / "xdg-cache")
    kani_env = None
    if args.kani_home:
        k = args.kani_home.resolve()
        kani_env = dict(env, CARGO_HOME=str(k / "cargo"), RUSTUP_HOME=str(k / "rustup"), KANI_HOME=str(k / "kani"))
        kani_env["PATH"] = os.pathsep.join([str(k / "bin"), str(k / "cargo" / "bin"), env["PATH"]])
    b = Bench(out, args.runs, args.warmups, env, kani_env)
    b.kani_runs = args.kani_runs
    (out / "versions.md").write_text(versions(env, kani_env))
    work = out / "work"
    work.mkdir(exist_ok=True)
    want = set(args.fixtures or [])
    if not want or "track-a" in want:
        crate = track_a_rust(work, args.rattleproof)
        print("track-a", flush=True)
        bench_fastc(b, "track-a", HERE / "track-a" / "fastc", ["const", "body", "fn"], work)
        bench_rust(b, "track-a", crate, "main.rs", True, ["const", "body", "fn"], work, kani=False)
    for t, (fc, rs) in task_crates(work).items():
        if want and t not in want:
            continue
        print(t, flush=True)
        bench_fastc(b, t, fc, ["body", "fn"], work)
        bench_rust(b, t, rs, "lib.rs", False, ["body", "fn"], work, kani=t in KANI_TASKS)
    b.f.close()
    with (out / "versions.md").open("a") as f:
        f.write("- load average at end (1, 5, 15 min): " + ", ".join(f"{x:.1f}" for x in os.getloadavg()) + "\n")
    (out / "summary.md").write_text(summarize(b.csv))
    print(f"results: {b.csv}\nsummary: {out / 'summary.md'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
