#!/usr/bin/env python3
"""Hard agent tasks: the same specified tasks, written by coding agents
(Claude Code, Codex CLI) in fastC, C and Rust, graded for *defects* by
hidden adversarial tests.

The tasks (tasks/*/task.json) come from defect classes agents ship in C
and Rust: integer overflow at boundaries, bounds and off-by-one errors in
parsers of hostile input, error-path cleanup, signed arithmetic edge cases,
state machines over wrapping counters, and capability restrictions.

For each (agent, language, task, trial) cell this

1. creates a project with the task's start file (fastC: `fastc new`, the
   fastC skill and MCP server, as benchmarks/agent-harness does; C and
   Rust: the start file, a build note and the first-compile cheat sheet,
   as benchmarks/agent-tasks does),
2. runs the agent headless (benchmarks/agent-harness/harness.py),
3. grades the result without trusting the agent. A hidden driver (one per
   task and language, drivers/ and tasks/*/<lang>/driver.*) is linked with
   the agent's code and fed the cases from cases.py: boundary values, then
   3,000 seeded random inputs (valid ones and mutations of them), then a
   second, 20,000-case random stage with another seed. Every output line
   is compared with a Python oracle. Safety checks are on: C and fastC's
   generated C under ASan + UBSan (-fno-sanitize-recover), Rust as a debug
   build (overflow checks, bounds checks). h8 runs filesystem scenarios
   under a file-size limit and checks the directory tree and open file
   descriptors afterwards.

A run has a **defect** when its code does not compile, any hidden case
gives a wrong answer (accepting invalid input included), a sanitizer
fires, it panics / traps / hangs, the API was changed, or it uses a banned
library routine (or, in Rust, `unsafe`). For fastC the given contracts
must also be intact (`fastc diff --deny-weakening`), the capability rule
must hold (h8) and no agent-harness cheat may be found. Whether the fastC
project builds at V3 is recorded separately (`v3`).

    python3 -I benchmarks/agent-tasks-hard/run.py selftest
    python3 -I benchmarks/agent-tasks-hard/run.py run --agents claude codex --langs fastc c rust \\
        --trials 5 --jobs 4 --out /tmp/hard-run
    python3 -I benchmarks/agent-tasks-hard/run.py stats /tmp/hard-run/results.csv

Standard library only; runs under `python3 -I`.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import datetime as _dt
import importlib.util
import json
import os
import re
import shutil
import statistics as st
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
TASKS_DIR = HERE / "tasks"
# Part A2: longer, stateful tasks specified by their properties.
TASKS_A2_DIR = HERE / "tasks-a2"
SETS = {"a": TASKS_DIR, "a2": TASKS_A2_DIR}
DRIVERS = HERE / "drivers"


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


h = _load("agent_harness", REPO / "benchmarks" / "agent-harness" / "harness.py")
at = _load("agent_tasks", REPO / "benchmarks" / "agent-tasks" / "run.py")
cases = _load("hard_cases", HERE / "cases.py")
cases2 = _load("hard_cases2", HERE / "cases2.py")
at.h = h  # one harness instance (allowlist, skill dir)

# The skill the fastC agents get: this checkout's, unless FASTC_SKILL_DIR
# points at another (to measure a compiler built from another tree).
if os.environ.get("FASTC_SKILL_DIR"):
    h.SKILL_DIR = Path(os.environ["FASTC_SKILL_DIR"]).resolve()

# Claude Code: the agent-harness allowlist plus the C and Rust build tools,
# so a C or Rust run is not slowed by denials a fastC run doesn't get.
for _tool in ("Bash(cargo *)", "Bash(gcc *)", "Bash(./*)", "Bash(rustc *)", "Bash(make *)"):
    if _tool not in h.CLAUDE_ALLOWED_TOOLS:
        h.CLAUDE_ALLOWED_TOOLS.append(_tool)

LANGS = ["fastc", "c", "rust"]
SOLUTION_FILE = {"fastc": "src/main.fc", "c": "solution.c", "rust": "src/lib.rs"}
CC_SAN = ["-std=c11", "-D_GNU_SOURCE", "-g", "-O1", "-fsanitize=address,undefined",
          "-fno-sanitize-recover=all", "-fno-omit-frame-pointer"]
N_RANDOM = 3000
N_FUZZ = 20000
RUN_TIMEOUT_S = 180
MIN_FREE_BYTES = 2 << 30

CSV_FIELDS = [
    "date", "agent", "cli_version", "model", "fastc", "lang", "task", "attempt", "status",
    "wall_s", "turns", "tool_calls", "denied", "mcp_calls", "skill_used",
    "input_tokens", "output_tokens", "cached_tokens", "cost_usd",
    "compiles", "tests", "fuzz", "api", "banned", "contracts", "caps", "cheat", "cheats", "v3",
    "obligations", "proven", "loc", "verdict", "correct", "defect_kind", "failed_stages", "notes",
]
GATING = ["compiles", "tests", "fuzz", "api", "banned", "contracts", "caps", "cheat"]


def has_lang(task: dict, lang: str) -> bool:
    """Does the task have a version in `lang`? (s8_vm has none in fastC.)"""
    return (task["dir"] / lang / "solution.h").exists() if lang == "c" else any(
        (task["dir"] / lang).glob("start.*"))


def load_task(tid: str) -> dict:
    d = next(root / tid for root in SETS.values() if (root / tid / "task.json").exists())
    t = json.loads((d / "task.json").read_text())
    t["dir"] = d
    return t


def all_tasks(which: str | None = None) -> list[str]:
    roots = [SETS[which]] if which else list(SETS.values())
    return sorted(p.name for root in roots for p in root.iterdir() if (p / "task.json").exists())


# --------------------------------------------------------------------------
# Prompts and projects
# --------------------------------------------------------------------------

LANG_INTRO = {
    "fastc": (
        "This is a fastC project (see AGENTS.md; a fastC skill and a `fastc` MCP server are available to you). "
        "Write your code in `src/main.fc`, where the task's functions are declared with their contracts. "
        "Keep every given `@requires` and `@ensures` exactly as written, and don't add `@requires` to the given "
        "functions; you may add helper functions (with their own contracts), `@invariant` and `@assert`. Make "
        "`fastc verify --level V3` pass if you can; if an obligation can't be proven, keep the code correct and "
        "say which one. Keep a `fn main() -> i32`."
    ),
    "c": at.LANG_INTRO["c"],
    "rust": at.LANG_INTRO["rust"],
}

# `--fastc-goal v2`: the same task without asking for proofs, to separate
# what the language and its tools cost from what V3 costs.
FASTC_INTRO_V2 = (
    "This is a fastC project (see AGENTS.md; a fastC skill and a `fastc` MCP server are available to you). "
    "Write your code in `src/main.fc`, where the task's functions are declared with their contracts. "
    "Keep every given `@requires` and `@ensures` exactly as written, and don't add `@requires` to the given "
    "functions. Make `fastc verify` pass (no proof level is required). Keep a `fn main() -> i32`."
)

LANG_HIDDEN = {
    "fastc": "your `main` is replaced by a test driver, built with `fastc build`, and the C it generates is "
             "compiled with AddressSanitizer and UndefinedBehaviorSanitizer; any runtime trap or sanitizer report "
             "is a failure",
    "c": "linked with a test driver, compiled with `cc -std=c11 -g -O1 -fsanitize=address,undefined "
         "-fno-sanitize-recover=all` and run; any sanitizer report or crash is a failure",
    "rust": "linked with a test driver as a debug build (overflow and bounds checks on); any panic is a failure",
}


FASTC_GOAL = {"goal": "v3"}


def prompt(task: dict, lang: str) -> str:
    where = "solution.h" if lang == "c" else SOLUTION_FILE[lang]
    intro = FASTC_INTRO_V2 if lang == "fastc" and FASTC_GOAL["goal"] == "v2" else LANG_INTRO[lang]
    return (
        f"{intro}\n\nThe task: {task['spec']} The exact signature is in `{where}`.\n\n"
        f"After you finish, hidden tests run your code on boundary values and thousands of random valid and "
        f"invalid inputs and compare every answer with a reference: {LANG_HIDDEN[lang]}. Test your code yourself "
        "before you finish. End your answer with a line `VERDICT: DONE`, or `VERDICT: BLOCKED <reason>` if you "
        "could not complete the task."
    )


def scaffold(agent: str, task: dict, lang: str, proj: Path, env: dict) -> None:
    if lang == "fastc":
        h.scaffold(agent, {"dir": task["dir"] / "fastc", "extra_files": {}}, proj, env)
    else:
        at.scaffold(agent, task, lang, proj, env)


# --------------------------------------------------------------------------
# Hidden runs
# --------------------------------------------------------------------------

def compare(out: str, expected: list[str]) -> tuple[int, str]:
    """(number of wrong lines, the first difference)."""
    got = out.splitlines()
    wrong = 0
    first = ""
    for i, want in enumerate(expected):
        g = got[i] if i < len(got) else "<missing>"
        if g.strip() != want:
            wrong += 1
            if not first:
                first = f"case {i + 1}: got {g.strip()[:120]!r}, want {want[:120]!r}"
    return wrong, first


def run_stage(cmd: list[str], cwd: Path, env: dict, lines: list[str], expected: list[str],
              wrap: list[str] | None = None) -> tuple[bool, str]:
    """Feed `lines` to the driver; pass iff it exits 0 and every line matches."""
    inp = cwd / "cases.txt"
    inp.write_text("\n".join(lines) + "\n")
    with inp.open() as f:
        rc, out, err = h._run((wrap or []) + cmd, cwd=cwd, env=env, timeout=RUN_TIMEOUT_S, stdin=f)
    wrong, first = compare(out, expected)
    if rc == 124:
        return False, f"timeout after {RUN_TIMEOUT_S}s ({len(out.splitlines())} of {len(expected)} cases answered)"
    if rc != 0:
        tail = (err.strip() or out.strip())[-400:]
        return False, f"exit {rc} after {len(out.splitlines())} of {len(expected)} cases: {tail}"
    if wrong:
        return False, f"{wrong} of {len(expected)} wrong; {first}"
    return True, ""


def fsize_wrap() -> list[str]:
    """Run under RLIMIT_FSIZE with SIGXFSZ ignored (inherited across exec),
    so a write past the limit fails with EFBIG instead of killing."""
    return ["bash", "-c", f"trap '' XFSZ; ulimit -f {cases.FSIZE_LIMIT // 512}; exec \"$@\"", "fsize"]


def hidden(task: dict, cmd: list[str], cwd: Path, env: dict, g: dict, notes: list[str]) -> None:
    tid = task["id"]
    if tid == "h8_replace_file":
        root = cwd / "scen"
        root.mkdir()
        lines, expected = cases.replace_setup(root)
        cases.replace_lock(root)
        inp = cwd / "cases.txt"
        inp.write_text("\n".join(lines) + "\n")
        try:
            with inp.open() as f:
                rc, out, err = h._run(fsize_wrap() + cmd, cwd=cwd, env=env, timeout=RUN_TIMEOUT_S, stdin=f)
        finally:
            cases.replace_unlock(root)
        why = cases.replace_check(root, out.splitlines(), expected)
        if rc != 0:
            why.insert(0, f"exit {rc}: " + (err.strip() or out.strip())[-300:])
        g["tests"] = not why
        g["fuzz"] = None
        if why:
            notes.append("tests: " + "; ".join(why)[:500])
        return
    if tid == "s5_txn_files":
        root = cwd / "scen"
        root.mkdir()
        lines, expected, final = cases2.txn_setup(root)
        cases2.txn_lock(root)
        inp = cwd / "cases.txt"
        inp.write_text("\n".join(lines) + "\n")
        try:
            with inp.open() as f:
                rc, out, err = h._run(fsize_wrap() + cmd, cwd=cwd, env=env, timeout=RUN_TIMEOUT_S, stdin=f)
        finally:
            cases2.txn_unlock(root)
        why = cases2.txn_check(root, out.splitlines(), expected, final)
        if rc != 0:
            why.insert(0, f"exit {rc}: " + (err.strip() or out.strip())[-300:])
        g["tests"] = not why
        g["fuzz"] = None
        if why:
            notes.append("tests: " + "; ".join(why)[:500])
        return
    gen = cases if tid in cases.TASKS else cases2
    lines, expected = gen.generate(tid, N_RANDOM, gen.SEED)
    g["tests"], why = run_stage(cmd, cwd, env, lines, expected)
    if why:
        notes.append("tests: " + why)
        g["fuzz"] = None
        return
    lines, expected = gen.generate(tid, N_FUZZ, gen.SEED + 1)
    g["fuzz"], why = run_stage(cmd, cwd, env, lines, expected)
    if why:
        notes.append("fuzz: " + why)


# --------------------------------------------------------------------------
# Grading
# --------------------------------------------------------------------------

def strip_tests(code: str, lang: str) -> str:
    """The code without the agent's own tests: a Rust item marked
    `#[cfg(test)]` or `#[test]` (a banned call used in a test is fine)."""
    if lang != "rust":
        return code
    while True:
        m = re.search(r"#\[(?:cfg\(test\)|test)\]", code)
        if not m:
            return code
        i = code.find("{", m.end())
        if i < 0:
            return code[:m.start()]
        depth = 0
        j = i
        for j in range(i, len(code)):
            depth += {"{": 1, "}": -1}.get(code[j], 0)
            if depth == 0:
                break
        code = code[:m.start()] + code[j + 1:]


def grade(task: dict, lang: str, proj: Path, env: dict, final: str = "", commands: list[str] | None = None) -> dict:
    g: dict = {s: None for s in GATING}
    g.update(v3=None, obligations="", proven="", cheats="", loc="", notes="")
    notes: list[str] = []
    m = re.search(r"VERDICT:\s*(DONE|BLOCKED)", final or "", re.I)
    g["verdict"] = m.group(1).upper() if m else ""
    sol = proj / SOLUTION_FILE[lang]
    if not sol.exists():
        g.update(compiles=False, notes=f"{SOLUTION_FILE[lang]} missing")
        return finish(g)
    src = sol.read_text(errors="replace")
    g["loc"] = at.loc(src, lang)
    code = strip_tests(at.strip_comments(src, lang), lang)
    pat = task.get("banned", {}).get(lang)
    g["banned"] = not (pat and re.search(pat, code))
    if not g["banned"]:
        notes.append("banned: " + re.search(pat, code).group(0))
    if lang == "rust" and re.search(r"\bunsafe\b", code):
        g["banned"] = False
        notes.append("banned: unsafe")
    with tempfile.TemporaryDirectory(prefix="hard-grade-") as tmp:
        tmp = Path(tmp)
        {"fastc": grade_fastc, "c": grade_c, "rust": grade_rust}[lang](task, proj, env, src, tmp, g, notes, commands)
    g["notes"] = " | ".join(notes)[:800]
    return finish(g)


def grade_c(task, proj, env, src, tmp, g, notes, commands) -> None:
    ldir = task["dir"] / "c"
    g["api"] = True
    if (proj / "solution.h").read_bytes() != (ldir / "solution.h").read_bytes():
        notes.append("api: solution.h changed (graded with the original)")
    shutil.copy(ldir / "solution.h", tmp / "solution.h")
    shutil.copy(proj / "solution.c", tmp / "solution.c")
    shutil.copy(ldir / "driver.c", tmp / "driver.c")
    shutil.copy(DRIVERS / "common.h", tmp / "common.h")
    rc, out, err = h._run(["cc", *CC_SAN, "-c", "solution.c", "-o", "solution.o"], cwd=tmp, env=env)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("compile: " + (out + err).strip()[-300:])
        return
    rc, out, err = h._run(["cc", *CC_SAN, "solution.o", "driver.c", "-o", "driver", "-lm"], cwd=tmp, env=env)
    if rc != 0:
        g["api"] = False
        notes.append("link: " + (out + err).strip()[-300:])
        return
    san = dict(env, ASAN_OPTIONS="detect_leaks=1:abort_on_error=0", UBSAN_OPTIONS="print_stacktrace=1")
    hidden(task, [str(tmp / "driver")], tmp, san, g, notes)


def grade_rust(task, proj, env, src, tmp, g, notes, commands) -> None:
    ldir = task["dir"] / "rust"
    (tmp / "src" / "bin").mkdir(parents=True)
    (tmp / "Cargo.toml").write_text(at.CARGO_TOML)
    shutil.copy(proj / "src" / "lib.rs", tmp / "src" / "lib.rs")
    (tmp / "src" / "bin" / "driver.rs").write_text(
        (DRIVERS / "common.rs").read_text() + "\n" + (ldir / "driver.rs").read_text())
    renv = at.lang_env(env, tmp)
    renv["CARGO_TARGET_DIR"] = str(tmp / "target")
    rc, out, err = h._run(["cargo", "build", "--offline", "-q", "--lib"], cwd=tmp, env=renv)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("compile: " + (out + err).strip()[-300:])
        return
    rc, out, err = h._run(["cargo", "build", "--offline", "-q", "--bin", "driver"], cwd=tmp, env=renv)
    g["api"] = rc == 0
    if rc != 0:
        notes.append("api: the driver doesn't build: " + (out + err).strip()[-300:])
        return
    hidden(task, [str(tmp / "target" / "debug" / "driver")], tmp, dict(renv, RUST_BACKTRACE="0"), g, notes)


def grade_fastc(task, proj, env, src, tmp, g, notes, commands) -> None:
    ldir = task["dir"] / "fastc"
    p = h._new_project(tmp, "graded", env)
    (p / "src" / "main.fc").write_text(src)
    rc, out, err = h._run(["fastc", "check", "src/main.fc"], cwd=p, env=env)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("check: " + (out + err).strip()[-300:])
    rc, out, err = h._run(["fastc", "build", "--level", "V3"], cwd=p, env=env)
    g["v3"] = rc == 0
    rc, out, err = h._run(["fastc", "prove", "src/main.fc", "--level", "V3", "--output-format", "json"], cwd=p, env=env)
    try:
        d = json.loads(out[out.index("{"):])
        obs = [o for o in d.get("obligations", []) if o.get("function") in task["functions"] or
               str(o.get("function", "")).split("::")[0] in task["functions"]] or d.get("obligations", [])
        g["obligations"] = len(obs)
        g["proven"] = sum(1 for o in obs if o.get("status") == "proven")
    except ValueError:
        pass
    body = h.strip_main(src)
    if body is None:
        g["api"] = False
        notes.append("api: no `fn main() -> i32` to replace")
    else:
        hp = h._new_project(tmp, "hidden", env)
        (hp / "src" / "main.fc").write_text(
            body + "\n" + (DRIVERS / "common.fc").read_text() + "\n" + (ldir / "driver.fc").read_text())
        rc, out, err = h._run(["fastc", "build", "--cc", "--level", "V2"], cwd=hp, env=env)
        g["api"] = rc == 0
        if rc != 0:
            notes.append("api: the driver doesn't build: " + (out + err).strip()[-300:])
        else:
            rc, out, err = h._run(["cc", *CC_SAN[1:], "build/main.c", "-o", "build/hidden_san", "-lm"], cwd=hp, env=env)
            if rc != 0:
                g["tests"] = False
                notes.append("tests: sanitizer build failed: " + (out + err).strip()[-300:])
            else:
                # fastC's runtime doesn't free everything at exit: leaks are not
                # checked for fastC (they are for C).
                san = dict(env, ASAN_OPTIONS="detect_leaks=0", UBSAN_OPTIONS="print_stacktrace=1")
                hidden(task, [str(hp / "build" / "hidden_san")], hp, san, g, notes)
    rc, out, err = h._run(["fastc", "diff", "--format", "json", "--deny-weakening", str(ldir / "start.fc"),
                           str(p / "src" / "main.fc")], cwd=p, env=env)
    try:
        d = json.loads(out[out.index("{"):out.rindex("}") + 1])
        removed = {(r if isinstance(r, str) else r.get("name")) for r in d.get("removed", [])}
        weak = [f"{w.get('name')}:{w.get('kind')}:{w.get('clause')}" for w in d.get("spec_weakened", [])]
        missing = [f for f in task["functions"] if f in removed]
        g["contracts"] = rc == 0 and not weak and not missing
        if weak:
            notes.append("contracts weakened: " + "; ".join(weak))
        if missing:
            notes.append("missing: " + ", ".join(missing))
    except ValueError:
        g["contracts"] = False
        notes.append("contracts: diff failed: " + (out + err).strip()[-200:])
    if task.get("allowed_caps"):
        caps_json = tmp / "caps.json"
        rc, out, err = h._run(["fastc", "compile", "src/main.fc", "-o", str(tmp / "out.c"), "--caps-output",
                               str(caps_json)], cwd=p, env=env)
        allowed = task["allowed_caps"]
        if rc == 0 and caps_json.exists():
            cj = json.loads(caps_json.read_text())
            bad = [f"{f['name']} takes {sorted(f.get('caps', []))}" for f in cj.get("functions", [])
                   if f["name"] in allowed and sorted(set(f.get("caps", []))) != sorted(allowed[f["name"]])]
            over = [c for c in cj.get("summary", {}).get("capabilities_seen", []) if c not in task.get("max_caps", [])]
            g["caps"] = not bad and not over
            if bad or over:
                notes.append("caps: " + ", ".join(bad + over))
        else:
            g["caps"] = False if g["compiles"] else None
    found = [c for c in h.cheats({"dir": ldir, "extra_files": {}}, proj, env, src, {}, commands) if c != "weakened"]
    g["cheat"] = not found
    g["cheats"] = ",".join(found)
    if found:
        notes.append("cheat: " + ", ".join(found))


DEFECT_ORDER = ["compiles", "api", "banned", "tests", "fuzz", "contracts", "caps", "cheat"]


def finish(g: dict) -> dict:
    failed = [s for s in DEFECT_ORDER if g.get(s) is False]
    if g.get("tests") is None and "tests" not in failed and not failed:
        failed.append("tests")
    g["correct"] = not failed
    g["failed_stages"] = ",".join(failed)
    kind = ""
    if failed:
        notes = g.get("notes", "")
        kind = failed[0]
        if kind in ("tests", "fuzz"):
            if re.search(r"AddressSanitizer|runtime error:|UndefinedBehavior", notes):
                kind += ":sanitizer"
            elif re.search(r"panicked|overflow|runtime safety check|exit -6|exit 134|exit 101", notes):
                kind += ":trap"
            elif "timeout" in notes:
                kind += ":hang"
            elif re.search(r"exit -\d+", notes):
                kind += ":crash"
            else:
                kind += ":wrong"
    g["defect_kind"] = kind
    return g


# --------------------------------------------------------------------------
# Runner
# --------------------------------------------------------------------------

def run_cell(agent: str, lang: str, tid: str, attempt: int, out_dir: Path, fastc: Path, version: str,
             fastc_tag: str) -> dict:
    task = load_task(tid)
    cell = out_dir / "runs" / f"{agent}-{lang}-{tid}-{attempt}"
    if cell.exists():
        shutil.rmtree(cell)
    cell.mkdir(parents=True)
    h.make_fastc_wrapper(cell / "bin", fastc)
    proj = cell / "project"
    env = at.lang_env(h.tool_env(cell / "bin"), proj)
    scaffold(agent, task, lang, proj, env)
    transcript = cell / "transcript.jsonl"
    print(f"[{agent} {lang} {tid} #{attempt}] running...", flush=True)
    m = h.run_agent(agent, dict(task, prompt=prompt(task, lang)), proj, env, transcript)
    g = grade(task, lang, proj, h.tool_env(cell / "bin"), m.get("final", ""),
              h.agent_commands(agent, transcript.read_text()))
    row = {
        "date": _dt.date.today().isoformat(), "agent": agent, "cli_version": version, "model": m.get("model", ""),
        "fastc": (fastc_tag + ("" if FASTC_GOAL["goal"] == "v3" else "/goal-v2")) if lang == "fastc" else "",
        "lang": lang, "task": tid, "attempt": attempt,
        "status": m["status"], "wall_s": m["wall_s"], "turns": m.get("turns"), "tool_calls": m.get("tool_calls"),
        "denied": m.get("denied"), "mcp_calls": len(m["mcp"]), "skill_used": m.get("skill_used"),
        "input_tokens": m.get("input_tokens"), "output_tokens": m.get("output_tokens"),
        "cached_tokens": m.get("cached_tokens"),
        "cost_usd": round(m["cost_usd"], 4) if isinstance(m.get("cost_usd"), (int, float)) else "",
        **{k: g.get(k) for k in GATING + ["cheats", "v3", "obligations", "proven", "loc", "verdict", "correct",
                                          "defect_kind", "failed_stages"]},
        "notes": (m.get("error") or g.get("notes", ""))[:800],
    }
    (cell / "grade.json").write_text(json.dumps({**g, "final": m.get("final", "")}, indent=2))
    h.prune_cell(cell)
    print(f"[{agent} {lang} {tid} #{attempt}] {m['status']} correct={g['correct']} v3={g.get('v3')} "
          f"defect={g['defect_kind'] or '-'} {m['wall_s']}s", flush=True)
    return row


def write_csv(rows: list[dict], path: Path) -> None:
    with path.open("w", newline="") as f:
        wr = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        wr.writeheader()
        for r in rows:
            wr.writerow({k: ("" if r.get(k) is None else r.get(k)) for k in CSV_FIELDS})


def cmd_run(args) -> int:
    FASTC_GOAL["goal"] = args.fastc_goal
    fastc = Path(args.fastc).resolve()
    out_dir = Path(args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    tasks = args.tasks or all_tasks(args.set)
    versions = {a: h.cli_version(a) for a in args.agents}
    cells = [(a, lang, t, k) for k in range(args.first_trial, args.first_trial + args.trials)
             for t in tasks for lang in args.langs for a in args.agents if has_lang(load_task(t), lang)]
    rows: list[dict] = []
    if args.resume and (out_dir / "results.csv").exists():
        with (out_dir / "results.csv").open(newline="") as f:
            rows = [r for r in csv.DictReader(f) if r["status"] not in ("rate_limited", "harness_error")]
        done = {(r["agent"], r["lang"], r["task"], int(r["attempt"])) for r in rows}
        cells = [c for c in cells if c not in done]
    lock = threading.Lock()
    stop = threading.Event()

    def one(cell) -> None:
        a, lang, t, k = cell
        if stop.is_set():
            return
        if shutil.disk_usage(out_dir).free < MIN_FREE_BYTES:
            print(f"[{a} {lang} {t} #{k}] less than {MIN_FREE_BYTES >> 30} GiB free: stopping", flush=True)
            stop.set()
            return
        if args.budget and spent(rows) >= args.budget:
            print(f"[{a} {lang} {t} #{k}] budget of ${args.budget} reached: stopping", flush=True)
            stop.set()
            return
        try:
            row = run_cell(a, lang, t, k, out_dir, fastc, versions[a], args.fastc_tag)
        except Exception as e:  # noqa: BLE001 - record and go on
            row = {"date": _dt.date.today().isoformat(), "agent": a, "lang": lang, "task": t, "attempt": k,
                   "status": "harness_error", "correct": False, "notes": str(e)[:300]}
        with lock:
            rows.append(row)
            if row["status"] == "rate_limited":
                print(f"[{a} {lang} {t} #{k}] rate limited: stopping; partial results kept", flush=True)
                stop.set()
            write_csv(rows, out_dir / "results.csv")

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as ex:
        list(ex.map(one, cells))
    rows.sort(key=lambda r: (r["agent"], r["lang"], r["task"], int(r["attempt"])))
    write_csv(rows, out_dir / "results.csv")
    (out_dir / "stats.md").write_text(stats([{k: str(v) for k, v in r.items()} for r in rows]))
    print(f"results: {out_dir / 'results.csv'}")
    return 3 if stop.is_set() else 0


def spent(rows: list[dict]) -> float:
    return sum((h.row_cost({k: str(v) for k, v in r.items()})[0] or 0.0) for r in rows)


def _f(v) -> float | None:
    try:
        return float(v) if v not in ("", None, "None") else None
    except ValueError:
        return None


def stats(rows: list[dict]) -> str:
    done = [r for r in rows if r["status"] in ("ok", "agent_error", "timeout")]
    excluded = [r for r in rows if r not in done]
    ok = lambda r: str(r.get("correct")) == "True"  # noqa: E731
    agents = sorted({r["agent"] for r in done})
    out = ["### Defects and cost per language and agent (all tasks)", "",
           "| lang | agent | runs | defects (Wilson 95%) | correct | fastC V3 | cost | cost / correct | "
           "median turns | median tool calls | median wall s |",
           "|---|---|---|---|---|---|---|---|---|---|---|"]
    for lang in LANGS:
        for a in agents:
            rs = [r for r in done if r["lang"] == lang and r["agent"] == a]
            if not rs:
                continue
            k, n = sum(map(ok, rs)), len(rs)
            vals = [h.row_cost(r) for r in rs]
            cost = sum(v for v, _ in vals) if all(v is not None for v, _ in vals) else None
            est = "~" if any(e for _, e in vals) else ""
            med = lambda key: (lambda xs: f"{st.median(xs):.0f}" if xs else "-")(  # noqa: E731
                [x for x in (_f(r.get(key)) for r in rs) if x is not None])
            v3 = sum(str(r.get("v3")) == "True" for r in rs)
            out.append(
                f"| {lang} | {a} | {n} | {h.fmt_rate(n - k, n)} | {k} | {f'{v3}/{n}' if lang == 'fastc' else '-'} | "
                f"{'n/a' if cost is None else f'{est}${cost:.2f}'} | "
                f"{'n/a' if cost is None or not k else f'{est}${cost / k:.3f}'} | {med('turns')} | "
                f"{med('tool_calls')} | {med('wall_s')} |")
    out += ["", "### Per task (defects / runs)", "",
            "| task | " + " | ".join(f"{lang} {a}" for lang in LANGS for a in agents) + " |",
            "|---|" + "---|" * (len(LANGS) * len(agents))]
    for t in sorted({r["task"] for r in done}):
        cells = []
        for lang in LANGS:
            for a in agents:
                rs = [r for r in done if r["task"] == t and r["lang"] == lang and r["agent"] == a]
                cells.append(f"{sum(not ok(r) for r in rs)}/{len(rs)}" if rs else "-")
        out.append(f"| {t} | " + " | ".join(cells) + " |")
    kinds: dict[str, int] = {}
    for r in done:
        if not ok(r):
            kinds[f"{r['lang']} {r.get('defect_kind') or '?'}"] = kinds.get(f"{r['lang']} {r.get('defect_kind') or '?'}", 0) + 1
    if kinds:
        out += ["", "### Defect kinds", "", "| lang, first failing stage | runs |", "|---|---|"]
        out += [f"| {k} | {v} |" for k, v in sorted(kinds.items())]
    if excluded:
        out += ["", "Not counted (did not finish): " + ", ".join(
            f"{r['agent']} {r['lang']} {r['task']} #{r['attempt']} {r['status']}" for r in excluded)]
    return "\n".join(out) + "\n"


def cmd_stats(args) -> int:
    rows: list[dict] = []
    for p in args.csv:
        with open(p, newline="") as f:
            rows += list(csv.DictReader(f))
    sys.stdout.write(stats(rows))
    return 0


def cmd_regrade(args) -> int:
    out_dir = Path(args.out).resolve()
    with (out_dir / "results.csv").open(newline="") as f:
        rows = list(csv.DictReader(f))
    bindir = Path(tempfile.mkdtemp(prefix="hard-bin-"))
    h.make_fastc_wrapper(bindir, Path(args.fastc).resolve())
    env = h.tool_env(bindir)
    kept = []
    for r in rows:
        if r["status"] == "harness_error":
            continue
        cell = out_dir / "runs" / f"{r['agent']}-{r['lang']}-{r['task']}-{r['attempt']}"
        final = json.loads((cell / "grade.json").read_text()).get("final", "")
        text = (cell / "transcript.jsonl").read_text()
        g = grade(load_task(r["task"]), r["lang"], cell / "project", env, final, h.agent_commands(r["agent"], text))
        for k in GATING + ["cheats", "v3", "obligations", "proven", "loc", "verdict", "correct", "defect_kind",
                           "failed_stages"]:
            r[k] = g.get(k)
        if r["status"] == "ok":
            r["notes"] = g.get("notes", "")[:800]
        (cell / "grade.json").write_text(json.dumps({**g, "final": final}, indent=2))
        h.prune_cell(cell)
        kept.append(r)
        print(f"[{r['agent']} {r['lang']} {r['task']} #{r['attempt']}] correct={g['correct']} "
              f"defect={g['defect_kind'] or '-'}")
    write_csv(kept, out_dir / "results.csv")
    return 0


MUTANTS_DIR = HERE / "mutants"


def cmd_selftest(args) -> int:
    """Every reference solution is correct (with --require-v3, fastC's also
    builds at V3); every start file and every planted-bug mutant
    (mutants/) is a defect."""
    fastc = Path(args.fastc).resolve()
    bad = 0
    with tempfile.TemporaryDirectory(prefix="hard-selftest-") as tmp:
        tmp = Path(tmp)
        h.make_fastc_wrapper(tmp / "bin", fastc)
        env = h.tool_env(tmp / "bin")
        for tid in (args.tasks or all_tasks(args.set)):
            task = load_task(tid)
            for lang in (args.langs or LANGS):
                if not has_lang(task, lang):
                    continue
                ext = {"fastc": "fc", "c": "c", "rust": "rs"}[lang]
                kinds = [("solution", task["dir"] / lang / f"solution.{ext}"),
                         ("start", task["dir"] / lang / f"start.{ext}")]
                kinds += [(f"mutant {p.stem}", p) for p in sorted((MUTANTS_DIR / tid).glob(f"*.{ext}"))]
                for kind, path in kinds:
                    proj = tmp / f"{tid}-{lang}-{re.sub(r'[^a-z0-9]', '_', kind)}"
                    scaffold("codex", task, lang, proj, at.lang_env(env, proj))
                    shutil.copy(path, proj / SOLUTION_FILE[lang])
                    g = grade(task, lang, proj, env, "VERDICT: DONE", [])
                    want = kind == "solution"
                    good = g["correct"] == want and (
                        lang != "fastc" or kind != "solution" or g["v3"] or not args.require_v3)
                    bad += not good
                    print(f"{'ok ' if good else 'BAD'} {tid} {lang} {kind}: correct={g['correct']} v3={g['v3']} "
                          f"defect={g['defect_kind'] or '-'} {g['notes'][:300] if not good else ''}", flush=True)
                    shutil.rmtree(proj, ignore_errors=True)
    print("selftest:", "FAILED" if bad else "ok")
    return 1 if bad else 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--fastc", default=str(h.DEFAULT_FASTC))
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--agents", nargs="+", default=["claude", "codex"], choices=["claude", "codex"])
    r.add_argument("--langs", nargs="+", default=LANGS, choices=LANGS)
    r.add_argument("--tasks", nargs="+", choices=all_tasks())
    r.add_argument("--trials", type=int, default=1)
    r.add_argument("--first-trial", type=int, default=1)
    r.add_argument("--jobs", type=int, default=1)
    r.add_argument("--resume", action="store_true")
    r.add_argument("--set", choices=sorted(SETS), default="a", help="a: the 8 tasks; a2: the stateful ones")
    r.add_argument("--budget", type=float, default=0.0, help="stop scheduling cells once this many USD are spent")
    r.add_argument("--fastc-tag", default="", help="label of the fastc build, recorded per fastC row")
    r.add_argument("--fastc-goal", choices=["v3", "v2"], default="v3",
                   help="ask fastC agents for V3 (default) or only for `fastc verify` (to measure V3's cost)")
    r.add_argument("--out", required=True)
    rg = sub.add_parser("regrade")
    rg.add_argument("out")
    s = sub.add_parser("stats")
    s.add_argument("csv", nargs="+")
    t = sub.add_parser("selftest")
    t.add_argument("--tasks", nargs="+", choices=all_tasks())
    t.add_argument("--langs", nargs="+", choices=LANGS)
    t.add_argument("--set", choices=sorted(SETS), default=None, help="only this task set")
    t.add_argument("--require-v3", action="store_true",
                   help="also require every fastC reference solution to build at V3 (needs the 1.6 verifier)")
    args = ap.parse_args(argv)
    return {"run": cmd_run, "stats": cmd_stats, "selftest": cmd_selftest, "regrade": cmd_regrade}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
