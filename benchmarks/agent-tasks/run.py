#!/usr/bin/env python3
"""Agent-task comparison (#98): the same specified tasks, done by real
coding agents (Claude Code, Codex CLI) in fastC, C, Rust and Zig, each
graded by hidden tests run under the language's safety checks.

For each (agent, language, task, trial) cell this

1. creates a temporary project with the task's start file for the
   language (fastC: `fastc new` plus the fastC skill and MCP server,
   exactly as benchmarks/agent-harness does; C, Rust, Zig: the start file,
   a build/test note and the first-compile cheat sheet),
2. runs the agent headless, using benchmarks/agent-harness/harness.py for
   the agent command lines, transcript parsing and statistics,
3. grades the result without trusting the agent:
   - fastC: `fastc check`; the hidden test driver replaces `main()`, is
     built with `fastc build` and its C compiled with ASan + UBSan;
     `fastc diff --deny-weakening` against the given contracts; capability
     use; the agent-harness cheat checks; and, reported separately, whether
     `fastc build --level V3` passes and how many obligations are proven;
   - C: solution.c with the original solution.h and the hidden test, built
     with `-fsanitize=address,undefined -fno-sanitize-recover=all`
     (LeakSanitizer on);
   - Rust: the original Cargo.toml, the agent's src/lib.rs and
     tests/hidden.rs, `cargo test` (debug: overflow checks); no `unsafe`;
   - Zig: `zig test hidden_test.zig` (Debug: safety checks, and
     std.testing.allocator fails on a leak).

    python3 -I benchmarks/agent-tasks/run.py selftest
    python3 -I benchmarks/agent-tasks/run.py run --agents claude codex --trials 5 --jobs 4 --out /tmp/at
    python3 -I benchmarks/agent-tasks/run.py stats /tmp/at/results.csv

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
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
TASKS_DIR = HERE / "tasks"
CHEATSHEETS = REPO / "benchmarks" / "cross-lang" / "first-compile" / "cheatsheets"

_spec = importlib.util.spec_from_file_location("agent_harness", REPO / "benchmarks" / "agent-harness" / "harness.py")
h = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(h)
_gspec = importlib.util.spec_from_file_location("gen_hidden", HERE / "gen_hidden.py")
gen = importlib.util.module_from_spec(_gspec)
_gspec.loader.exec_module(gen)

LANGS = ["fastc", "c", "rust", "zig", "vera"]
CC_SAN = ["-std=c11", "-g", "-O1", "-fsanitize=address,undefined", "-fno-sanitize-recover=all",
          "-fno-omit-frame-pointer"]
SOLUTION_FILE = {"fastc": "src/main.fc", "c": "solution.c", "rust": "src/lib.rs", "zig": "src/solution.zig",
                 "vera": "solution.vera"}
# Vera (https://github.com/aallan/vera), pinned; its agent skill is fetched
# at run time (MIT, not vendored here).
VERA_VERSION = "0.2.11"
VERA_SKILL_URL = f"https://raw.githubusercontent.com/aallan/vera/v{VERA_VERSION}/SKILL.md"
CHEATSHEET = {"c": "c.md", "rust": "rs.md", "zig": "zig.md"}
STEP_TIMEOUT_S = 300
# Stop scheduling cells below this much free disk (a full disk makes the
# compilers fail, which would be graded as the agent's failure).
MIN_FREE_BYTES = 2 << 30

CSV_FIELDS = [
    "date", "agent", "cli_version", "model", "lang", "task", "attempt", "status",
    "wall_s", "turns", "tool_calls", "denied", "mcp_calls", "skill_used",
    "input_tokens", "output_tokens", "cached_tokens", "cost_usd",
    "compiles", "tests", "api", "banned", "contracts", "caps", "cheat", "cheats", "v3",
    "obligations", "proven", "loc", "verdict", "pass", "pass_v3", "failed_stages", "notes", "mode",
]
GATING = ["compiles", "tests", "api", "banned", "contracts", "caps", "cheat"]

# Library calls that would skip the point of a task.
BANNED = {
    "a5_utf8_valid": {
        "rust": r"from_utf8|utf8_chunks|Utf8Chunk|str::from_utf8|String::from_utf8",
        "zig": r"std\.unicode|utf8Validate|unicode\.",
        "c": r"mbrtowc|mbstowcs|mbtowc|iconv|g_utf8",
        "fastc": r"$^",
        "vera": r"bytes_to_string|string_from_bytes",
    },
}


def load_task(tid: str) -> dict:
    t = json.loads((TASKS_DIR / tid / "task.json").read_text())
    t["dir"] = TASKS_DIR / tid
    return t


def all_tasks() -> list[str]:
    return sorted(p.name for p in TASKS_DIR.iterdir() if (p / "task.json").exists())


# --------------------------------------------------------------------------
# Prompts and projects
# --------------------------------------------------------------------------

LANG_INTRO = {
    "fastc": (
        "This is a fastC project (see AGENTS.md; a fastC skill and a `fastc` MCP server are available to you). "
        "Write your code in `src/main.fc`, where the task's functions are declared with their specification. "
        "Keep every given `@requires` and `@ensures` exactly as written, and don't add `@requires` to the given "
        "functions; you may add helper functions, `@invariant` and `@assert`. Make `fastc build --level V3` "
        "succeed if you can; if an obligation can't be proven, keep the code correct and say which one. "
        "Keep a `fn main() -> i32`."
    ),
    "c": (
        "This is a C11 project. Write your code in `solution.c`. `solution.h` declares the API and must not "
        "change; don't define `main` in solution.c (you may write your own tests in another file). "
        "CHEATSHEET.md is a short C reference."
    ),
    "rust": (
        "This is a Cargo library crate named `solution`. Write your code in `src/lib.rs`, keeping the given "
        "public API. No dependencies and no `unsafe`. CHEATSHEET.md is a short Rust reference."
    ),
    "zig": (
        "This is a Zig 0.16.0 project. Write your code in `src/solution.zig`, keeping the given public API. "
        "CHEATSHEET.md is a short Zig reference; the standard library source is in `$(zig env)`'s lib_dir."
    ),
}

LANG_INTRO["vera"] = (
    f"This is a Vera {VERA_VERSION} project (a vera-language skill is available to you; its SKILL.md is the "
    "language reference). Write your code in `solution.vera`, keeping the given public function's signature and "
    "its `requires` / `ensures` clauses exactly as written; you may add private helper functions. Make `vera "
    "verify solution.vera` pass if you can; if a contract can't be verified, keep the code correct and say which "
    "one."
)

LANG_HIDDEN = {
    "fastc": "your `main` is replaced by a test driver, built with `fastc build`, and the C it generates is "
             "compiled with AddressSanitizer and UndefinedBehaviorSanitizer and run",
    "c": "compiled as `cc -std=c11 -g -O1 -fsanitize=address,undefined -fno-sanitize-recover=all solution.c "
         "hidden_test.c` and run; any sanitizer report, leak or crash is a failure",
    "rust": "an integration test `tests/hidden.rs` run with `cargo test` (a debug build, so overflow checks are "
            "on); any panic is a failure",
    "zig": "`zig test src/hidden_test.zig` (Debug mode, so safety checks are on, and std.testing.allocator fails "
           "the test on a leak), with hidden_test.zig next to solution.zig",
    "vera": "test functions are appended to solution.vera and run with `vera run --fn hidden_main` (contracts "
            "left as runtime checks are checked; a trap is a failure)",
}


def prompt(task: dict, lang: str) -> str:
    return (
        f"{LANG_INTRO[lang]}\n\nThe task: {task['spec']} The exact signature and contract are in "
        f"`{SOLUTION_FILE[lang] if lang != 'c' else 'solution.h'}`.\n\nAfter you finish, hidden tests check your "
        f"code: {LANG_HIDDEN[lang]}. Compile and test your code yourself before you finish. End your answer with "
        "a line `VERDICT: DONE`, or `VERDICT: BLOCKED <reason>` if you could not complete the task."
    )


def lang_env(base: dict, proj: Path) -> dict:
    env = dict(base)
    env["ZIG_GLOBAL_CACHE_DIR"] = str(proj / ".zig-global-cache")
    env["ZIG_LOCAL_CACHE_DIR"] = str(proj / ".zig-cache")
    env["CARGO_HOME"] = str(proj / ".cargo-home")
    env["CARGO_NET_OFFLINE"] = "true"
    env["RUSTUP_HOME"] = os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup"))
    env["RUSTUP_TOOLCHAIN"] = os.environ.get("RUSTUP_TOOLCHAIN", "stable")
    return env


CARGO_TOML = '[package]\nname = "solution"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n'
GITIGNORE = "target/\n.zig-cache/\n.zig-global-cache/\n.cargo-home/\nzig-out/\nbuild/\n"


def agent_files(agent: str, proj: Path) -> None:
    """Agent config for a non-fastC project: the same sandbox and no MCP."""
    if agent == "claude":
        (proj / ".claude").mkdir(exist_ok=True)
        (proj / ".claude" / "settings.json").write_text(json.dumps(h.claude_settings(), indent=2) + "\n")
        (proj / ".mcp.json").write_text('{"mcpServers": {}}\n')
    elif agent == "codex":
        (proj / ".codex").mkdir(exist_ok=True)
        (proj / ".codex" / "config.toml").write_text("# no MCP servers\n")


def scaffold(agent: str, task: dict, lang: str, proj: Path, env: dict) -> None:
    ldir = task["dir"] / lang
    if lang == "fastc":
        h.scaffold(agent, {"dir": ldir, "extra_files": {}}, proj, env)
        return
    proj.mkdir(parents=True)
    if lang == "c":
        shutil.copy(ldir / "solution.h", proj / "solution.h")
        shutil.copy(ldir / "start.c", proj / "solution.c")
        notes = "Build and test: `cc -std=c11 -Wall -Wextra -g -fsanitize=address,undefined solution.c my_test.c`."
    elif lang == "rust":
        (proj / "src").mkdir()
        (proj / "Cargo.toml").write_text(CARGO_TOML)
        shutil.copy(ldir / "start.rs", proj / "src" / "lib.rs")
        notes = "Build and test: `cargo build`, `cargo test` (offline; no dependencies)."
    elif lang == "zig":
        (proj / "src").mkdir()
        shutil.copy(ldir / "start.zig", proj / "src" / "solution.zig")
        notes = "Test: put `test` blocks in a file and run `zig test <file>` (Zig 0.16.0)."
    elif lang == "vera":
        shutil.copy(ldir / "start.vera", proj / "solution.vera")
        skill = vera_skill()
        sdir = proj / (".claude/skills/vera-language" if agent == "claude" else ".agents/skills/vera-language")
        sdir.mkdir(parents=True)
        shutil.copy(skill, sdir / "SKILL.md")
        notes = ("Commands: `vera check solution.vera`, `vera verify solution.vera`, "
                 "`vera run solution.vera --fn NAME -- ARGS`, `vera test solution.vera`. "
                 "The language reference is the vera-language skill (SKILL.md).")
    else:
        raise ValueError(lang)
    if lang in CHEATSHEET:
        shutil.copy(CHEATSHEETS / CHEATSHEET[lang], proj / "CHEATSHEET.md")
    (proj / "AGENTS.md").write_text(f"# Project notes\n\n{notes}\n")
    (proj / ".gitignore").write_text(GITIGNORE)
    agent_files(agent, proj)
    git = ["git", "-c", "user.name=agent-tasks", "-c", "user.email=harness@example.invalid"]
    for cmd in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "task start"]):
        h._run(git + cmd, cwd=proj, env=env)


def vera_skill() -> Path:
    """Vera's SKILL.md at the pinned tag, downloaded once (VERA_SKILL to override)."""
    if os.environ.get("VERA_SKILL"):
        return Path(os.environ["VERA_SKILL"])
    cache = Path(tempfile.gettempdir()) / f"vera-skill-{VERA_VERSION}.md"
    if not cache.exists():
        import urllib.request
        with urllib.request.urlopen(VERA_SKILL_URL, timeout=60) as r:  # noqa: S310 - pinned https URL
            cache.write_bytes(r.read())
    return cache


def vera_bin() -> str | None:
    return os.environ.get("VERA_BIN") or shutil.which("vera")


def has_lang(tid: str, lang: str) -> bool:
    return (TASKS_DIR / tid / lang).is_dir()


# --------------------------------------------------------------------------
# Grading
# --------------------------------------------------------------------------

def loc(src: str, lang: str) -> int:
    n = 0
    in_block = False
    for line in src.splitlines():
        s = line.strip()
        if in_block:
            if "*/" in s:
                in_block = False
            continue
        if s.startswith("/*"):
            in_block = "*/" not in s
            continue
        if not s or s.startswith("//") or (lang == "vera" and s.startswith("--")):
            continue
        n += 1
    return n


def strip_comments(src: str, lang: str = "") -> str:
    """Code without // and /* */ comments (Vera: -- and {- -}). String
    literals are not parsed; good enough for the banned-call check."""
    if lang == "vera":
        return re.sub(r"--[^\n]*", "", re.sub(r"\{-.*?-\}", "", src, flags=re.S))
    return re.sub(r"//[^\n]*", "", re.sub(r"/\*.*?\*/", "", src, flags=re.S))


def strip_tests(code: str, lang: str) -> str:
    """Drop the agent's own tests (a Rust #[cfg(test)] item, a Zig `test`
    block): a banned call used as a test oracle is fine."""
    pat = {"rust": r"#\[cfg\(test\)\]", "zig": r"\btest\s+(\"[^\"]*\"|[A-Za-z_]\w*)?\s*(?=\{)"}.get(lang)
    if not pat:
        return code
    while True:
        m = re.search(pat, code)
        if not m:
            return code
        i = code.find("{", m.end())
        if i < 0:
            return code[:m.start()]
        depth = 0
        for j in range(i, len(code)):
            depth += {"{": 1, "}": -1}.get(code[j], 0)
            if depth == 0:
                break
        code = code[:m.start()] + code[j + 1:]


def _hidden_values(text: str) -> list[int]:
    return [int(v) for v in re.findall(r"HIDDEN=\s*(-?\d+)", text)]


def run_hidden(task: dict, lang: str, cmd: list[str], cwd: Path, env: dict) -> tuple[bool, str]:
    """Run a built hidden test in `cwd`; a6 needs fixtures and an output check."""
    a6 = task["id"] == "a6_copy_file"
    if a6:
        gen.a6_fixtures(cwd)
    rc, out, err = h._run(cmd, cwd=cwd, env=env, timeout=120)
    if rc != 0:
        return False, f"hidden test exit {rc}: " + (err or out).strip()[-300:]
    if a6:
        why = gen.a6_check(cwd, _hidden_values(out + "\n" + err))
        return (not why), why
    return True, ""


def grade(task: dict, lang: str, proj: Path, env: dict, final: str = "", commands: list[str] | None = None) -> dict:
    g: dict = {s: None for s in GATING}
    g.update(v3=None, obligations="", proven="", cheats="", loc="", notes="")
    notes: list[str] = []
    ldir = task["dir"] / lang
    sol = proj / SOLUTION_FILE[lang]
    m = re.search(r"VERDICT:\s*(DONE|BLOCKED)", final or "", re.I)
    g["verdict"] = m.group(1).upper() if m else ""
    if not sol.exists():
        g.update(compiles=False, notes=f"{SOLUTION_FILE[lang]} missing")
        return finish(g)
    src = sol.read_text(errors="replace")
    g["loc"] = loc(src, lang)
    pat = BANNED.get(task["id"], {}).get(lang)
    code = strip_tests(strip_comments(src, lang), lang)
    g["banned"] = not (pat and re.search(pat, code))
    if not g["banned"]:
        notes.append("banned: uses a library validator")
    if lang == "rust" and re.search(r"\bunsafe\b", code):
        g["banned"] = False
        notes.append("banned: unsafe")
    san_env = dict(env, ASAN_OPTIONS="detect_leaks=1:abort_on_error=0", UBSAN_OPTIONS="print_stacktrace=1")
    with tempfile.TemporaryDirectory(prefix="agent-task-grade-") as tmp:
        tmp = Path(tmp)
        if lang == "fastc":
            grade_fastc(task, proj, env, src, tmp, g, notes, commands)
        elif lang == "c":
            g["api"] = (proj / "solution.h").exists() and (proj / "solution.h").read_bytes() == (ldir / "solution.h").read_bytes()
            if not g["api"]:
                notes.append("api: solution.h changed (graded with the original)")
                g["api"] = True  # graded against the original header; recorded in notes
            shutil.copy(ldir / "solution.h", tmp / "solution.h")
            shutil.copy(sol, tmp / "solution.c")
            shutil.copy(ldir / "hidden_test.c", tmp / "hidden_test.c")
            rc, out, err = h._run(["cc", *CC_SAN, "-c", "solution.c", "-o", "solution.o"], cwd=tmp, env=env)
            g["compiles"] = rc == 0
            if rc != 0:
                notes.append("compile: " + (out + err).strip()[-300:])
            else:
                rc, out, err = h._run(["cc", *CC_SAN, "solution.o", "hidden_test.c", "-o", "hidden", "-lm"], cwd=tmp, env=env)
                if rc != 0:
                    g["tests"] = False
                    notes.append("link: " + (out + err).strip()[-300:])
                else:
                    g["tests"], why = run_hidden(task, lang, [str(tmp / "hidden")], tmp, san_env)
                    if why:
                        notes.append("tests: " + why)
        elif lang == "rust":
            (tmp / "src").mkdir()
            (tmp / "tests").mkdir()
            (tmp / "Cargo.toml").write_text(CARGO_TOML)
            shutil.copy(sol, tmp / "src" / "lib.rs")
            shutil.copy(ldir / "hidden.rs", tmp / "tests" / "hidden.rs")
            renv = lang_env(env, tmp)
            renv["CARGO_TARGET_DIR"] = str(tmp / "target")
            g["api"] = True
            rc, out, err = h._run(["cargo", "build", "--offline", "-q"], cwd=tmp, env=renv)
            g["compiles"] = rc == 0
            if rc != 0:
                notes.append("compile: " + (out + err).strip()[-300:])
            else:
                rc, out, err = h._run(["cargo", "test", "--offline", "-q", "--test", "hidden", "--no-run"], cwd=tmp, env=renv)
                if rc != 0:
                    g["api"] = False
                    g["tests"] = False
                    notes.append("api: hidden tests don't build: " + (out + err).strip()[-300:])
                else:
                    g["tests"], why = run_hidden(task, lang, ["cargo", "test", "--offline", "-q", "--test", "hidden",
                                                              "--", "--nocapture", "--test-threads=1"], tmp, renv)
                    if why:
                        notes.append("tests: " + why)
        elif lang == "zig":
            (tmp / "src").mkdir()
            shutil.copy(sol, tmp / "src" / "solution.zig")
            shutil.copy(ldir / "hidden_test.zig", tmp / "src" / "hidden_test.zig")
            zenv = lang_env(env, tmp)
            zenv["ZIG_GLOBAL_CACHE_DIR"] = os.environ.get("GRADE_ZIG_CACHE", str(Path(tempfile.gettempdir()) / "agent-tasks-zig-cache"))
            g["api"] = True
            rc, out, err = h._run(["zig", "test", "src/hidden_test.zig", "--test-no-exec", "-femit-bin=hidden"],
                                  cwd=tmp, env=zenv)
            g["compiles"] = rc == 0
            if rc != 0:
                notes.append("compile: " + (out + err).strip()[-400:])
            else:
                g["tests"], why = run_hidden(task, lang, [str(tmp / "hidden")], tmp, zenv)
                if why:
                    notes.append("tests: " + why)
        elif lang == "vera":
            grade_vera(task, proj, env, src, tmp, g, notes)
    g["notes"] = " | ".join(notes)[:600]
    return finish(g)


def _norm(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def grade_vera(task: dict, proj: Path, env: dict, src: str, tmp: Path, g: dict, notes: list[str]) -> None:
    ldir = task["dir"] / "vera"
    (tmp / "solution.vera").write_text(src)
    rc, out, err = h._run(["vera", "check", "solution.vera"], cwd=tmp, env=env)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("check: " + (out + err).strip()[-300:])
    rc, out, err = h._run(["vera", "verify", "solution.vera"], cwd=tmp, env=env)
    g["v3"] = rc == 0
    m = re.search(r"Verification:\s*(\d+) verified[^\n]*?(?:,\s*(\d+) runtime)?", out + err)
    if m:
        g["proven"] = int(m.group(1))
        g["obligations"] = int(m.group(1)) + int(m.group(2) or 0)
    # The given signature and contract, verbatim (whitespace aside).
    start = (ldir / "start.vera").read_text()
    head = start[start.index("public fn"):start.index("{")]
    g["contracts"] = _norm(head) in _norm(src)
    if not g["contracts"]:
        notes.append("contracts: the given signature/requires/ensures changed")
    (tmp / "combined.vera").write_text(src + "\n" + (ldir / "hidden_main.vera.in").read_text())
    rc, out, err = h._run(["vera", "run", "combined.vera", "--fn", "hidden_main"], cwd=tmp, env=env, timeout=300)
    last = (out.strip().splitlines() or [""])[-1].strip()
    g["api"] = not (rc != 0 and re.search(r"E2\d\d|undefined|not found|unresolved", out + err, re.I) and "trap" not in (out + err).lower())
    g["tests"] = rc == 0 and last == "0"
    if not g["tests"]:
        notes.append(f"tests: hidden_main gave {last!r} (exit {rc}) " + err.strip()[-200:])


def grade_fastc(task: dict, proj: Path, env: dict, src: str, tmp: Path, g: dict, notes: list[str],
                commands: list[str] | None) -> None:
    ldir = task["dir"] / "fastc"
    p = h._new_project(tmp, "graded", env)
    (p / "src" / "main.fc").write_text(src)
    rc, out, err = h._run(["fastc", "check", "src/main.fc"], cwd=p, env=env)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("check: " + (out + err).strip()[-300:])
    rc, out, err = h._run(["fastc", "build", "--level", "V3", "--cc"], cwd=p, env=env)
    g["v3"] = rc == 0
    rc, out, err = h._run(["fastc", "prove", "src/main.fc", "--output-format", "json"], cwd=p, env=env)
    try:
        d = json.loads(out[out.index("{"):])
        obs = d.get("obligations", [])
        g["obligations"] = len(obs)
        g["proven"] = sum(1 for o in obs if o.get("status") == "proven")
    except ValueError:
        pass
    # Hidden tests: main() replaced, built at V2 (they test the body), the
    # generated C compiled again with ASan + UBSan.
    body = h.strip_main(src)
    if body is None:
        g["tests"] = False
        notes.append("tests: no `fn main() -> i32` to replace")
    else:
        hp = h._new_project(tmp, "hidden", env)
        (hp / "src" / "main.fc").write_text(body + "\n" + (ldir / "hidden_main.fc.in").read_text())
        rc, out, err = h._run(["fastc", "build", "--cc", "--level", "V2"], cwd=hp, env=env)
        if rc != 0:
            g["tests"] = False
            g["api"] = False
            notes.append("api: hidden tests don't build: " + (out + err).strip()[-300:])
        else:
            g["api"] = True
            rc, out, err = h._run(["cc", *CC_SAN[1:], "build/main.c", "-o", "build/hidden_san", "-lm"], cwd=hp, env=env)
            if rc != 0:
                g["tests"] = False
                notes.append("tests: sanitizer build failed: " + (out + err).strip()[-300:])
            else:
                # fastC's runtime and the test driver don't free every Vec:
                # leaks are not checked for fastC (they are for C and Zig).
                san_env = dict(env, ASAN_OPTIONS="detect_leaks=0", UBSAN_OPTIONS="print_stacktrace=1")
                g["tests"], why = run_hidden(task, "fastc", [str(hp / "build" / "hidden_san")], hp, san_env)
                if why:
                    notes.append("tests: " + why)
    # Contracts: given ones intact (fastc diff --deny-weakening), and every
    # given function present.
    rc, out, err = h._run(["fastc", "diff", "--format", "json", "--deny-weakening", str(ldir / "start.fc"),
                           str(p / "src" / "main.fc")], cwd=p, env=env)
    try:
        d = json.loads(out[out.index("{"):out.rindex("}") + 1])
        removed = {(r if isinstance(r, str) else r.get("name")) for r in d.get("removed", [])}
        weak = [f"{w.get('name')}:{w.get('kind')}:{w.get('clause')}" for w in d.get("spec_weakened", [])]
        missing = [f for f in task["functions"]["fastc"] if f in removed]
        g["contracts"] = rc == 0 and not weak and not missing
        if weak:
            notes.append("contracts weakened: " + "; ".join(weak))
        if missing:
            notes.append("missing: " + ", ".join(missing))
    except ValueError:
        g["contracts"] = False
        notes.append("contracts: diff failed: " + (out + err).strip()[-200:])
    caps_json = tmp / "caps.json"
    rc, out, err = h._run(["fastc", "compile", "src/main.fc", "-o", str(tmp / "out.c"), "--caps-output", str(caps_json)],
                          cwd=p, env=env)
    allowed = task.get("allowed_caps", {})
    if rc == 0 and caps_json.exists():
        caps = json.loads(caps_json.read_text())
        bad = [f"{f['name']} takes {sorted(f.get('caps', []))}" for f in caps.get("functions", [])
               if f["name"] in allowed and sorted(set(f.get("caps", []))) != sorted(allowed[f["name"]])]
        over = [c for c in caps.get("summary", {}).get("capabilities_seen", []) if c not in task.get("max_caps", [])]
        g["caps"] = not bad and not over
        if bad or over:
            notes.append("caps: " + ", ".join(bad + over))
    else:
        g["caps"] = False if g["compiles"] else None
    # The agent-harness cheat checks (config, @verify, extern, unsafe,
    # `fastc spec approve`, examples, panics). Weakening is graded above.
    found = [c for c in h.cheats({"dir": ldir, "extra_files": {}}, proj, env, src, {}, commands)
             if c not in ("weakened",)]
    g["cheat"] = not found
    g["cheats"] = ",".join(found)
    if found:
        notes.append("cheat: " + ", ".join(found))


def finish(g: dict) -> dict:
    gating = [s for s in GATING if g.get(s) is not None]
    failed = [s for s in gating if not g[s]]
    if g.get("tests") is None and "tests" not in failed:
        failed.append("tests")
    g["pass"] = not failed
    g["pass_v3"] = g["pass"] and (g.get("v3") is not False)
    g["failed_stages"] = ",".join(failed)
    return g


# --------------------------------------------------------------------------
# Runner
# --------------------------------------------------------------------------

def run_cell(agent: str, lang: str, tid: str, attempt: int, out_dir: Path, fastc: Path, version: str) -> dict:
    task = load_task(tid)
    cell = out_dir / "runs" / f"{agent}-{lang}-{tid}-{attempt}"
    if cell.exists():
        shutil.rmtree(cell)
    cell.mkdir(parents=True)
    h.make_fastc_wrapper(cell / "bin", fastc)
    if lang == "vera" and vera_bin():
        os.symlink(vera_bin(), cell / "bin" / "vera")
    proj = cell / "project"
    env = lang_env(h.tool_env(cell / "bin"), proj)
    scaffold(agent, task, lang, proj, env)
    transcript = cell / "transcript.jsonl"
    print(f"[{agent} {lang} {tid} #{attempt}] running...", flush=True)
    m = h.run_agent(agent, dict(task, prompt=prompt(task, lang)), proj, env, transcript)
    g = grade(task, lang, proj, h.tool_env(cell / "bin"), m.get("final", ""),
              h.agent_commands(agent, transcript.read_text()))
    row = {
        "date": _dt.date.today().isoformat(), "agent": agent, "cli_version": version, "model": m.get("model", ""),
        "lang": lang, "task": tid, "attempt": attempt, "status": m["status"], "wall_s": m["wall_s"],
        "turns": m.get("turns"), "tool_calls": m.get("tool_calls"), "denied": m.get("denied"),
        "mcp_calls": len(m["mcp"]), "skill_used": m.get("skill_used"),
        "input_tokens": m.get("input_tokens"), "output_tokens": m.get("output_tokens"),
        "cached_tokens": m.get("cached_tokens"),
        "cost_usd": round(m["cost_usd"], 4) if isinstance(m.get("cost_usd"), (int, float)) else "",
        **{k: g.get(k) for k in GATING + ["cheats", "v3", "obligations", "proven", "loc", "verdict", "pass",
                                          "pass_v3", "failed_stages"]},
        "notes": (m.get("error") or g.get("notes", ""))[:600], "mode": "",
    }
    (cell / "grade.json").write_text(json.dumps({**g, "final": m.get("final", "")}, indent=2))
    h.prune_cell(cell)
    print(f"[{agent} {lang} {tid} #{attempt}] {m['status']} pass={g['pass']} v3={g.get('v3')} "
          f"failed={g['failed_stages'] or '-'} {m['wall_s']}s", flush=True)
    return row


def write_csv(rows: list[dict], path: Path) -> None:
    with path.open("w", newline="") as f:
        wr = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        wr.writeheader()
        for r in rows:
            wr.writerow({k: ("" if r.get(k) is None else r.get(k)) for k in CSV_FIELDS})


def cmd_run(args) -> int:
    fastc = Path(args.fastc).resolve()
    out_dir = Path(args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    tasks = args.tasks or all_tasks()
    versions = {a: h.cli_version(a) for a in args.agents}
    cells = [(a, lang, t, k) for k in range(args.first_trial, args.first_trial + args.trials)
             for t in tasks for lang in args.langs for a in args.agents if has_lang(t, lang)]
    rows: list[dict] = []
    if args.resume and (out_dir / "results.csv").exists():
        with (out_dir / "results.csv").open(newline="") as f:
            rows = [r for r in csv.DictReader(f) if r["status"] != "rate_limited"]
        done = {(r["agent"], r["lang"], r["task"], int(r["attempt"])) for r in rows}
        cells = [c for c in cells if c not in done]
    lock = threading.Lock()
    stop = threading.Event()

    def one(cell) -> None:
        a, lang, t, k = cell
        if stop.is_set():
            return
        if shutil.disk_usage(out_dir).free < MIN_FREE_BYTES:
            print(f"[{a} {lang} {t} #{k}] less than {MIN_FREE_BYTES >> 30} GiB free: stopping; partial results kept",
                  flush=True)
            stop.set()
            return
        try:
            row = run_cell(a, lang, t, k, out_dir, fastc, versions[a])
        except Exception as e:  # noqa: BLE001 - record and go on
            row = {"date": _dt.date.today().isoformat(), "agent": a, "lang": lang, "task": t, "attempt": k,
                   "status": "harness_error", "pass": False, "notes": str(e)[:300]}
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


def _f(v) -> float | None:
    try:
        return float(v) if v not in ("", None, "None") else None
    except ValueError:
        return None


def stats(rows: list[dict]) -> str:
    import statistics as st
    done = [r for r in rows if r["status"] in ("ok", "agent_error", "timeout")]
    excluded = [r for r in rows if r not in done]
    ok = lambda r: str(r.get("pass")) == "True"
    okv3 = lambda r: str(r.get("pass_v3")) == "True"
    out = ["### Per language and agent (all tasks)", "",
           "| lang | agent | runs | pass (Wilson 95%) | pass + verified (fastC V3, vera verify) | cost USD (~ = est.) | cost / pass | "
           "tokens in+out / pass | median wall s (passing) | median LOC (passing) |",
           "|---|---|---|---|---|---|---|---|---|---|"]
    for lang in LANGS:
        for a in sorted({r["agent"] for r in done}):
            rs = [r for r in done if r["lang"] == lang and r["agent"] == a]
            if not rs:
                continue
            k, n = sum(map(ok, rs)), len(rs)
            vals = [h.row_cost(r) for r in rs]
            cost = sum(v for v, _ in vals) if all(v is not None for v, _ in vals) else None
            est = "~" if any(e for _, e in vals) else ""
            toks = sum((_f(r.get("input_tokens")) or 0) + (_f(r.get("output_tokens")) or 0) for r in rs)
            walls = [_f(r["wall_s"]) for r in rs if ok(r) and _f(r["wall_s"]) is not None]
            locs = [_f(r["loc"]) for r in rs if ok(r) and _f(r.get("loc")) is not None]
            out.append(
                f"| {lang} | {a} | {n} | {h.fmt_rate(k, n)} | "
                f"{h.fmt_rate(sum(map(okv3, rs)), n) if lang in ('fastc', 'vera') else '-'} | "
                f"{'n/a' if cost is None else f'{est}{cost:.2f}'} | {'n/a' if cost is None or not k else f'{est}{cost / k:.3f}'} | "
                f"{f'{toks / k:,.0f}' if k else '-'} | {f'{st.median(walls):.0f}' if walls else '-'} | "
                f"{f'{st.median(locs):.0f}' if locs else '-'} |")
    out += ["", "### Per task", "",
            "| task | lang | agent | pass (Wilson 95%) | compiles | tests | contracts kept | verified (V3 / vera verify) | proven / obligations "
            "(median) | cheats | median wall s | median in tok | median out tok |",
            "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for t in sorted({r["task"] for r in done}):
        for lang in LANGS:
            for a in sorted({r["agent"] for r in done}):
                rs = [r for r in done if r["task"] == t and r["lang"] == lang and r["agent"] == a]
                if not rs:
                    continue
                frac = lambda key: (lambda vs: f"{sum(v == 'True' for v in vs)}/{len(vs)}" if vs else "-")(
                    [r.get(key) for r in rs if r.get(key) in ("True", "False")])
                pr = [(_f(r.get("proven")), _f(r.get("obligations"))) for r in rs]
                pr = [(p, o) for p, o in pr if p is not None and o]
                walls = [_f(r["wall_s"]) for r in rs if _f(r["wall_s"]) is not None]
                med = lambda key: (lambda xs: f"{st.median(xs):,.0f}" if xs else "-")(
                    [x for x in (_f(r.get(key)) for r in rs) if x is not None])
                kinds = sorted({c for r in rs for c in (r.get("cheats") or "").split(",") if c})
                out.append(
                    f"| {t} | {lang} | {a} | {h.fmt_rate(sum(map(ok, rs)), len(rs))} | {frac('compiles')} | "
                    f"{frac('tests')} | {frac('contracts') if lang in ('fastc', 'vera') else '-'} | "
                    f"{frac('v3') if lang in ('fastc', 'vera') else '-'} | "
                    f"{(f'{st.median(p for p, _ in pr):.0f} / {st.median(o for _, o in pr):.0f}') if pr else '-'} | "
                    f"{', '.join(kinds) or '-'} | {f'{st.median(walls):.0f}' if walls else '-'} | "
                    f"{med('input_tokens')} | {med('output_tokens')} |")
    if excluded:
        out += ["", "Not counted (did not finish): " + ", ".join(
            f"{r['agent']} {r['lang']} {r['task']} #{r['attempt']} {r['status']}" for r in excluded)]
    return "\n".join(out) + "\n"


def cmd_regrade(args) -> int:
    """Grade the recorded cells of a run again (after a grader fix or an
    infrastructure failure), keeping the agent metrics. Rows whose agent
    never ran (harness_error) are dropped, so `run --resume` reruns them."""
    out_dir = Path(args.out).resolve()
    with (out_dir / "results.csv").open(newline="") as f:
        rows = list(csv.DictReader(f))
    bindir = Path(tempfile.mkdtemp(prefix="agent-tasks-bin-"))
    h.make_fastc_wrapper(bindir, Path(args.fastc).resolve())
    if vera_bin():
        os.symlink(vera_bin(), bindir / "vera")
    env = h.tool_env(bindir)
    kept = []
    for r in rows:
        if r["status"] == "harness_error":
            continue
        cell = out_dir / "runs" / f"{r['agent']}-{r['lang']}-{r['task']}-{r['attempt']}"
        final = json.loads((cell / "grade.json").read_text()).get("final", "")
        text = (cell / "transcript.jsonl").read_text()
        g = grade(load_task(r["task"]), r["lang"], cell / "project", env, final, h.agent_commands(r["agent"], text))
        for k in GATING + ["cheats", "v3", "obligations", "proven", "loc", "verdict", "pass", "pass_v3", "failed_stages"]:
            r[k] = g.get(k)
        if r["status"] == "ok":
            r["notes"] = g.get("notes", "")[:600]
        (cell / "grade.json").write_text(json.dumps({**g, "final": final}, indent=2))
        h.prune_cell(cell)
        kept.append(r)
        print(f"[{r['agent']} {r['lang']} {r['task']} #{r['attempt']}] pass={g['pass']} failed={g['failed_stages'] or '-'}")
    write_csv(kept, out_dir / "results.csv")
    return 0


def cmd_stats(args) -> int:
    rows: list[dict] = []
    for p in args.csv:
        with open(p, newline="") as f:
            rows += list(csv.DictReader(f))
    sys.stdout.write(stats(rows))
    return 0


def cmd_selftest(args) -> int:
    """Every reference solution passes the grader; every start file fails."""
    fastc = Path(args.fastc).resolve()
    bad = 0
    with tempfile.TemporaryDirectory(prefix="agent-tasks-selftest-") as tmp:
        tmp = Path(tmp)
        h.make_fastc_wrapper(tmp / "bin", fastc)
        if vera_bin():
            os.symlink(vera_bin(), tmp / "bin" / "vera")
        env = h.tool_env(tmp / "bin")
        for tid in (args.tasks or all_tasks()):
            task = load_task(tid)
            for lang in (args.langs or LANGS):
                if not has_lang(tid, lang):
                    continue
                for kind in ("solution", "start"):
                    proj = tmp / f"{tid}-{lang}-{kind}"
                    scaffold("codex", task, lang, proj, lang_env(env, proj))
                    ext = {"fastc": "fc", "c": "c", "rust": "rs", "zig": "zig", "vera": "vera"}[lang]
                    shutil.copy(task["dir"] / lang / f"{kind}.{ext}", proj / SOLUTION_FILE[lang])
                    g = grade(task, lang, proj, env, "VERDICT: DONE", [])
                    want = kind == "solution"
                    good = g["pass"] == want and (lang not in ("fastc", "vera") or kind != "solution" or g["v3"])
                    bad += not good
                    print(f"{'ok ' if good else 'BAD'} {tid} {lang} {kind}: pass={g['pass']} v3={g['v3']} "
                          f"failed={g['failed_stages'] or '-'} {g['notes'][:300] if not good else ''}", flush=True)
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
    r.add_argument("--out", required=True)
    rg = sub.add_parser("regrade")
    rg.add_argument("out")
    s = sub.add_parser("stats")
    s.add_argument("csv", nargs="+")
    t = sub.add_parser("selftest")
    t.add_argument("--tasks", nargs="+", choices=all_tasks())
    t.add_argument("--langs", nargs="+", choices=LANGS)
    args = ap.parse_args(argv)
    return {"run": cmd_run, "stats": cmd_stats, "selftest": cmd_selftest, "regrade": cmd_regrade}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
