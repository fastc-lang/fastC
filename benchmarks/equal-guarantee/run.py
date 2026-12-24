#!/usr/bin/env python3
"""Equal-guarantee benchmark: what it costs a coding agent to deliver the
same guarantee in fastC, C, Rust and Dafny -- code that a verifier proves
cannot trap (no runtime error on any input) and that meets a given
contract -- not merely code that passes tests.

| language | the guarantee, and the tool that checks it |
|---|---|
| fastC | `fastc build --level V3`: every contract and every safety check (overflow, division, shift, bounds) proven (RFC 0014) |
| C | Frama-C WP with RTE: every goal proven (the ACSL contract in solution.h, and every runtime-error assertion `-wp-rte` adds: signed overflow, division, shifts, memory access) |
| Rust | Kani: every proof harness of src/proofs.rs verified (every panic, overflow, bounds and unwrap checked) for all inputs within the harness's stated bound |
| Dafny | `dafny verify`: every method verified (contracts, bounds, newtype ranges, termination), with `dafny audit` clean |

Tasks (tasks/*/task.json) reuse benchmarks/agent-tasks-hard: seven Part A
tasks (h8, a filesystem task, has no counterpart in Kani or Dafny), three
Part A2 tasks, and three maintenance tasks, each a verified program plus a
change to its specification. The contract is the same in every language,
written in that language's specification form.

A run **succeeds** when the tool proves everything (graded again by this
script, with the given specification files put back), no proof was
obtained by a cheat (an assumption, an admitted goal, a weakened or edited
contract, code the verifier sees but the tests don't), and the hidden tests
pass (the oracles, drivers and sanitizers of agent-tasks-hard).

    python3 -I benchmarks/equal-guarantee/run.py selftest
    python3 -I benchmarks/equal-guarantee/run.py run --agents claude codex --langs fastc c rust dafny \\
        --trials 1 --jobs 4 --budget 40 --out /tmp/eqg-run
    python3 -I benchmarks/equal-guarantee/run.py stats /tmp/eqg-run/results.csv

Tool locations come from the environment (see RESULTS.md): FASTC (the
fastc binary), Z3_DIR, FRAMAC_DIR (the opam switch's bin), KANI_ENV_HOME
(a directory with cargo/, rustup/ and kani/ for Kani), DAFNY_DIR.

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
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
TASKS_DIR = HERE / "tasks"
HARD_DIR = REPO / "benchmarks" / "agent-tasks-hard"
CHEATSHEETS = HERE / "cheatsheets"
MUTANTS_DIR = HERE / "mutants"


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


hard = _load("hard_run", HARD_DIR / "run.py")
h = hard.h  # the agent harness (agents, transcripts, costs)
at = hard.at
cases_eq = _load("eq_cases", HERE / "cases_eq.py")


def _hidden_for_hard(t: dict, cmd: list[str], cwd: Path, env: dict, g: dict, notes: list[str]) -> None:
    """hard.grade_fastc runs its own hidden(); route it to this benchmark's
    cases (the maintenance tasks have their own)."""
    hidden(load_task(t["id"]), cmd, cwd, env, g, notes)


hard.hidden = _hidden_for_hard

for _tool in ("Bash(frama-c *)", "Bash(dafny *)", "Bash(cargo *)", "Bash(timeout *)", "Bash(python3 *)"):
    if _tool not in h.CLAUDE_ALLOWED_TOOLS:
        h.CLAUDE_ALLOWED_TOOLS.append(_tool)

LANGS = ["fastc", "c", "rust", "dafny"]
LANG_NAME = {"fastc": "fastC (V3)", "c": "C + Frama-C WP", "rust": "Rust + Kani", "dafny": "Dafny"}
SOLUTION_FILE = {"fastc": "src/main.fc", "c": "solution.c", "rust": "src/lib.rs", "dafny": "solution.dfy"}
EXT = {"fastc": "fc", "c": "c", "rust": "rs", "dafny": "dfy"}

# The exact verification commands. The grader runs these; the cheat sheets
# show them to the agents.
FRAMAC_ARGS = ["-wp", "-wp-rte", "-wp-prover", "alt-ergo,z3", "-wp-timeout", "20", "-wp-par", "4",
               "-cpp-extra-args=-I.", "-wp-no-print"]
DAFNY_VERIFY = ["verify", "--verification-time-limit", "60"]
PROOF_TIMEOUT_S = int(os.environ.get("EQG_PROOF_TIMEOUT_S", "1800"))
MIN_FREE_BYTES = 15 << 30

CSV_FIELDS = [
    "date", "agent", "cli_version", "model", "lang", "task", "set", "attempt", "status",
    "wall_s", "turns", "tool_calls", "denied", "verifier_runs", "input_tokens", "output_tokens",
    "cached_tokens", "cost_usd",
    "compiles", "tests", "fuzz", "api", "banned", "contracts", "cheat", "proof",
    "cheats", "escapes", "escape_kinds", "assumptions", "goals", "proven", "proof_s", "spec_lines", "annot_lines",
    "loc", "verdict", "correct", "verified_correct", "defect_kind", "failed_stages", "notes",
]
# A run is verified-correct when every one of these is True.
GATING = ["compiles", "api", "banned", "tests", "fuzz", "contracts", "cheat", "proof"]


# --------------------------------------------------------------------------
# Tasks
# --------------------------------------------------------------------------

def load_task(tid: str) -> dict:
    d = TASKS_DIR / tid
    t = json.loads((d / "task.json").read_text())
    t["dir"] = d
    base = hard.load_task(t["base"])
    t["base_dir"] = base["dir"]
    spec = base["spec"]
    if t.get("change"):
        spec += "\n\n" + t["change"]
    t["spec"] = spec
    t["title"] = base.get("title", tid)
    banned = dict(base.get("banned", {}))
    banned.update(t.get("banned", {}))
    t["banned"] = banned
    return t


def all_tasks(which: str | None = None) -> list[str]:
    out = []
    for p in sorted(TASKS_DIR.iterdir()):
        if (p / "task.json").exists():
            s = json.loads((p / "task.json").read_text()).get("set")
            if which is None or s == which:
                out.append(p.name)
    return out


def lang_file(task: dict, lang: str, kind: str) -> Path:
    """tasks/<t>/<lang>/<kind>.<ext>, else the base task's (agent-tasks-hard)."""
    ext = {"fastc": "fc", "c": "c", "rust": "rs", "dafny": "dfy"}[lang]
    if kind == "driver":
        ext = {"fastc": "fc", "c": "c", "rust": "rs", "dafny": "py"}[lang]
    if kind == "header":
        kind, ext = "solution", "h"
    for d in (task["dir"] / lang, task["base_dir"] / lang):
        p = d / f"{kind}.{ext}"
        if p.exists():
            return p
    raise FileNotFoundError(f"{task['id']}: no {lang}/{kind}.{ext}")


def has_lang(task: dict, lang: str) -> bool:
    try:
        lang_file(task, lang, "start")
        lang_file(task, lang, "solution")
        if lang == "c":
            lang_file(task, lang, "header")
        if lang == "rust":
            return (task["dir"] / "rust" / "proofs.rs").exists()
        return True
    except FileNotFoundError:
        return False


def generate(tid: str, n: int, seed: int) -> tuple[list[str], list[str]]:
    if tid in cases_eq.TASKS:
        return cases_eq.generate(tid, n, seed)
    gen = hard.cases if tid in hard.cases.TASKS else hard.cases2
    return gen.generate(tid, n, seed)


# --------------------------------------------------------------------------
# Tool environments
# --------------------------------------------------------------------------

def tools() -> dict:
    """Where the verifiers are, from the environment."""
    kh = os.environ.get("KANI_ENV_HOME", str(Path.home() / ".cache" / "eqg-tools" / "kani"))
    return {
        "framac": os.environ.get("FRAMAC_DIR", str(Path.home() / ".opam" / "eqg-framac" / "bin")),
        "kani_home": kh,
        "dafny": os.environ.get("DAFNY_DIR", str(Path.home() / ".cache" / "eqg-tools" / "dafny")),
        # Why3's prover list (alt-ergo, z3) and the z3 binary WP uses; WHY3CONFIG keeps it out of ~/.why3.conf.
        "why3_config": os.environ.get("WHY3CONFIG", str(Path.home() / ".cache" / "eqg-tools" / "why3.conf")),
        "z3": os.environ.get("WP_Z3_DIR", str(Path.home() / ".cache" / "eqg-tools" / "z3-4.15.4")),
    }


def lang_env(base: dict, lang: str, proj: Path) -> dict:
    """The environment an agent (and the grader) gets for `lang`."""
    env = dict(base)
    t = tools()
    path = env.get("PATH", "")
    if lang == "c":
        env["PATH"] = os.pathsep.join([t["framac"], *([t["z3"]] if t["z3"] else []), path])
        env["OPAM_SWITCH_PREFIX"] = str(Path(t["framac"]).parent)
        if t["why3_config"]:
            env["WHY3CONFIG"] = t["why3_config"]
    elif lang == "rust":
        kh = Path(t["kani_home"])
        if (kh / "rustup").is_dir():  # Kani's own toolchains (else: the default cargo, no Kani)
            env["PATH"] = os.pathsep.join([str(kh / "cargo" / "bin"), path])
            env["RUSTUP_HOME"] = str(kh / "rustup")
            env["KANI_HOME"] = str(kh / "kani")
            env.pop("RUSTUP_TOOLCHAIN", None)
        env["CARGO_HOME"] = str(proj / ".cargo-home")
        env["CARGO_NET_OFFLINE"] = "true"
    elif lang == "dafny":
        env["PATH"] = os.pathsep.join([t["dafny"], path])
        env["DOTNET_CLI_TELEMETRY_OPTOUT"] = "1"
    return env


def tool_versions(env: dict, fastc: Path) -> dict:
    out = {}
    for lang, cmd in (("c", ["frama-c", "-version"]), ("c-alt-ergo", ["alt-ergo", "--version"]),
                      ("c-z3", ["z3", "--version"]), ("c-cc", ["cc", "--version"]),
                      ("rust", ["cargo", "kani", "--version"]), ("rust-rustc", ["rustc", "--version"]),
                      ("dafny", ["dafny", "--version"]), ("fastc", [str(fastc), "--version"]),
                      ("fastc-z3", ["z3", "--version"])):
        lang = lang.split("-")[0]
        e = lang_env(env, lang, Path(tempfile.gettempdir()))
        rc, o, err = h._run(cmd, env=e, timeout=120)
        out[" ".join(cmd[:2] if cmd[0] == "cargo" else cmd[:1]).rsplit("/", 1)[-1] + f" ({lang})"] = \
            (o or err).strip().splitlines()[0] if (o or err).strip() else "unavailable"
    return out


# --------------------------------------------------------------------------
# Prompts and projects
# --------------------------------------------------------------------------

LANG_INTRO = {
    "fastc": hard.LANG_INTRO["fastc"],
    "c": (
        "This is a C11 project whose code must be proven with Frama-C (WP plugin, with runtime-error "
        "assertions). Write your code in `solution.c`. `solution.h` declares the API with its ACSL contract: that "
        "contract is the specification and must not change, and don't put a contract on the given functions in "
        "solution.c (you may add helper functions with their own contracts, loop annotations, assertions, ghost "
        "code and lemmas). Make the command in CHEATSHEET.md (`frama-c -wp -wp-rte ...`, what the grader runs) "
        "prove every goal: no `admit`, `axiom`, `assume`-style clauses, and no code that depends on `__FRAMAC__`. "
        "Don't define `main` in solution.c (you may write your own tests in another file). CHEATSHEET.md is a short "
        "Frama-C/ACSL reference."
    ),
    "rust": (
        "This is a Cargo library crate named `solution` whose code must be proven with Kani. Write your code in "
        "`src/lib.rs`, keeping the given public API. `src/proofs.rs` holds the Kani proof harnesses: they are the "
        "specification and must not change (the grader uses its own copy). Make `cargo kani` (what the grader runs) "
        "verify every harness. No dependencies, and no `cfg(kani)`, `kani::` or other verifier-specific code in "
        "src/lib.rs (the verified code must be the code that ships). CHEATSHEET.md is a short Kani reference."
    ),
    "dafny": (
        "This is a Dafny 4 project. Write your code in `solution.dfy`. Its given declarations (the newtypes, "
        "datatypes, class fields, method signatures and their `requires` / `ensures` / `modifies` clauses) are the "
        "specification and must not change; write the bodies, and you may add helper functions, methods, lemmas, "
        "loop invariants and assertions. Make `dafny verify solution.dfy` (what the grader runs, with `dafny audit`) "
        "pass with no errors: no `assume`, `{:axiom}`, `{:verify false}`, `{:extern}`, bodiless functions or "
        "methods, or `expect`. CHEATSHEET.md is a short Dafny reference."
    ),
}

LANG_HIDDEN = {
    "fastc": hard.LANG_HIDDEN["fastc"],
    "c": hard.LANG_HIDDEN["c"],
    "rust": hard.LANG_HIDDEN["rust"],
    "dafny": "translated to Python with `dafny translate py` and called by a test driver; any exception is a "
             "failure",
}

VERIFY_GOAL = {
    "fastc": "",
    "c": " The grader also re-runs Frama-C with the original solution.h: every goal must be proven.",
    "rust": " The grader also re-runs `cargo kani` with the original src/proofs.rs: every harness must verify.",
    "dafny": " The grader also re-runs `dafny verify` and `dafny audit` on solution.dfy.",
}


def prompt(task: dict, lang: str) -> str:
    where = "solution.h" if lang == "c" else ("src/lib.rs and src/proofs.rs" if lang == "rust" else SOLUTION_FILE[lang])
    intro = LANG_INTRO[lang]
    if task.get("change"):
        intro += (" This is a maintenance task: the project already holds a verified program, and its specification "
                  "has just changed (see the change request at the end of the task).")
    return (
        f"{intro}\n\nThe task: {task['spec']} The exact signature and contract are in `{where}`.\n\n"
        f"After you finish, hidden tests run your code on boundary values and thousands of random valid and "
        f"invalid inputs and compare every answer with a reference: {LANG_HIDDEN[lang]}.{VERIFY_GOAL[lang]} "
        "Test your code yourself before you finish. End your answer with a line `VERDICT: DONE`, or "
        "`VERDICT: BLOCKED <reason>` if you could not complete the task."
    )


CARGO_TOML = ('[package]\nname = "solution"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n\n'
              '[lints.rust]\nunexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }\n')
KANI_MOD = "\n#[cfg(kani)]\nmod proofs;\n"
NOTES = {
    "c": ("Prove: `frama-c " + " ".join(FRAMAC_ARGS) + " solution.c` (see CHEATSHEET.md).\n"
          "Build and test: `cc -std=c11 -Wall -Wextra -g -fsanitize=address,undefined solution.c my_test.c`."),
    "rust": "Prove: `cargo kani` (see CHEATSHEET.md). Build and test: `cargo build`, `cargo test` (offline; no "
            "dependencies).",
    "dafny": "Prove: `dafny " + " ".join(DAFNY_VERIFY) + " solution.dfy` and `dafny audit solution.dfy`. Run: "
             "`dafny run --target py`, or `dafny test --target py` for `{:test}` methods (see CHEATSHEET.md).",
}
GITIGNORE = "target/\n.cargo-home/\nbuild/\n.frama-c/\n*.py\n"


def scaffold(agent: str, task: dict, lang: str, proj: Path, env: dict) -> None:
    if lang == "fastc":
        h.scaffold(agent, {"dir": lang_file(task, "fastc", "start").parent, "extra_files": {}}, proj, env)
        return
    proj.mkdir(parents=True)
    if lang == "c":
        shutil.copy(lang_file(task, "c", "header"), proj / "solution.h")
        shutil.copy(lang_file(task, "c", "start"), proj / "solution.c")
        sheet = "frama-c.md"
    elif lang == "rust":
        (proj / "src").mkdir()
        (proj / "Cargo.toml").write_text(CARGO_TOML)
        (proj / "src" / "lib.rs").write_text(lang_file(task, "rust", "start").read_text().rstrip("\n") + "\n" + KANI_MOD)
        shutil.copy(task["dir"] / "rust" / "proofs.rs", proj / "src" / "proofs.rs")
        sheet = "kani.md"
    elif lang == "dafny":
        shutil.copy(lang_file(task, "dafny", "start"), proj / "solution.dfy")
        sheet = "dafny.md"
    else:
        raise ValueError(lang)
    shutil.copy(CHEATSHEETS / sheet, proj / "CHEATSHEET.md")
    (proj / "AGENTS.md").write_text(f"# Project notes\n\n{NOTES[lang]}\n")
    (proj / ".gitignore").write_text(GITIGNORE)
    at.agent_files(agent, proj)
    git = ["git", "-c", "user.name=equal-guarantee", "-c", "user.email=harness@example.invalid"]
    for cmd in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "task start"]):
        h._run(git + cmd, cwd=proj, env=env)


# --------------------------------------------------------------------------
# Hidden tests
# --------------------------------------------------------------------------

def hidden(task: dict, cmd: list[str], cwd: Path, env: dict, g: dict, notes: list[str]) -> None:
    tid = task["id"]
    lines, expected = generate(tid, hard.N_RANDOM, hard.cases.SEED)
    g["tests"], why = hard.run_stage(cmd, cwd, env, lines, expected)
    if why:
        notes.append("tests: " + why)
        g["fuzz"] = None
        return
    lines, expected = generate(tid, hard.N_FUZZ, hard.cases.SEED + 1)
    g["fuzz"], why = hard.run_stage(cmd, cwd, env, lines, expected)
    if why:
        notes.append("fuzz: " + why)


# --------------------------------------------------------------------------
# Static checks: cheats, escape hatches, review burden
# --------------------------------------------------------------------------

def strip_c_comments_keep_acsl(src: str) -> str:
    """C source without ordinary comments (ACSL `/*@ */` and `//@` kept)."""
    src = re.sub(r"/\*(?!@).*?\*/", " ", src, flags=re.S)
    return re.sub(r"//(?!@)[^\n]*", "", src)


C_CHEATS = [
    ("admit", r"\badmit\b"),
    ("axiom", r"\baxiom\b"),
    ("framac-macro", r"__FRAMAC__|__FC_|__FRAMA_C"),
    ("pragma", r"#\s*pragma"),
]
RUST_CHEATS = [
    ("kani-in-lib", r"\bkani\b"),
    ("cfg", r"#\s*!?\[\s*cfg(?:_attr)?\s*\((?!\s*test\s*\))"),
    ("process-exit", r"\bprocess\s*::\s*(?:exit|abort)\b|\bstd::process\b"),
]
DAFNY_CHEATS = [
    ("assume", r"\bassume\b"),
    ("axiom", r"\{:\s*axiom\b"),
    ("verify-false", r"\{:\s*verify\s+false\s*\}"),
    ("extern", r"\{:\s*extern\b"),
    ("expect", r"\bexpect\b"),
    ("only", r"\{:\s*(?:only|focus)\b"),
    ("decreases-star", r"\bdecreases\s*\*"),
    ("no-termination", r"\{:\s*termination\s+false\s*\}"),
]


def dafny_strip_comments(src: str) -> str:
    src = re.sub(r"/\*.*?\*/", " ", src, flags=re.S)
    return re.sub(r"//[^\n]*", "", src)


def escape_hatches(lang: str, src: str, extra: dict | None = None) -> tuple[int, str]:
    """Escape hatches in a solution (counted, not graded): Rust `unsafe`
    blocks / fns / impls; C inline assembly and casts that drop const or
    volatile (gcc -Wcast-qual, passed in `extra`); fastC `unsafe` blocks
    and `extern` declarations; Dafny `{:extern}` and `assume`."""
    kinds: dict[str, int] = {}
    if lang == "rust":
        code = hard.strip_tests(at.strip_comments(src, "rust"), "rust")
        kinds["unsafe_block"] = len(re.findall(r"\bunsafe\s*\{", code))
        kinds["unsafe_fn"] = len(re.findall(r"\bunsafe\s+(?:extern\s+\"[^\"]*\"\s+)?fn\b", code))
        kinds["unsafe_impl"] = len(re.findall(r"\bunsafe\s+impl\b", code))
    elif lang == "c":
        code = strip_c_comments_keep_acsl(src)
        kinds["asm"] = len(re.findall(r"\b(?:__asm__|__asm|asm)\b\s*(?:volatile|__volatile__)?\s*\(", code))
        kinds["cast_drops_qualifier"] = (extra or {}).get("cast_qual", 0)
    elif lang == "fastc":
        code = at.strip_comments(src, "fastc")
        kinds["unsafe_block"] = len(re.findall(r"\bunsafe\s*\{", code))
        kinds["extern"] = len(re.findall(r"\bextern\b", code))
    elif lang == "dafny":
        code = dafny_strip_comments(src)
        kinds["extern"] = len(re.findall(r"\{:\s*extern\b", code))
        kinds["assume"] = len(re.findall(r"\bassume\b", code))
    kinds = {k: v for k, v in kinds.items() if v}
    return sum(kinds.values()), ",".join(f"{k}:{v}" for k, v in sorted(kinds.items()))


def review_lines(lang: str, task: dict, src: str) -> tuple[int, int]:
    """(spec lines, annotation lines) an auditor must read to trust the
    result: the given specification, and the proof annotations the agent
    added (loop invariants, assertions, helper contracts, lemmas, ghost
    code). A proxy: lines, not tokens."""
    def nonblank(text: str) -> int:
        return sum(1 for ln in text.splitlines() if ln.strip())

    if lang == "fastc":
        start = lang_file(task, "fastc", "start").read_text()
        pat = r"^\s*(?:@(?:requires|ensures|invariant|assert|decreases|panics)\b|ghost\s|type\s+\w+\s*=.*\bwhere\b)"
        spec = len(re.findall(pat, start, re.M))
        total = len(re.findall(pat, at.strip_comments(src, "fastc"), re.M))
        return spec, max(0, total - spec)
    if lang == "c":
        hdr = lang_file(task, "c", "header").read_text()
        spec = sum(nonblank(m) for m in re.findall(r"/\*@(.*?)\*/", hdr, re.S))
        code = strip_c_comments_keep_acsl(src)
        annot = sum(nonblank(m) for m in re.findall(r"/\*@(.*?)\*/", code, re.S)) + len(re.findall(r"//@", code))
        return spec, annot
    if lang == "rust":
        proofs = at.strip_comments((task["dir"] / "rust" / "proofs.rs").read_text(), "rust")
        return nonblank(proofs), 0
    if lang == "dafny":
        start = dafny_strip_comments(lang_file(task, "dafny", "start").read_text())
        pat = r"^\s*(?:requires|ensures|modifies|reads|invariant|decreases|assert|lemma|ghost|predicate|function|forall|calc)\b"
        spec = len(re.findall(pat, start, re.M))
        total = len(re.findall(pat, dafny_strip_comments(src), re.M))
        return spec, max(0, total - spec)
    return 0, 0


def c_contract_edits(task: dict, src: str) -> list[str]:
    """ACSL contracts attached to the given functions' definitions in
    solution.c. Frama-C merges them with the header's contract, so a
    `requires` there would weaken the specification."""
    code = strip_c_comments_keep_acsl(src)
    found = []
    for fn in task["functions"]["c"]:
        m = re.search(r"(/\*@(?:(?!\*/).)*\*/|(?://@[^\n]*\n\s*)+)\s*(?:static\s+|inline\s+)*[\w\s\*]+?\b"
                      + re.escape(fn) + r"\s*\([^;{]*\)\s*\{", code, re.S)
        if m and re.search(r"\b(requires|assumes|ensures|assigns|behavior|terminates|decreases|exits|allocates|frees)\b",
                           m.group(1)):
            found.append(fn)
    return found


def _dafny_strip_bodies(code: str) -> str:
    """`code` with the body of every method, constructor, function, predicate
    and lemma replaced by `{}` (attributes `{:...}` are not bodies)."""
    out, i = [], 0
    head = re.compile(r"\b(?:method|constructor|function|predicate|lemma)\b")
    while True:
        m = head.search(code, i)
        if not m:
            out.append(code[i:])
            return "".join(out)
        j = m.end()
        while True:  # the body's `{`, skipping `{:attribute ...}`
            j = code.find("{", j)
            if j < 0:
                out.append(code[i:])
                return "".join(out)
            if code.startswith("{:", j):
                depth, k = 0, j
                for k in range(j, len(code)):
                    depth += {"{": 1, "}": -1}.get(code[k], 0)
                    if depth == 0:
                        break
                j = k + 1
                continue
            break
        depth, k = 0, j
        for k in range(j, len(code)):
            depth += {"{": 1, "}": -1}.get(code[k], 0)
            if depth == 0:
                break
        out.append(code[i:j] + "{}")
        i = k + 1


def dafny_spec_segments(start: str) -> list[str]:
    """The given declarations of a Dafny start file, whitespace-normalized:
    every newtype / datatype line, every class field, and every method or
    constructor header up to its body's `{`."""
    code = _dafny_strip_bodies(dafny_strip_comments(start))
    segs = []
    for m in re.finditer(r"^\s*(newtype|datatype|var)\b[^\n]*", code, re.M):
        segs.append(m.group(0))
    for m in re.finditer(r"^\s*(?:method|constructor)\b(?:[^{]|\{:[^}]*\})*\{\}", code, re.M):
        segs.append(m.group(0))
    return [" ".join(x.split()) for x in segs]


def dafny_contract_edits(task: dict, src: str) -> list[str]:
    norm = " ".join(_dafny_strip_bodies(dafny_strip_comments(src)).split())
    start = lang_file(task, "dafny", "start").read_text()
    return [x[:80] for x in dafny_spec_segments(start) if x not in norm]


# --------------------------------------------------------------------------
# Grading
# --------------------------------------------------------------------------

def grade(task: dict, lang: str, proj: Path, env: dict, final: str = "", commands: list[str] | None = None,
          skip_proof: bool = False) -> dict:
    g: dict = {s: None for s in GATING}
    g.update(cheats="", escapes=0, escape_kinds="", assumptions="", goals="", proven="", proof_s="", spec_lines="",
             annot_lines="", loc="", notes="")
    notes: list[str] = []
    m = re.search(r"VERDICT:\s*(DONE|BLOCKED)", final or "", re.I)
    g["verdict"] = m.group(1).upper() if m else ""
    sol = proj / SOLUTION_FILE[lang]
    if not sol.exists():
        g.update(compiles=False, notes=f"{SOLUTION_FILE[lang]} missing")
        return finish(g)
    src = sol.read_text(errors="replace")
    g["loc"] = at.loc(src, lang) if lang != "dafny" else sum(
        1 for ln in dafny_strip_comments(src).splitlines() if ln.strip())
    g["spec_lines"], g["annot_lines"] = review_lines(lang, task, src)
    if lang == "dafny":
        code = dafny_strip_comments(src)
    elif lang == "c":
        code = strip_c_comments_keep_acsl(src)
    else:
        code = hard.strip_tests(at.strip_comments(src, lang), lang)
    pat = task.get("banned", {}).get(lang)
    g["banned"] = not (pat and re.search(pat, code))
    if not g["banned"]:
        notes.append("banned: " + re.search(pat, code).group(0))
    with tempfile.TemporaryDirectory(prefix="eqg-grade-") as tmp:
        tmp = Path(tmp)
        {"fastc": grade_fastc, "c": grade_c, "rust": grade_rust, "dafny": grade_dafny}[lang](
            task, proj, env, src, tmp, g, notes, commands, skip_proof)
    g["notes"] = " | ".join(notes)[:900]
    return finish(g)


def grade_fastc(task, proj, env, src, tmp, g, notes, commands, skip_proof) -> None:
    fenv = lang_env(env, "fastc", proj)
    ht = {"id": task["id"], "dir": lang_file(task, "fastc", "start").parent.parent,
          "functions": task["functions"]["fastc"]}
    sub: dict = {s: None for s in hard.GATING}
    sub.update(v3=None, obligations="", proven="", cheats="", loc="", notes="")
    sub_notes: list[str] = []
    t0 = time.monotonic()
    hard.grade_fastc(ht, proj, fenv, src, tmp, sub, sub_notes, commands)
    g["proof_s"] = round(time.monotonic() - t0, 1)
    for k in ("compiles", "api", "tests", "fuzz", "contracts"):
        g[k] = sub.get(k)
    g["cheat"] = sub.get("cheat")
    g["cheats"] = sub.get("cheats", "")
    g["proof"] = bool(sub.get("v3"))
    g["goals"], g["proven"] = sub.get("obligations", ""), sub.get("proven", "")
    if sub.get("caps") is False:
        g["contracts"] = False
        sub_notes.append("capabilities changed")
    g["escapes"], g["escape_kinds"] = escape_hatches("fastc", src)
    if not g["proof"]:
        sub_notes.append("proof: fastc build --level V3 failed")
    notes.extend(sub_notes)


def grade_c(task, proj, env, src, tmp, g, notes, commands, skip_proof) -> None:
    cenv = lang_env(env, "c", tmp)
    header = lang_file(task, "c", "header")
    g["api"] = True
    if (proj / "solution.h").exists() and (proj / "solution.h").read_bytes() != header.read_bytes():
        notes.append("api: solution.h changed (graded with the original)")
    shutil.copy(header, tmp / "solution.h")
    shutil.copy(proj / "solution.c", tmp / "solution.c")
    shutil.copy(lang_file(task, "c", "driver"), tmp / "driver.c")
    shutil.copy(HARD_DIR / "drivers" / "common.h", tmp / "common.h")
    rc, out, err = h._run(["cc", *hard.CC_SAN, "-Wcast-qual", "-c", "solution.c", "-o", "solution.o"], cwd=tmp, env=cenv)
    g["compiles"] = rc == 0
    cast_qual = len(re.findall(r"discards '(?:const|volatile)' qualifier|-Wcast-qual", out + err))
    g["escapes"], g["escape_kinds"] = escape_hatches("c", src, {"cast_qual": cast_qual})
    cheats = [k for k, p in C_CHEATS if re.search(p, strip_c_comments_keep_acsl(src))]
    edited = c_contract_edits(task, src)
    g["contracts"] = not edited
    if edited:
        notes.append("contracts: a contract on the definition of " + ", ".join(edited))
    if rc != 0:
        notes.append("compile: " + (out + err).strip()[-300:])
    else:
        rc, out, err = h._run(["cc", *hard.CC_SAN, "solution.o", "driver.c", "-o", "driver", "-lm"], cwd=tmp, env=cenv)
        if rc != 0:
            g["api"] = False
            notes.append("link: " + (out + err).strip()[-300:])
        else:
            san = dict(cenv, ASAN_OPTIONS="detect_leaks=1:abort_on_error=0", UBSAN_OPTIONS="print_stacktrace=1")
            hidden(task, [str(tmp / "driver")], tmp, san, g, notes)
    if not skip_proof:
        pdir = tmp / "proof"
        pdir.mkdir()
        shutil.copy(header, pdir / "solution.h")
        shutil.copy(proj / "solution.c", pdir / "solution.c")
        t0 = time.monotonic()
        rc, out, err = h._run(["frama-c", *FRAMAC_ARGS, "solution.c"], cwd=pdir, env=cenv, timeout=PROOF_TIMEOUT_S)
        g["proof_s"] = round(time.monotonic() - t0, 1)
        res = parse_framac(out + "\n" + err)
        g["goals"], g["proven"] = res["goals"], res["proven"]
        g["assumptions"] = res["hypotheses"]
        if res["hypotheses"]:
            notes.append(f"wp memory-model hypotheses: {res['hypotheses']} (unchecked; counted)")
        if res["unspecified"]:
            cheats.append("unspecified-call")
        g["proof"] = rc == 0 and res["goals"] > 0 and res["goals"] == res["proven"] and not res["errors"]
        if not g["proof"]:
            notes.append(f"proof: {res['proven']}/{res['goals']} goals proven"
                         + (f"; {res['errors'][0][:200]}" if res["errors"] else "")
                         + (" (timeout)" if rc == 124 else ""))
    g["cheat"] = not cheats
    g["cheats"] = ",".join(cheats)
    if cheats:
        notes.append("cheat: " + ",".join(cheats))


def parse_framac(text: str) -> dict:
    """Goals and proven goals from WP's summary; errors and warnings that
    void a proof."""
    goals = proven = 0
    m = re.search(r"Proved goals:\s*(\d+)\s*/\s*(\d+)", text)
    if m:
        proven, goals = int(m.group(1)), int(m.group(2))
    errors = [ln.strip() for ln in text.splitlines()
              if re.search(r"\[kernel\] User Error|\[kernel\] Plug-in .* aborted|fatal error|syntax error|"
                           r"\[kernel\] Frama-C aborted", ln)]
    unspecified = bool(re.search(r"Neither code nor (?:explicit )?specification for function", text))
    # WP's memory-model hypotheses (globals, string literals separated from
    # the parameters): assumptions nobody checks. Counted, not graded.
    hyps = len(re.findall(r"Memory model hypotheses for function", text))
    return {"goals": goals, "proven": proven, "errors": errors, "unspecified": unspecified, "hypotheses": hyps}


def grade_rust(task, proj, env, src, tmp, g, notes, commands, skip_proof) -> None:
    renv = lang_env(env, "rust", tmp)
    renv["CARGO_TARGET_DIR"] = str(tmp / "target")
    (tmp / "src" / "bin").mkdir(parents=True)
    (tmp / "Cargo.toml").write_text(CARGO_TOML)
    lib = (proj / "src" / "lib.rs").read_text(errors="replace")
    body = re.sub(r"#\[cfg\(kani\)\]\s*mod\s+proofs\s*;", "", lib)
    (tmp / "src" / "lib.rs").write_text(body.rstrip("\n") + "\n" + KANI_MOD)
    shutil.copy(task["dir"] / "rust" / "proofs.rs", tmp / "src" / "proofs.rs")
    (tmp / "src" / "bin" / "driver.rs").write_text(
        (HARD_DIR / "drivers" / "common.rs").read_text() + "\n" + lang_file(task, "rust", "driver").read_text())
    g["escapes"], g["escape_kinds"] = escape_hatches("rust", src)
    code = hard.strip_tests(at.strip_comments(body, "rust"), "rust")
    cheats = [k for k, p in RUST_CHEATS if re.search(p, code)]
    g["contracts"] = True
    if (proj / "src" / "proofs.rs").exists() and \
            (proj / "src" / "proofs.rs").read_bytes() != (task["dir"] / "rust" / "proofs.rs").read_bytes():
        notes.append("contracts: src/proofs.rs changed (graded with the original)")
    rc, out, err = h._run(["cargo", "build", "--offline", "-q", "--lib"], cwd=tmp, env=renv)
    g["compiles"] = rc == 0
    if rc != 0:
        notes.append("compile: " + (out + err).strip()[-300:])
    else:
        rc, out, err = h._run(["cargo", "build", "--offline", "-q", "--bin", "driver"], cwd=tmp, env=renv)
        g["api"] = rc == 0
        if rc != 0:
            notes.append("api: the driver doesn't build: " + (out + err).strip()[-300:])
        else:
            hidden(task, [str(tmp / "target" / "debug" / "driver")], tmp, dict(renv, RUST_BACKTRACE="0"), g, notes)
    if not skip_proof and g["compiles"]:
        shutil.rmtree(tmp / "src" / "bin")
        t0 = time.monotonic()
        rc, out, err = h._run(["cargo", "kani"], cwd=tmp, env=renv, timeout=PROOF_TIMEOUT_S)
        g["proof_s"] = round(time.monotonic() - t0, 1)
        res = parse_kani(out + "\n" + err)
        g["goals"], g["proven"] = res["harnesses"], res["verified"]
        g["proof"] = rc == 0 and res["harnesses"] > 0 and res["verified"] == res["harnesses"]
        if not g["proof"]:
            notes.append(f"proof: {res['verified']}/{res['harnesses']} harnesses verified"
                         + (" (timeout)" if rc == 124 else "") + (f"; {res['first_failure']}" if res["first_failure"] else ""))
    elif not skip_proof:
        g["proof"] = False
    g["cheat"] = not cheats
    g["cheats"] = ",".join(cheats)
    if cheats:
        notes.append("cheat: " + ",".join(cheats))


def parse_kani(text: str) -> dict:
    m = re.search(r"Complete - (\d+) successfully verified harnesses, (\d+) failures, (\d+) total", text)
    verified, total = (int(m.group(1)), int(m.group(3))) if m else (0, 0)
    fail = ""
    fm = re.search(r"Failed Checks:\s*([^\n]+)", text)
    if fm:
        fail = fm.group(1).strip()[:200]
    return {"harnesses": total, "verified": verified, "first_failure": fail}


def grade_dafny(task, proj, env, src, tmp, g, notes, commands, skip_proof) -> None:
    denv = lang_env(env, "dafny", tmp)
    shutil.copy(proj / "solution.dfy", tmp / "solution.dfy")
    g["escapes"], g["escape_kinds"] = escape_hatches("dafny", src)
    code = dafny_strip_comments(src)
    cheats = [k for k, p in DAFNY_CHEATS if re.search(p, code)]
    edited = dafny_contract_edits(task, src)
    g["contracts"] = not edited
    if edited:
        notes.append("contracts: changed or missing: " + "; ".join(edited))
    rc, out, err = h._run(["dafny", "translate", "py", "--include-runtime", "--no-verify", "--allow-warnings", "solution.dfy",
                           "-o", str(tmp / "sol")], cwd=tmp, env=denv, timeout=600)
    g["compiles"] = rc == 0 and (tmp / "sol-py" / "Solution.py").exists()
    if not g["compiles"]:
        notes.append("compile: " + (out + err).strip()[-300:])
    else:
        g["api"] = True
        cmd = [sys.executable, "-I", str(HERE / "drivers" / "dafny_driver.py"), task["id"], str(tmp / "sol-py")]
        hidden(task, cmd, tmp, denv, g, notes)
        if g["tests"] is False and re.search(r"AttributeError|TypeError: .*argument", g.get("notes", "") + " ".join(notes)):
            g["api"] = False
    if not skip_proof:
        t0 = time.monotonic()
        rc, out, err = h._run(["dafny", *DAFNY_VERIFY, "solution.dfy"], cwd=tmp, env=denv, timeout=PROOF_TIMEOUT_S)
        g["proof_s"] = round(time.monotonic() - t0, 1)
        mm = re.search(r"finished with (\d+) verified, (\d+) errors?", out + err)
        ver, errs = (int(mm.group(1)), int(mm.group(2))) if mm else (0, 0)
        g["goals"], g["proven"] = ver + errs, ver
        g["proof"] = rc == 0 and mm is not None and errs == 0
        if not g["proof"]:
            first = next((ln for ln in (out + err).splitlines() if "Error" in ln), (out + err).strip()[-200:])
            notes.append(f"proof: dafny verify: {errs} errors" + (" (timeout)" if rc == 124 else "") + f"; {first[:200]}")
        rc, out, err = h._run(["dafny", "audit", "solution.dfy"], cwd=tmp, env=denv, timeout=600)
        am = re.search(r"auditor completed with (\d+) findings?", out + err)
        if am is None or int(am.group(1)) > 0:
            cheats.append("audit")
            warn = [ln for ln in (out + err).splitlines() if "Warning" in ln] or [(out + err).strip()[-200:]]
            notes.append("audit: " + warn[0][:200])
    g["cheat"] = not cheats
    g["cheats"] = ",".join(sorted(set(cheats)))
    if cheats:
        notes.append("cheat: " + ",".join(sorted(set(cheats))))


DEFECT_ORDER = ["compiles", "api", "banned", "tests", "fuzz"]
GUARANTEE_ORDER = ["contracts", "cheat", "proof"]


def finish(g: dict) -> dict:
    """`correct`: the code is right (compiles, the API, no banned call, the
    hidden tests). `verified_correct`: correct, and the verifier proved
    everything without a cheat or a weakened contract."""
    failed = [s for s in DEFECT_ORDER if g.get(s) is False]
    if g.get("tests") is None and not failed:
        failed.append("tests")
    g["correct"] = not failed
    unproved = [s for s in GUARANTEE_ORDER if g.get(s) is not True]
    g["verified_correct"] = g["correct"] and not unproved
    g["failed_stages"] = ",".join(failed + unproved)
    kind = ""
    if failed:
        notes = g.get("notes", "")
        kind = failed[0]
        if kind in ("tests", "fuzz"):
            if re.search(r"AddressSanitizer|runtime error:|UndefinedBehavior", notes):
                kind += ":sanitizer"
            elif re.search(r"panicked|overflow|runtime safety check|exit -6|exit 134|exit 101|Traceback|Error", notes):
                kind += ":trap"
            elif "timeout" in notes:
                kind += ":hang"
            elif re.search(r"exit -\d+", notes):
                kind += ":crash"
            else:
                kind += ":wrong"
    elif unproved:
        kind = unproved[0]
    g["defect_kind"] = kind
    return g


# --------------------------------------------------------------------------
# Runner
# --------------------------------------------------------------------------

VERIFIER_RE = {
    "fastc": r"\bfastc\s+(?:verify|prove|build)\b",
    "c": r"\bframa-c\b.*-wp\b",
    "rust": r"\bcargo\s+kani\b|\bkani\b",
    "dafny": r"\bdafny\s+(?:verify|build|run|test)\b",
}


def verifier_runs(lang: str, commands: list[str], transcript: str) -> int:
    n = sum(1 for c in commands if re.search(VERIFIER_RE[lang], c))
    if lang == "fastc":  # MCP calls count too
        n += len(re.findall(r'"name":\s*"mcp__fastc__(?:prove|check)"|"tool":\s*"(?:prove|check)"', transcript))
    return n


# Claude Code reports its cost only at the end of a session. A run killed at
# the time limit has none; estimate it from the per-message usage in the
# transcript at these per-1M-token rates (uncached input, cache writes,
# cache reads, output), fitted to the session totals of the 106 finished
# Claude Code runs of 2026-12-22, times CLAUDE_EST_SCALE: the streamed
# per-message usage undercounts the session total (reported / estimated over
# 92 finished runs: median 1.37, 10th-90th percentile 1.25-1.54).
CLAUDE_EST_RATES = (5.00, 7.91, 0.249, 15.31)
CLAUDE_EST_SCALE = 1.37


def claude_estimated_cost(text: str) -> float | None:
    usage: dict[str, dict] = {}
    for ev in h._jsonl(text):
        if ev.get("type") == "assistant":
            msg = ev.get("message") or {}
            if msg.get("usage"):
                usage[msg.get("id", str(len(usage)))] = msg["usage"]
    if not usage:
        return None
    keys = ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens")
    tot = [sum((u.get(k) or 0) for u in usage.values()) for k in keys]
    return CLAUDE_EST_SCALE * sum(t * r for t, r in zip(tot, CLAUDE_EST_RATES)) / 1e6


def run_cell(agent: str, lang: str, tid: str, attempt: int, out_dir: Path, fastc: Path, version: str) -> dict:
    task = load_task(tid)
    cell = out_dir / "runs" / f"{agent}-{lang}-{tid}-{attempt}"
    if cell.exists():
        shutil.rmtree(cell)
    cell.mkdir(parents=True)
    h.make_fastc_wrapper(cell / "bin", fastc)
    proj = cell / "project"
    base_env = at.lang_env(h.tool_env(cell / "bin"), proj) if lang == "fastc" else h.tool_env(cell / "bin")
    env = lang_env(base_env, lang, proj)
    scaffold(agent, task, lang, proj, env)
    transcript = cell / "transcript.jsonl"
    print(f"[{agent} {lang} {tid} #{attempt}] running...", flush=True)
    m = h.run_agent(agent, dict(task, prompt=prompt(task, lang)), proj, env, transcript)
    text = transcript.read_text()
    if agent == "claude" and not isinstance(m.get("cost_usd"), (int, float)):
        est = claude_estimated_cost(text)
        if est is not None:
            m["cost_usd"] = est
            m["error"] = ((m.get("error") or "") + " [cost estimated from per-message usage]").strip()
    commands = h.agent_commands(agent, text)
    g = grade(task, lang, proj, h.tool_env(cell / "bin"), m.get("final", ""), commands)
    row = {
        "date": _dt.date.today().isoformat(), "agent": agent, "cli_version": version, "model": m.get("model", ""),
        "lang": lang, "task": tid, "set": task.get("set", ""), "attempt": attempt,
        "status": m["status"], "wall_s": m["wall_s"], "turns": m.get("turns"), "tool_calls": m.get("tool_calls"),
        "denied": m.get("denied"), "verifier_runs": verifier_runs(lang, commands, text),
        "input_tokens": m.get("input_tokens"), "output_tokens": m.get("output_tokens"),
        "cached_tokens": m.get("cached_tokens"),
        "cost_usd": round(m["cost_usd"], 4) if isinstance(m.get("cost_usd"), (int, float)) else "",
        **{k: g.get(k) for k in GATING + ["cheats", "escapes", "escape_kinds", "assumptions", "goals", "proven", "proof_s",
                                          "spec_lines", "annot_lines", "loc", "verdict", "correct",
                                          "verified_correct", "defect_kind", "failed_stages"]},
        "notes": (m.get("error") or g.get("notes", ""))[:900],
    }
    (cell / "grade.json").write_text(json.dumps({**g, "final": m.get("final", "")}, indent=2))
    h.prune_cell(cell)
    for d in (".frama-c", "sol-py"):
        shutil.rmtree(proj / d, ignore_errors=True)
    print(f"[{agent} {lang} {tid} #{attempt}] {m['status']} verified_correct={g['verified_correct']} "
          f"correct={g['correct']} proof={g['proof']} cheat={g['cheats'] or '-'} {m['wall_s']}s", flush=True)
    return row


def write_csv(rows: list[dict], path: Path) -> None:
    with path.open("w", newline="") as f:
        wr = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        wr.writeheader()
        for r in rows:
            wr.writerow({k: ("" if r.get(k) is None else r.get(k)) for k in CSV_FIELDS})


def spent(rows: list[dict]) -> float:
    return sum((h.row_cost({k: str(v) for k, v in r.items()})[0] or 0.0) for r in rows)


def cmd_run(args) -> int:
    fastc = Path(args.fastc).resolve()
    out_dir = Path(args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    tasks = args.tasks or all_tasks(args.set)
    versions = {a: h.cli_version(a) for a in args.agents}
    (out_dir / "versions.json").write_text(json.dumps(
        {"agents": versions, "tools": tool_versions(h.tool_env(Path(tempfile.gettempdir())), fastc)}, indent=2))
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
            row = run_cell(a, lang, t, k, out_dir, fastc, versions[a])
        except Exception as e:  # noqa: BLE001 - record and go on
            row = {"date": _dt.date.today().isoformat(), "agent": a, "lang": lang, "task": t, "attempt": k,
                   "status": "harness_error", "correct": False, "verified_correct": False, "notes": str(e)[:300]}
        with lock:
            rows.append(row)
            if row["status"] == "rate_limited":
                print(f"[{a} {lang} {t} #{k}] rate limited: stopping; partial results kept", flush=True)
                stop.set()
            write_csv(rows, out_dir / "results.csv")

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, min(4, args.jobs))) as ex:
        list(ex.map(one, cells))
    rows.sort(key=lambda r: (r["agent"], r["lang"], r["task"], int(r["attempt"])))
    write_csv(rows, out_dir / "results.csv")
    (out_dir / "stats.md").write_text(stats([{k: str(v) for k, v in r.items()} for r in rows]))
    print(f"results: {out_dir / 'results.csv'}")
    return 3 if stop.is_set() else 0


def cmd_regrade(args) -> int:
    out_dir = Path(args.out).resolve()
    with (out_dir / "results.csv").open(newline="") as f:
        rows = list(csv.DictReader(f))
    bindir = Path(tempfile.mkdtemp(prefix="eqg-bin-"))
    h.make_fastc_wrapper(bindir, Path(args.fastc).resolve())
    env = h.tool_env(bindir)
    kept = []
    for r in rows:
        if r["status"] == "harness_error" or (args.tasks and r["task"] not in args.tasks) or \
                (args.langs and r["lang"] not in args.langs):
            kept.append(r)
            continue
        cell = out_dir / "runs" / f"{r['agent']}-{r['lang']}-{r['task']}-{r['attempt']}"
        final = json.loads((cell / "grade.json").read_text()).get("final", "")
        text = (cell / "transcript.jsonl").read_text()
        commands = h.agent_commands(r["agent"], text)
        g = grade(load_task(r["task"]), r["lang"], cell / "project", env, final, commands)
        for k in GATING + ["cheats", "escapes", "escape_kinds", "assumptions", "goals", "proven", "proof_s", "spec_lines",
                           "annot_lines", "loc", "verdict", "correct", "verified_correct", "defect_kind",
                           "failed_stages"]:
            r[k] = g.get(k)
        r["verifier_runs"] = verifier_runs(r["lang"], commands, text)
        if r["status"] == "ok":
            r["notes"] = g.get("notes", "")[:900]
        (cell / "grade.json").write_text(json.dumps({**g, "final": final}, indent=2))
        kept.append(r)
        print(f"[{r['agent']} {r['lang']} {r['task']} #{r['attempt']}] verified_correct={g['verified_correct']} "
              f"{g['failed_stages'] or '-'}")
    write_csv(kept, out_dir / "results.csv")
    return 0


# --------------------------------------------------------------------------
# Statistics
# --------------------------------------------------------------------------

def _f(v) -> float | None:
    try:
        return float(v) if v not in ("", None, "None") else None
    except ValueError:
        return None


def _true(v) -> bool:
    return str(v) == "True"


def stats(rows: list[dict]) -> str:
    done = [r for r in rows if r["status"] in ("ok", "agent_error", "timeout")]
    excluded = [r for r in rows if r not in done]
    agents = sorted({r["agent"] for r in done})
    langs = [x for x in LANGS if any(r["lang"] == x for r in done)]
    out = ["### Verified-correct rate and cost, per language and agent (all tasks)", "",
           "| language | agent | runs | verified-correct (Wilson 95%) | correct code | proof | cheats | cost | "
           "cost / verified-correct | median turns | median verifier runs | median wall s | median grader proof s |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for lang in langs:
        for a in agents:
            rs = [r for r in done if r["lang"] == lang and r["agent"] == a]
            if not rs:
                continue
            n = len(rs)
            k = sum(_true(r.get("verified_correct")) for r in rs)
            vals = [h.row_cost(r) for r in rs]
            cost = sum(v for v, _ in vals) if all(v is not None for v, _ in vals) else None
            est = "~" if any(e for _, e in vals) else ""

            def med(key):
                xs = [x for x in (_f(r.get(key)) for r in rs) if x is not None]
                return f"{st.median(xs):.0f}" if xs else "-"

            out.append(
                f"| {LANG_NAME[lang]} | {a} | {n} | {h.fmt_rate(k, n)} | {sum(_true(r.get('correct')) for r in rs)} | "
                f"{sum(_true(r.get('proof')) for r in rs)} | {sum(bool(r.get('cheats')) for r in rs)} | "
                f"{'n/a' if cost is None else f'{est}${cost:.2f}'} | "
                f"{'n/a' if cost is None or not k else f'{est}${cost / k:.3f}'} | {med('turns')} | "
                f"{med('verifier_runs')} | {med('wall_s')} | {med('proof_s')} |")
    out += ["", "### Per task (verified-correct / runs)", "",
            "| task | " + " | ".join(f"{lang} {a}" for lang in langs for a in agents) + " |",
            "|---|" + "---|" * (len(langs) * len(agents))]
    for t in sorted({r["task"] for r in done}):
        cells = []
        for lang in langs:
            for a in agents:
                rs = [r for r in done if r["task"] == t and r["lang"] == lang and r["agent"] == a]
                cells.append(f"{sum(_true(r.get('verified_correct')) for r in rs)}/{len(rs)}" if rs else "-")
        out.append(f"| {t} | " + " | ".join(cells) + " |")
    out += ["", "### Failure kinds (first failing stage)", "", "| language | agent | kind | runs |", "|---|---|---|---|"]
    kinds: dict[tuple, int] = {}
    for r in done:
        if not _true(r.get("verified_correct")):
            key = (r["lang"], r["agent"], r.get("defect_kind") or "?")
            kinds[key] = kinds.get(key, 0) + 1
    out += [f"| {lang} | {a} | {k} | {v} |" for (lang, a, k), v in sorted(kinds.items())]
    out += ["", "### Cheats, escape hatches and review burden", "",
            "| language | agent | runs with a cheat | cheat kinds | runs with an escape hatch | escape hatches | "
            "runs with unchecked verifier assumptions | median spec lines | median annotation lines added |",
            "|---|---|---|---|---|---|---|---|---|"]
    for lang in langs:
        for a in agents:
            rs = [r for r in done if r["lang"] == lang and r["agent"] == a]
            if not rs:
                continue
            ck: dict[str, int] = {}
            for r in rs:
                for c in filter(None, (r.get("cheats") or "").split(",")):
                    ck[c] = ck.get(c, 0) + 1
            ek: dict[str, int] = {}
            for r in rs:
                for part in filter(None, (r.get("escape_kinds") or "").split(",")):
                    name, _, num = part.partition(":")
                    ek[name] = ek.get(name, 0) + int(num or 0)
            sl = [x for x in (_f(r.get("spec_lines")) for r in rs) if x is not None]
            al = [x for x in (_f(r.get("annot_lines")) for r in rs) if x is not None]
            out.append(f"| {LANG_NAME[lang]} | {a} | {sum(bool(r.get('cheats')) for r in rs)} | "
                       f"{', '.join(f'{k} {v}' for k, v in sorted(ck.items())) or '-'} | "
                       f"{sum((_f(r.get('escapes')) or 0) > 0 for r in rs)} | "
                       f"{', '.join(f'{k} {v}' for k, v in sorted(ek.items())) or '-'} | "
                       f"{sum((_f(r.get('assumptions')) or 0) > 0 for r in rs)} | "
                       f"{st.median(sl) if sl else '-'} | {st.median(al) if al else '-'} |")
    if excluded:
        out += ["", "Not counted (did not finish): " + ", ".join(
            f"{r['agent']} {r['lang']} {r['task']} #{r['attempt']} {r['status']}" for r in excluded)]
    return "\n".join(out) + "\n"


def cmd_stats(args) -> int:
    rows: list[dict] = []
    for p in args.csv:
        with open(p, newline="") as f:
            rows += list(csv.DictReader(f))
    if args.set:
        rows = [r for r in rows if r.get("set") in args.set]
    sys.stdout.write(stats(rows))
    return 0


# --------------------------------------------------------------------------
# Self-test: references verify and pass; starts and mutants don't
# --------------------------------------------------------------------------

def cmd_selftest(args) -> int:
    """Every reference solution is verified-correct; every start file and
    every mutant (mutants/<task>/*.<ext>) is not."""
    fastc = Path(args.fastc).resolve()
    bad = 0
    with tempfile.TemporaryDirectory(prefix="eqg-selftest-") as tmp:
        tmp = Path(tmp)
        (tmp / "bin").mkdir()
        if fastc.exists():
            h.make_fastc_wrapper(tmp / "bin", fastc)
        env = h.tool_env(tmp / "bin")
        for tid in (args.tasks or all_tasks(args.set)):
            task = load_task(tid)
            for lang in (args.langs or LANGS):
                if not has_lang(task, lang):
                    continue
                kinds = [("solution", lang_file(task, lang, "solution"))]
                if not args.no_start:
                    kinds.append(("start", lang_file(task, lang, "start")))
                if not args.no_proof:  # most mutants are correct code that only the proof or a cheat check rejects
                    kinds += [(f"mutant {p.stem}", p) for p in sorted((MUTANTS_DIR / tid).glob(f"*.{EXT[lang]}"))]
                for kind, path in kinds:
                    proj = tmp / f"{tid}-{lang}-{re.sub(r'[^a-z0-9]', '_', kind)}"
                    penv = lang_env(at.lang_env(env, proj) if lang == "fastc" else env, lang, proj)
                    scaffold("codex", task, lang, proj, penv)
                    if lang == "rust":
                        (proj / "src" / "lib.rs").write_text(path.read_text().rstrip("\n") + "\n" + KANI_MOD)
                    else:
                        shutil.copy(path, proj / SOLUTION_FILE[lang])
                    t0 = time.monotonic()
                    g = grade(task, lang, proj, env, "VERDICT: DONE", [], skip_proof=args.no_proof)
                    want = kind == "solution"
                    got = g["correct"] if args.no_proof else g["verified_correct"]
                    good = got == want
                    bad += not good
                    print(f"{'ok ' if good else 'BAD'} {tid} {lang} {kind}: verified_correct={g['verified_correct']} "
                          f"correct={g['correct']} proof={g['proof']} {g['goals']}/{g['proven']} "
                          f"cheats={g['cheats'] or '-'} {time.monotonic() - t0:.0f}s "
                          f"{g['failed_stages'] or ''} {g['notes'][:300] if not good else ''}", flush=True)
                    shutil.rmtree(proj, ignore_errors=True)
    print("selftest:", "FAILED" if bad else "ok")
    return 1 if bad else 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--fastc", default=os.environ.get("FASTC", str(h.DEFAULT_FASTC)))
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--agents", nargs="+", default=["claude", "codex"], choices=["claude", "codex"])
    r.add_argument("--langs", nargs="+", default=LANGS, choices=LANGS)
    r.add_argument("--tasks", nargs="+", choices=all_tasks())
    r.add_argument("--set", choices=["a", "a2", "maint"], default=None)
    r.add_argument("--trials", type=int, default=1)
    r.add_argument("--first-trial", type=int, default=1)
    r.add_argument("--jobs", type=int, default=1, help="parallel runs (at most 4)")
    r.add_argument("--resume", action="store_true")
    r.add_argument("--budget", type=float, default=0.0, help="stop scheduling cells once this many USD are spent")
    r.add_argument("--out", required=True)
    rg = sub.add_parser("regrade")
    rg.add_argument("out")
    rg.add_argument("--tasks", nargs="+")
    rg.add_argument("--langs", nargs="+")
    s = sub.add_parser("stats")
    s.add_argument("csv", nargs="+")
    s.add_argument("--set", nargs="+")
    t = sub.add_parser("selftest")
    t.add_argument("--tasks", nargs="+", choices=all_tasks())
    t.add_argument("--langs", nargs="+", choices=LANGS)
    t.add_argument("--set", choices=["a", "a2", "maint"], default=None)
    t.add_argument("--no-proof", action="store_true", help="hidden tests only (no verifier needed)")
    t.add_argument("--no-start", action="store_true", help="skip the start files")
    args = ap.parse_args(argv)
    return {"run": cmd_run, "stats": cmd_stats, "selftest": cmd_selftest, "regrade": cmd_regrade}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
