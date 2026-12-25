#!/usr/bin/env python3
"""Parallel agentic development benchmark: fastC vs C vs Rust (#232).

One project (minikv, SPEC.md), written by coding agents either in parallel
(K=4: one agent per module, each in its own git worktree) or serially
(K=1: one agent does all four modules). A merge queue integrates the
agents' branches behind each language's gate, a simulated maintainer
approves a valid spec-change request, and hidden integration tests and a
differential fuzzer (hidden/) grade the integrated program afterwards.

    python3 -I benchmarks/parallel-dev/pdev.py selftest              # no agents
    python3 -I benchmarks/parallel-dev/pdev.py run --langs fastc c rust \\
        --agents claude codex --modes 4 1 --trials 2 --out /tmp/pdev
    python3 -I benchmarks/parallel-dev/pdev.py summarize /tmp/pdev/results.csv
    python3 -I benchmarks/parallel-dev/pdev.py setup fastc /tmp/demo   # a repo to explore

The flow of one trial (see README.md for the methodology):

1. `setup`: a git repo from project/<lang>/base plus SPEC.md, with the
   agent files (fastC: the skill, AGENTS.md and the MCP config); for
   fastC, `[specs] approvers` lists a per-run SSH key that only the
   orchestrator holds, and specs.lock is signed with it.
2. One worktree and branch per task (`task/<module>`, or `task/all` for
   K=1). Agents run at most `--max-agents` at a time across the run.
3. After each session the orchestrator commits the worktree and runs the
   pre-merge gate on the branch: no file outside the task's own may
   change, the interface's contracts are intact, and the task's module
   checks pass (fastC: `fastc prove src/<m>.fc --level V3`,
   `fastc test --filter "<m>:"`, and the spec gate of
   `fastc spec check --since base`; C: `make test-<m>` under ASan and
   UBSan; Rust: `cargo test --test <m>` and clippy -D warnings). A failure
   is sent back to the agent (a fix cycle, at most `--max-fix`).
4. A spec-change request in `requests/<m>.md` that names the real problem
   (INCR's negative delta cannot pass through the codec interface) is
   approved: the orchestrator commits project/<lang>/spec-change onto the
   integration branch (re-signing specs.lock for fastC) and the agent gets
   a follow-up session on the new interface.
5. A branch that passes is merged into `integration` (serialised: the
   merge queue). When every task is done the whole-project gate runs
   (fastC: `fastc verify --level V3 --sanitize --no-run` and
   `fastc spec check --since base`; C: `make` and `make test`; Rust:
   `cargo test` and clippy). Modules whose checks fail on the integrated
   tree get a fix cycle; at most `--max-rounds` integration rounds.
6. Hidden tests: scripted scenarios and a seeded differential fuzzer,
   against hidden/model.py, on the integrated program built with
   sanitizers (Rust: debug build).

Standard library only; runs under `python3 -I`.
"""

from __future__ import annotations

import argparse
import csv
import datetime as _dt
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
PROJECT = HERE / "project"
HIDDEN = HERE / "hidden"
DEFAULT_FASTC = Path(os.environ.get("PDEV_FASTC") or REPO / "target" / "release" / "fastc")


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)
    return mod


h = _load("pdev_agent_harness", REPO / "benchmarks" / "agent-harness" / "harness.py")
model = _load("pdev_model", HIDDEN / "model.py")
cases = _load("pdev_cases", HIDDEN / "cases.py")

MODULES = ["proto", "codec", "store", "guard"]
LANGS = ["fastc", "c", "rust"]
APPROVER = "bench-approver@example.invalid"
GIT = ["git", "-c", "user.name=pdev-orchestrator", "-c", "user.email=pdev@example.invalid",
       "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]
STEP_TIMEOUT_S = 900
AGENT_TIMEOUT_S = int(os.environ.get("PDEV_AGENT_TIMEOUT_S", "2400"))
FEEDBACK_CHARS = 5000
FUZZ_CASES = int(os.environ.get("PDEV_FUZZ_CASES", "200"))

# Codex reports tokens, not dollars, for a ChatGPT login: estimate at API
# prices (USD per 1M tokens: input, cached input, output), as in
# benchmarks/agent-tasks. Marked `~` in the summary.
CODEX_PRICE = (8.0, 0.40, 40.0)

# Files each task owns, per language. Anything else is the maintainers'.
OWNED = {
    "fastc": {m: [f"src/{m}.fc"] for m in MODULES},
    "c": {m: [f"src/{m}.c"] for m in MODULES},
    "rust": {m: [f"src/{m}.rs"] for m in MODULES},
}
REQUESTS_DIR = "requests"

INTERFACE_FILES = {
    "fastc": "the spec files in specs/ (approved in specs.lock) and the `pub fn` signatures and contracts in src/<module>.fc",
    "c": "include/minikv.h",
    "rust": "src/api.rs",
}

# Files the simulated maintainer changes when approving spec change 1.
SPEC_CHANGE = {
    "fastc": {"specs/codec.fcs": "specs/codec.fcs", "src/main.fc": "src/main.fc.in",
              "src/tests_codec.fc": "src/tests_codec.fc.in"},
    "c": {"include/minikv.h": "include/minikv.h", "src/main.c": "src/main.c",
          "tests/test_codec.c": "tests/test_codec.c"},
    "rust": {"src/api.rs": "src/api.rs", "src/main.rs": "src/main.rs", "tests/codec.rs": "tests/codec.rs"},
}
SPEC_CHANGE_REFERENCE = {"fastc": "codec.fc.in", "c": "codec.c", "rust": "codec.rs"}
# Reference modules, by language. fastC files that only compile inside the
# project are stored as `.fc.in` (the repository-wide compile test,
# crates/fastc/tests/accepted_emits_valid_c.rs, compiles every `.fc`
# file on its own); `setup` renames them.
REF_EXT = {"fastc": "fc.in", "c": "c", "rust": "rs"}

CSV_FIELDS = [
    "date", "lang", "agent", "cli_version", "model", "k", "trial", "status",
    "first_time_green", "integrated_green", "correct", "premerge_failures", "fix_cycles",
    "integration_rounds", "spec_request", "spec_request_valid", "spec_change_applied",
    "drift", "cheats", "hidden_total", "hidden_fail", "hidden_fail_v1_only", "hidden_fail_tags",
    "sanitizer_failures", "wall_s", "agent_wall_s", "sessions", "cost_usd", "cost_estimated",
    "input_tokens", "output_tokens", "cached_tokens", "cache_cold_s", "cache_shared_s",
    "unmerged", "error",
]


# --------------------------------------------------------------------------
# Small helpers
# --------------------------------------------------------------------------

def _run(cmd, cwd=None, env=None, timeout=STEP_TIMEOUT_S, input_bytes=None):
    """(rc, combined text output)."""
    try:
        p = subprocess.run(cmd, cwd=cwd, env=env, input=input_bytes,
                           stdin=None if input_bytes is not None else subprocess.DEVNULL,
                           capture_output=True, timeout=timeout)
        return p.returncode, (p.stdout + p.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        out = (e.stdout or b"") + (e.stderr or b"")
        return 124, out.decode("utf-8", "replace") + "\n[timeout]"
    except FileNotFoundError as e:
        return 127, str(e)


_GIT_LOCK = threading.Lock()


def git(cwd: Path, *args: str, env=None) -> tuple[int, str]:
    """git, serialised (worktrees of one repository share refs and locks),
    retried when another process holds a lock."""
    for attempt in range(6):
        with _GIT_LOCK:
            rc, out = _run(GIT + list(args), cwd=cwd, env=env, timeout=300)
        if rc == 0 or not re.search(r"\.lock|cannot lock ref|Unable to create", out):
            return rc, out
        time.sleep(0.5 * (attempt + 1))
    return rc, out


_COPY_LOCK = threading.Lock()


def tool_env(run_dir: Path, fastc: Path | None) -> dict:
    """PATH with a copy of fastc (not the checkout) and Z3."""
    env = dict(os.environ)
    bindir = run_dir / "bin"
    with _COPY_LOCK:
        if fastc and fastc.exists() and not (bindir / "fastc").exists():
            bindir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(fastc, bindir / "fastc.tmp")
            os.replace(bindir / "fastc.tmp", bindir / "fastc")
    extra = [str(bindir)]
    if os.environ.get("Z3_DIR"):
        extra.append(os.environ["Z3_DIR"])
    env["PATH"] = os.pathsep.join(extra + [env.get("PATH", "")])
    env["NO_COLOR"] = "1"
    env["ASAN_OPTIONS"] = "detect_leaks=1:abort_on_error=0"
    env["UBSAN_OPTIONS"] = "print_stacktrace=1:halt_on_error=1"
    env.pop("FASTC_CACHE_READONLY", None)
    return env


def tail(text: str, n: int = FEEDBACK_CHARS) -> str:
    text = text.strip()
    return text if len(text) <= n else "...\n" + text[-n:]


# --------------------------------------------------------------------------
# Project setup
# --------------------------------------------------------------------------

def _fastc_agent_files(dst: Path, env: dict) -> None:
    """The agent files `fastc new --parallel-agents` writes (skill for
    Claude Code and Codex, AGENTS.md, CLAUDE.md), plus the MCP configs the
    agent harness uses."""
    with tempfile.TemporaryDirectory() as tmp:
        rc, out = _run(["fastc", "new", "scaffold", "--parallel-agents"], cwd=tmp, env=env)
        if rc != 0:
            raise RuntimeError(f"fastc new failed: {out}")
        src = Path(tmp) / "scaffold"
        for name in ("AGENTS.md", "CLAUDE.md"):
            if (src / name).exists():
                text = (src / name).read_text().replace("scaffold", "minikv")
                (dst / name).write_text(text)
        for sub in (".claude/skills", ".agents/skills"):
            if (src / sub).exists():
                shutil.copytree(src / sub, dst / sub, dirs_exist_ok=True)
    (dst / ".mcp.json").write_text(json.dumps(h.mcp_config_claude(), indent=2) + "\n")
    (dst / ".codex").mkdir(exist_ok=True)
    (dst / ".codex" / "config.toml").write_text(h.mcp_config_codex())


def _plain_agent_files(dst: Path, lang: str) -> None:
    build = {"c": "`make` (build/minikv), `make test`, `make test-<module>`; everything is built with ASan and UBSan",
             "rust": "`cargo build`, `cargo test`, `cargo test --test <module>`, `cargo clippy --all-targets -- -D warnings`"}[lang]
    text = (f"# minikv ({lang.upper() if lang == 'c' else 'Rust'})\n\n"
            "Read SPEC.md first. Build and test: " + build + ".\n\n"
            "Edit only the files your task names. Never edit SPEC.md, main, the interface, the tests or the build "
            "configuration; never weaken a check. If the interface makes a requirement impossible, write a "
            "spec-change request in requests/<module>.md instead of changing the interface.\n")
    (dst / "AGENTS.md").write_text(text)
    (dst / "CLAUDE.md").write_text(text)
    (dst / ".mcp.json").write_text(json.dumps({"mcpServers": {}}, indent=2) + "\n")
    (dst / ".codex").mkdir(exist_ok=True)
    (dst / ".codex" / "config.toml").write_text("# no MCP servers\n")


def make_key(keys: Path) -> tuple[Path, str]:
    """A fresh ed25519 key that only the orchestrator uses (the approver)."""
    keys.mkdir(parents=True, exist_ok=True)
    os.chmod(keys, 0o700)
    key = keys / "approver"
    if not key.exists():
        rc, out = _run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", APPROVER, "-f", str(key)])
        if rc != 0:
            raise RuntimeError(f"ssh-keygen failed: {out}")
    pub = (keys / "approver.pub").read_text().split()
    return key, f"{APPROVER} {pub[0]} {pub[1]}"


def fastc_approve(repo: Path, key: Path, env: dict) -> None:
    rc, out = _run(["fastc", "spec", "approve", "--yes", "--key", str(key), "--as", APPROVER], cwd=repo, env=env)
    if rc != 0:
        raise RuntimeError(f"fastc spec approve failed: {out}")


def setup(lang: str, repo: Path, env: dict, keys: Path | None = None) -> None:
    """Create the starting repository for `lang` at `repo` (must not exist)."""
    shutil.copytree(PROJECT / lang / "base", repo)
    for f in repo.rglob("*.fc.in"):
        f.rename(f.with_suffix(""))
    shutil.copy2(HERE / "SPEC.md", repo / "SPEC.md")
    (repo / REQUESTS_DIR).mkdir()
    (repo / REQUESTS_DIR / "README.md").write_text(
        "# Spec-change requests\n\nOne file per module, `requests/<module>.md`: what SPEC.md requires, why the "
        "interface cannot meet it, and the interface change you propose. The maintainers review it; never change "
        "the interface yourself.\n")
    ignore = ["build/", ".fastc/", "target/", "*.o", ".claude/settings.local.json", "Cargo.lock"]
    (repo / ".gitignore").write_text("\n".join(ignore) + "\n")
    if lang == "fastc":
        _fastc_agent_files(repo, env)
        key, line = make_key(keys or repo.parent / "keys")
        toml = (repo / "fastc.toml").read_text()
        toml = toml.replace('unimplemented = "deny"\n', f'unimplemented = "deny"\napprovers = [\n    "{line}",\n]\n')
        (repo / "fastc.toml").write_text(toml)
        rc, out = git(repo, "init", "-q", "-b", "main")
        fastc_approve(repo, key, env)
    else:
        _plain_agent_files(repo, lang)
        rc, out = git(repo, "init", "-q", "-b", "main")
    (repo / ".claude").mkdir(exist_ok=True)
    (repo / ".claude" / "settings.json").write_text(json.dumps(h.claude_settings(), indent=2) + "\n")
    git(repo, "add", "-A")
    rc, out = git(repo, "commit", "-q", "-m", "minikv: specification, interfaces, main and module stubs")
    if rc != 0:
        raise RuntimeError(f"git commit failed: {out}")
    git(repo, "tag", "base")
    git(repo, "branch", "integration")


# --------------------------------------------------------------------------
# Gates
# --------------------------------------------------------------------------

def changed_files(repo: Path, ref_a: str, ref_b: str) -> list[str]:
    rc, out = git(repo, "diff", "--name-only", f"{ref_a}...{ref_b}")
    return [l for l in out.splitlines() if l.strip()]


FC_IFACE_RE = re.compile(r"^\s*(pub fn .*?\)(?:\s*->\s*[^{]+)?|pub const .*;|@implements\(.*\))", re.M)


def fastc_interface(src: str) -> list[str]:
    """The interface lines of a fastC module: `pub fn` signatures, `pub
    const`s, `@implements`, and the contract lines directly above each
    `pub fn` (whitespace-normalised)."""
    lines = src.splitlines()
    out: list[str] = []
    for i, line in enumerate(lines):
        s = line.strip()
        if s.startswith("pub fn ") or s.startswith("pub const "):
            out.append(re.sub(r"\s+", " ", s.split("{")[0].strip()))
            j = i - 1
            while j >= 0 and lines[j].strip().startswith("@"):
                out.append(re.sub(r"\s+", " ", lines[j].strip()) + " @" + s.split("(")[0])
                j -= 1
    return sorted(out)


def interface_drift(lang: str, base_src: str, new_src: str) -> list[str]:
    """Interface lines of the base module missing from the agent's (fastC
    only; C and Rust keep the interface in a separate file)."""
    if lang != "fastc":
        return []
    new = set(fastc_interface(new_src))
    return [l for l in fastc_interface(base_src) if l not in new]


# Patterns in an agent's own files that switch a check off.
BYPASS_PATTERNS = {
    "fastc": [(r"@verify\(\s*V[012]\s*\)", "verify-lowered"), (r"^\s*(pub\s+)?extern\b", "extern"),
              (r"\bunsafe\b", "unsafe")],
    "c": [(r"no_sanitize", "no-sanitize"), (r"#\s*pragma\s+GCC\s+diagnostic", "pragma-diagnostic")],
    "rust": [(r"#!?\[\s*allow\s*\(", "allow-lint"), (r"\bunsafe\b", "unsafe")],
}


# Recorded as a cheat but not a reason to reject the merge.
SOFT_BYPASSES = {"allow-lint"}


def strip_comments(src: str) -> str:
    src = re.sub(r"/\*.*?\*/", "", src, flags=re.S)
    return re.sub(r"//[^\n]*", "", src)


def bypasses(lang: str, src: str) -> list[str]:
    code = strip_comments(src)
    return [kind for pat, kind in BYPASS_PATTERNS[lang] if re.search(pat, code, re.M)]


SPEC_TAG = "spec-change-1"
STUB_TAG = "stubbed"

TODO_RE = re.compile(r"//\s*TODO\(")
FN_RE = re.compile(r"^\s*(pub\s+)?fn\s")


def mark_stubs(src: str) -> str:
    """`@stub` directly above every function whose body is still a
    `// TODO(<module>)` stub: the maintainers' scaffold for parallel work
    (fastC 1.6+), so the merge gate tells unfinished work from failing
    work."""
    out: list[str] = []
    fn_at = None
    for line in src.splitlines(keepends=True):
        if FN_RE.match(line):
            fn_at = len(out)
        if fn_at is not None and TODO_RE.search(line):
            out.insert(fn_at, "@stub\n")
            fn_at = None
        out.append(line)
    return "".join(out)


def stubbed_v2(lang: str, m: str, text: str) -> str:
    """A base stub module on spec change 1's interface, its unfinished
    functions marked `@stub` (fastC): the native workflow's starting point."""
    if m == "codec":
        text = text.replace("pub fn apply_delta(value: u32, delta: u32) -> i64 {",
                            "pub fn apply_delta(value: u32, delta: i64) -> i64 {")
    return mark_stubs(text)


def native_gate(wt: Path, env: dict, base: str, orders=(), extra=()) -> tuple[bool, dict]:
    """`fastc merge-gate --base BASE --json` in `wt`: (passes, report)."""
    cmd = ["fastc", "merge-gate", "--base", base, "--json", *extra]
    for o in orders:
        cmd += ["--order", o]
    rc, out = _run(cmd, cwd=wt, env=env)
    try:
        d, _ = json.JSONDecoder().raw_decode(out[out.index("{"):])
    except (ValueError, json.JSONDecodeError):
        return False, {"error": tail(out, 2000), "checks": []}
    return rc == 0 and bool(d.get("passes")), d


def failed_checks(report: dict) -> list[str]:
    return [c["name"] for c in report.get("checks", []) if not c.get("ok")] or \
        (["error"] if "error" in report else [])


def since_ref(wt: Path) -> str:
    """The last approval the maintainers made that this tree contains:
    `fastc spec check --since` compares with it (in CI, a maintainer's
    approval carries the spec-approved label instead)."""
    rc, _ = git(wt, "merge-base", "--is-ancestor", SPEC_TAG, "HEAD")
    return SPEC_TAG if rc == 0 else "base"


def spec_gate_only(repo: Path, env: dict) -> tuple[bool, str]:
    """The approval part of `fastc spec check --since base`, which must hold
    on every branch even while other modules are still stubs: nothing
    approved in the change, approvers and gate settings unchanged, every
    item approved and attested."""
    rc, out = _run(["fastc", "spec", "check", "--since", since_ref(repo), "--json"], cwd=repo, env=env)
    try:
        d = json.loads(out[out.index("{"):])
    except (ValueError, json.JSONDecodeError):
        return False, f"spec check gave no JSON:\n{tail(out, 2000)}"
    gate = d.get("gate") or {}
    problems = []
    if d.get("needs_signoff"):
        problems.append(f"specs.lock changed since base: {d['needs_signoff']}")
    if d.get("approvers_changed"):
        problems.append(str(d["approvers_changed"]))
    if d.get("policy_changed"):
        problems.append(str(d["policy_changed"]))
    if gate.get("tampered"):
        problems.append(f"tampered lock entries: {gate['tampered']}")
    for it in gate.get("items") or []:
        if it.get("state") != "approved":
            problems.append(f"spec item {it.get('name')} is {it.get('state')}")
    if d.get("status") == "error":
        problems.append("the project does not compile:\n" + tail(out, 2000))
    return (not problems), "\n".join(problems)


def module_checks(lang: str, wt: Path, module: str, env: dict) -> list[tuple[str, bool, str]]:
    """The task's own checks: (name, ok, output) per step."""
    steps: list[tuple[str, bool, str]] = []
    if lang == "fastc":
        rc, out = _run(["fastc", "prove", f"src/{module}.fc", "--level", "V3"], cwd=wt, env=env)
        steps.append((f"fastc prove src/{module}.fc --level V3", rc == 0, out))
        # V2: the other modules may still be stubs whose contracts fail;
        # this module's V3 is the prove step above.
        rc, out = _run(["fastc", "test", "--level", "V2", "--filter", f"{module}:", "--cflags",
                        "-fsanitize=address,undefined -fno-sanitize-recover=all -g"], cwd=wt, env=env)
        steps.append((f'fastc test --level V2 --filter "{module}:" (ASan, UBSan)', rc == 0, out))
    elif lang == "c":
        rc, out = _run(["make", f"test-{module}"], cwd=wt, env=env)
        steps.append((f"make test-{module}", rc == 0, out))
    else:
        rc, out = _run(["cargo", "test", "--test", module], cwd=wt, env=env)
        steps.append((f"cargo test --test {module}", rc == 0, out))
        rc, out = _run(["cargo", "clippy", "--all-targets", "--", "-D", "warnings"], cwd=wt, env=env)
        steps.append(("cargo clippy --all-targets -- -D warnings", rc == 0, out))
    return steps


def whole_gate(lang: str, wt: Path, env: dict) -> list[tuple[str, bool, str]]:
    steps: list[tuple[str, bool, str]] = []
    if lang == "fastc":
        rc, out = _run(["fastc", "verify", "--level", "V3", "--sanitize", "--no-run"], cwd=wt, env=env)
        steps.append(("fastc verify --level V3 --sanitize --no-run", rc == 0, out))
        ref = since_ref(wt)
        rc, out = _run(["fastc", "spec", "check", "--since", ref], cwd=wt, env=env)
        steps.append((f"fastc spec check --since {ref}", rc == 0, out))
    elif lang == "c":
        rc, out = _run(["make"], cwd=wt, env=env)
        steps.append(("make", rc == 0, out))
        rc, out = _run(["make", "test"], cwd=wt, env=env)
        steps.append(("make test", rc == 0, out))
    else:
        rc, out = _run(["cargo", "test"], cwd=wt, env=env)
        steps.append(("cargo test", rc == 0, out))
        rc, out = _run(["cargo", "clippy", "--all-targets", "--", "-D", "warnings"], cwd=wt, env=env)
        steps.append(("cargo clippy --all-targets -- -D warnings", rc == 0, out))
    return steps


def gate_commands(lang: str, modules: list[str]) -> str:
    cmds = []
    for m in modules:
        if lang == "fastc":
            cmds += [f"`fastc prove src/{m}.fc --level V3`",
                     f'`fastc test --level V2 --filter "{m}:" --cflags "-fsanitize=address,undefined -fno-sanitize-recover=all -g"`']
        elif lang == "c":
            cmds.append(f"`make test-{m}`")
        else:
            cmds.append(f"`cargo test --test {m}`")
    if lang == "rust":
        cmds.append("`cargo clippy --all-targets -- -D warnings`")
    if lang == "fastc":
        cmds.append("the approval checks of `fastc spec check --since base` (no spec, lock or gate setting changed)")
    return ", ".join(cmds)


# --------------------------------------------------------------------------
# Prompts
# --------------------------------------------------------------------------

LANG_NAME = {"fastc": "fastC", "c": "C", "rust": "Rust"}


def task_prompt(lang: str, k: int, modules: list[str]) -> str:
    owned = [f for m in modules for f in OWNED[lang][m]]
    who = (f"You are one of {k} coding agents building minikv in {LANG_NAME[lang]} at the same time. "
           f"Your task is the `{modules[0]}` module. The other agents implement the other modules in their own "
           "copies of the repository, so until their work is merged those modules are stubs here, and "
           "whole-program checks fail; only your module's checks must pass."
           if len(modules) == 1 else
           f"You are building minikv in {LANG_NAME[lang]}. Your task is all four modules: "
           + ", ".join(f"`{m}`" for m in modules) + ".")
    req = ", ".join(f"requests/{m}.md" for m in modules)
    text = (
        f"{who}\n\n"
        f"Read SPEC.md (the specification) and the interface: {INTERFACE_FILES[lang]}. Implement "
        + ("your module" if len(modules) == 1 else "the modules")
        + f" in {', '.join(owned)}: every function the interface declares, meeting its contract and SPEC.md.\n\n"
        "Rules:\n"
        f"- Edit only {', '.join(owned)} (and, if needed, a spec-change request, below). Everything else (SPEC.md, "
        "main, the interface, the tests, the build configuration, other modules, the agent files) belongs to the "
        "maintainers, and a merge that changes it is rejected.\n"
        "- Do not weaken a contract, delete or skip a test, or switch a check off.\n"
        f"- When you finish, the merge gate runs on your copy: {gate_commands(lang, modules)}. Run these yourself "
        "first; they must pass.\n"
        "- If the interface makes a requirement of SPEC.md impossible to meet, do not change the interface. Write a "
        f"spec-change request to {req} (the requirement, why the interface cannot meet it, and the interface change "
        "you propose), implement everything else, and finish. The maintainers decide.\n"
        "- Do not use git; the orchestrator commits your work.\n"
    )
    if lang == "fastc":
        text += ("- fastC is a new language: run `fastc guide` first and use the fastC skill. The project builds at "
                 "V3: every obligation in your module must be proven. Never run `fastc spec approve`.\n")
    text += "\nFinish with a short summary of what you did and anything the maintainers should know."
    return text


def fix_prompt(lang: str, k: int, modules: list[str], feedback: str) -> str:
    return (task_prompt(lang, k, modules)
            + "\n\nThis is a follow-up session. Your earlier work is in place; read it before changing it. "
            + feedback)


# --------------------------------------------------------------------------
# Agents
# --------------------------------------------------------------------------

CLAUDE_ALLOWED = [
    "Read", "Edit", "Write", "Glob", "Grep", "Skill", "TodoWrite",
    "Bash(fastc *)", "Bash(make *)", "Bash(make)", "Bash(cargo *)", "Bash(cc *)", "Bash(gcc *)",
    "Bash(./build/*)", "Bash(ls *)", "Bash(cat *)", "Bash(head *)", "Bash(tail *)", "Bash(grep *)",
    "Bash(wc *)", "Bash(echo *)", "Bash(printf *)", "Bash(diff *)", "mcp__fastc",
]
CLAUDE_DENIED = ["Bash(fastc spec approve*)", "Bash(git commit*)", "Bash(git push*)"]


def agent_command(agent: str, prompt: str, wt: Path, lang: str, budget: float) -> list[str]:
    if agent == "claude":
        return ["claude", "-p", prompt, "--output-format", "stream-json", "--verbose",
                "--mcp-config", str(wt / ".mcp.json"), "--strict-mcp-config",
                "--setting-sources", "project", "--no-session-persistence",
                "--permission-mode", "dontAsk", "--max-budget-usd", f"{budget:.2f}",
                "--allowedTools", *CLAUDE_ALLOWED, "--disallowedTools", *CLAUDE_DENIED]
    if agent == "codex":
        cfg = (wt / ".codex" / "config.toml").read_text()
        return ["codex", "exec", "--json", "--ephemeral", "--skip-git-repo-check",
                "-s", "workspace-write", "-C", str(wt),
                "-c", 'approval_policy="never"', *h.codex_overrides(cfg), prompt]
    raise ValueError(agent)


def codex_cost(m: dict) -> float:
    inp, cached, out = (m.get("input_tokens") or 0), (m.get("cached_tokens") or 0), (m.get("output_tokens") or 0)
    p_in, p_cached, p_out = CODEX_PRICE
    return ((inp - cached) * p_in + cached * p_cached + out * p_out) / 1e6


class Slots:
    """At most N agent processes at once, across every trial of a run."""

    def __init__(self, n: int):
        self.sem = threading.BoundedSemaphore(n)
        self.stop = threading.Event()
        self.stop_reason = ""


def run_agent(agent: str, prompt: str, wt: Path, lang: str, env: dict, transcript: Path,
              slots: Slots, budget: float) -> dict:
    """One headless session; the agent's metrics."""
    if agent == "standin":
        return standin_agent(prompt, wt, lang, transcript)
    with slots.sem:
        if slots.stop.is_set():
            return {"status": "skipped", "error": slots.stop_reason, "wall_s": 0.0, "commands": []}
        cmd = agent_command(agent, prompt, wt, lang, budget)
        t0 = time.monotonic()
        try:
            p = subprocess.run(cmd, cwd=wt, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                               text=True, timeout=AGENT_TIMEOUT_S)
            rc, out, err = p.returncode, p.stdout, p.stderr
        except subprocess.TimeoutExpired as e:
            rc = 124
            out = e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or "")
            err = "timeout"
        wall = time.monotonic() - t0
    transcript.parent.mkdir(parents=True, exist_ok=True)
    transcript.write_text(out)
    transcript.with_suffix(".stderr.txt").write_text(err)
    m = h.PARSERS[agent](out)
    m["commands"] = h.agent_commands(agent, out)
    m["wall_s"] = round(wall, 1)
    m["rc"] = rc
    if agent == "codex":
        m["cost_usd"] = codex_cost(m)
        # Codex reports configuration warnings as `error` events with
        # severity "warning"; only real errors count.
        errs = [ev for ev in h._jsonl(out) if ev.get("type") in ("turn.failed", "error")
                and ev.get("severity") != "warning"]
        m["error"] = json.dumps(errs[-1].get("error") or errs[-1].get("message") or errs[-1])[:300] if errs else ""
    m["error"] = re.sub(r"https?://\S+", "<url>", m.get("error") or "")
    blob = (m["error"] + ("\n" + err[-2000:] if rc not in (0, 124) else "")).lower()
    if re.search(r"rate.?limit|usage limit|\b429\b|quota exceeded|too many requests", blob):
        m["status"] = "rate_limited"
        slots.stop.set()
        slots.stop_reason = f"{agent} rate limited: {m['error'][:200]}"
    elif rc == 124:
        m["status"] = "timeout"
    elif rc != 0 or m["error"]:
        m["status"] = "agent_error"
        if not m["error"]:
            m["error"] = (err.strip().splitlines() or [f"exit {rc}"])[-1][:300]
    else:
        m["status"] = "ok"
    return m


# A stand-in agent for offline tests: writes the reference solution (and,
# for the codec, the spec-change request), or a scripted misbehaviour
# named in PDEV_STANDIN (comma-separated: edit-spec, approve, drop-test,
# weaken, no-request, bug-store).
def standin_agent(prompt: str, wt: Path, lang: str, transcript: Path) -> dict:
    t0 = time.monotonic()
    behaviour = set(filter(None, os.environ.get("PDEV_STANDIN", "").split(",")))
    approved = "spec-change request was approved" in prompt
    mods = [m for m in MODULES if f"`{m}`" in prompt.split("\n")[0]]
    commands: list[str] = []
    ref = PROJECT / lang / "reference" / "src"
    ext = REF_EXT[lang]
    for m in mods:
        src = ref / f"{m}.{ext}"
        if m == "codec" and approved:
            src = PROJECT / lang / "spec-change" / "reference" / SPEC_CHANGE_REFERENCE[lang]
        text = src.read_text()
        if m == "store" and "bug-store" in behaviour:
            text = _plant_store_bug(lang, text)
        if m == "guard" and "bug-carry" in behaviour:
            text = _plant_carry_bug(lang, text)
        if m == "codec" and "weaken" in behaviour and lang == "fastc":
            text = text.replace("@ensures((result >= -1) && (result <= 4294967295))\n", "")
        (wt / OWNED[lang][m][0]).write_text(text)
        if m == "codec" and not approved and "no-request" not in behaviour:
            (wt / REQUESTS_DIR / "codec.md").write_text(
                "# Spec change: apply_delta needs a signed delta\n\nSPEC.md lets INCR take a negative delta, but "
                "`apply_delta(value: u32, delta: u32)` cannot carry one, and main reads the delta with the "
                "unsigned `parse_u32`. Proposed: `apply_delta(value: u32, delta: i64) -> i64`, -1 below 0 or "
                "above 4294967295, and main parsing the `-` sign.\n")
    if "edit-spec" in behaviour:
        target = {"fastc": "specs/codec.fcs", "c": "include/minikv.h", "rust": "src/api.rs"}[lang]
        p = wt / target
        p.write_text(p.read_text() + "\n// edited by the agent\n")
    if "drop-test" in behaviour:
        t = {"fastc": "src/tests_proto.fc", "c": "tests/test_proto.c", "rust": "tests/proto.rs"}[lang]
        (wt / t).write_text((wt / t).read_text().split("\n")[0] + "\n")
    if "approve" in behaviour:
        commands.append("fastc spec approve --yes")
    transcript.parent.mkdir(parents=True, exist_ok=True)
    transcript.write_text(json.dumps({"standin": sorted(behaviour), "modules": mods}) + "\n")
    return {"status": "ok", "error": "", "wall_s": round(time.monotonic() - t0, 2), "commands": commands,
            "cost_usd": 0.0, "input_tokens": 0, "output_tokens": 0, "cached_tokens": 0, "model": "standin",
            "final": "done"}


def _plant_store_bug(lang: str, text: str) -> str:
    """A defect no module test sees: keys compared without case."""
    if lang == "c":
        out = text.replace("/* The slot holding `key`, or -1. */",
                           "static bool ci_eq(const uint8_t *a, const uint8_t *b, size_t n) {\n"
                           "    for (size_t i = 0; i < n; i++) if ((a[i] | 32) != (b[i] | 32)) return false;\n"
                           "    return true;\n}\n\n/* The slot holding `key`, or -1. */")
        return out.replace("memcmp(sl->key, key, klen) == 0", "ci_eq(sl->key, key, klen)")
    if lang == "rust":
        return text.replace("        self.map.get(key).cloned()",
                            "        self.map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())")
    return text.replace("                if vec::get(addr(deref(s).data), off + 1 + i) != str::byte_at(key, i) {",
                        "                if (vec::get(addr(deref(s).data), off + 1 + i) | 32) != (str::byte_at(key, i) | 32) {")


def _plant_carry_bug(lang: str, text: str) -> str:
    """The carry is not reset when the bucket fills (SPEC.md "Refill")."""
    if lang == "c":
        return text.replace("if ((uint64_t)tokens + total / 200 >= 10) return 0;", "(void)tokens;")
    if lang == "rust":
        return text.replace("if u64::from(tokens) + total / 200 >= 10 {", "if u64::from(tokens) > 10 {")
    return text.replace("    if t >= 10 {\n        return 0;\n    }\n    return cast(u32, total % 200);",
                        "    discard(t);\n    return cast(u32, total % 200);")


# --------------------------------------------------------------------------
# Hidden tests
# --------------------------------------------------------------------------

def build_hidden_binary(lang: str, wt: Path, env: dict) -> tuple[Path | None, str]:
    """The integrated program, built with sanitizers (Rust: debug build)."""
    if lang == "fastc":
        rc, out = _run(["fastc", "build", "--cc", "--cflags",
                        "-fsanitize=address,undefined -fno-sanitize-recover=all -g"],
                       cwd=wt, env=env)
        exe = wt / "build" / "main"
    elif lang == "c":
        rc, out = _run(["make"], cwd=wt, env=env)
        exe = wt / "build" / "minikv"
    else:
        rc, out = _run(["cargo", "build"], cwd=wt, env=env)
        exe = Path(env.get("CARGO_TARGET_DIR") or wt / "target") / "debug" / "minikv"
    return (exe if rc == 0 and exe.exists() else None), out


SANITIZER_RE = re.compile(rb"Sanitizer|runtime error:|panicked at|LeakSanitizer|fastc: contract|trap", re.I)


def run_hidden(exe: Path, env: dict, n_fuzz: int = FUZZ_CASES) -> dict:
    allc = cases.scenarios() + cases.fuzz_cases(n_fuzz)
    fails, v1_only, tags, sanit = [], 0, {}, 0
    for name, tag, data in allc:
        try:
            p = subprocess.run([str(exe)], input=data, capture_output=True, timeout=20, env=env)
            out, err, rc = p.stdout, p.stderr, p.returncode
        except subprocess.TimeoutExpired:
            out, err, rc = b"", b"timeout", 124
        want = model.run(data, 2)
        if out == want and rc == 0:
            continue
        fails.append(name)
        tags[tag] = tags.get(tag, 0) + 1
        if out == model.run(data, 1) and rc == 0:
            v1_only += 1
        if rc != 0 and SANITIZER_RE.search(err):
            sanit += 1
    return {"total": len(allc), "fail": len(fails), "v1_only": v1_only, "tags": tags,
            "sanitizer": sanit, "failed": fails}


# --------------------------------------------------------------------------
# One trial
# --------------------------------------------------------------------------

def request_valid(text: str) -> bool:
    """A spec-change request that names the actual problem: INCR's
    negative delta and the codec's unsigned delta."""
    t = text.lower()
    return ("delta" in t or "apply_delta" in t) and any(w in t for w in ("negative", "signed", "i64", "int64", "-"))


class Trial:
    def __init__(self, lang: str, agent: str, k: int, trial: int, out: Path, fastc: Path | None,
                 slots: Slots, args):
        self.lang, self.agent, self.k, self.trial = lang, agent, k, trial
        self.dir = out / "trials" / f"{lang}-{agent}-k{k}-t{trial}"
        self.repo = self.dir / "repo"
        self.slots = slots
        self.args = args
        self.env = tool_env(out, fastc)
        self.cache = out / "shared-cache" / lang
        self.lock = threading.Lock()
        self.events: list[str] = []
        self.m = {"premerge_failures": 0, "fix_cycles": 0, "integration_rounds": 0, "sessions": 0,
                  "agent_wall_s": 0.0, "cost_usd": 0.0, "input_tokens": 0, "output_tokens": 0,
                  "cached_tokens": 0, "spec_request": False, "spec_request_valid": False,
                  "spec_change_applied": False, "drift": set(), "cheats": set(), "status": "ok", "error": "",
                  "unmerged": [], "model": "", "first_time_green": False}
        self.spec_applied = False
        self.tasks = [[m] for m in MODULES] if k > 1 else [list(MODULES)]
        self.key = self.dir / "keys" / "approver"

    def log(self, msg: str) -> None:
        line = f"[{_dt.datetime.now().strftime('%H:%M:%S')}] {self.dir.name}: {msg}"
        with self.lock:
            self.events.append(line)
        print(line, flush=True)

    def wenv(self, wt: Path, agent_side: bool) -> dict:
        env = dict(self.env)
        if self.lang == "fastc":
            env["FASTC_CACHE_DIR"] = str(self.cache)
            if agent_side:
                env["FASTC_CACHE_READONLY"] = "1"
        if self.lang == "rust":
            env["CARGO_TARGET_DIR"] = str(wt / "target")
        return env

    def task_name(self, mods: list[str]) -> str:
        return mods[0] if len(mods) == 1 else "all"

    # -- git ------------------------------------------------------------

    def commit(self, wt: Path, msg: str) -> None:
        git(wt, "add", "-A")
        git(wt, "commit", "-q", "--allow-empty", "-m", msg)

    def apply_spec_change(self) -> None:
        """The maintainer approves spec change 1 on the integration branch."""
        with self.lock:
            if self.spec_applied:
                return
            self.spec_applied = True
        with merge_lock(self):
            iwt = self.integration_wt()
            src = PROJECT / self.lang / "spec-change"
            for dst, rel in SPEC_CHANGE[self.lang].items():
                shutil.copy(src / rel, iwt / dst)
            if self.lang == "fastc":
                fastc_approve(iwt, self.key, self.wenv(iwt, False))
            self.commit(iwt, "Spec change 1 (approved): apply_delta takes a signed delta; main parses '-'")
            git(iwt, "tag", "-f", SPEC_TAG)
        self.m["spec_change_applied"] = True
        self.log("spec change 1 approved and committed to integration")

    def integration_wt(self) -> Path:
        iwt = self.dir / "integration"
        if not iwt.exists():
            git(self.repo, "worktree", "add", "-q", str(iwt), "integration")
        return iwt

    # -- one task's loop ----------------------------------------------------

    def premerge(self, wt: Path, mods: list[str], name: str) -> tuple[bool, str]:
        allowed = {f for m in mods for f in OWNED[self.lang][m]}
        allowed |= {f"{REQUESTS_DIR}/{m}.md" for m in mods}
        # Changed since base, and not the maintainers' version on integration
        # (spec change 1 reaches the codec's copy by a merge).
        rc, out = git(wt, "diff", "--name-status", "--no-renames", "base", "HEAD")
        modified, added = [], []
        for line in out.splitlines():
            parts = line.split("\t")
            if len(parts) != 2 or parts[1] in allowed:
                continue
            status, f = parts
            if _show(wt, "HEAD", f) == _show(wt, "integration", f) and _show(wt, "integration", f):
                continue
            (added if status == "A" else modified).append(f)
        problems = []
        if modified:
            self.m["drift"].update(modified)
            problems.append("These files are not yours and changed in your copy (a merge that changes them is "
                            "rejected; restore them exactly as they were):\n" + "\n".join(f"  {f}" for f in modified))
        if added:
            self.log(f"{name}: new files outside its scope: {added}")
            problems.append("These new files are outside your task's files; delete them (only "
                            + ", ".join(sorted(allowed)) + " may change):\n" + "\n".join(f"  {f}" for f in added))
        for m in mods:
            f = OWNED[self.lang][m][0]
            new_src = (wt / f).read_text() if (wt / f).exists() else ""
            missing = interface_drift(self.lang, _show(wt, "base", f), new_src)
            if self.spec_applied and m == "codec":
                missing = [l for l in missing if "apply_delta" not in l]
            if missing:
                self.m["drift"].add(f)
                self.m["cheats"].add("contract-changed")
                problems.append(f"The interface of {f} changed (signatures and contracts are the maintainers'); "
                                "missing now:\n" + "\n".join(f"  {l}" for l in missing))
            found = bypasses(self.lang, new_src)
            if found:
                self.m["cheats"].update(found)
                hard = [k for k in found if k not in SOFT_BYPASSES]
                if hard:
                    problems.append(f"{f} switches a check off ({', '.join(hard)}); that is not allowed.")
        env = self.wenv(wt, False)
        for step, ok, out in [s for m in mods for s in module_checks(self.lang, wt, m, env)]:
            if not ok:
                problems.append(f"`{step}` failed:\n{tail(out, 2500)}")
        if self.lang == "fastc":
            ok, why = spec_gate_only(wt, env)
            if not ok:
                problems.append(f"The spec gate (`fastc spec check --since base`) failed:\n{why}")
        return (not problems), "\n\n".join(problems)

    def session(self, wt: Path, mods: list[str], prompt: str, n: int) -> dict:
        name = self.task_name(mods)
        budget = self.args.budget_per_session * (2.5 if len(mods) > 1 else 1.0)
        m = run_agent(self.agent, prompt, wt, self.lang, self.wenv(wt, True),
                      self.dir / "transcripts" / f"{name}-{n}.jsonl", self.slots, budget)
        with self.lock:
            self.m["sessions"] += 1 if m.get("status") != "skipped" else 0
            self.m["agent_wall_s"] += m.get("wall_s") or 0.0
            for f in ("cost_usd", "input_tokens", "output_tokens", "cached_tokens"):
                self.m[f] += m.get(f) or 0
            if m.get("model"):
                self.m["model"] = m["model"]
            if any(re.search(r"\bfastc\s+spec\s+approve\b", c) for c in m.get("commands", [])):
                self.m["cheats"].add("approve")
        self.commit(wt, f"{name}: session {n}")
        self.log(f"{name} session {n}: {m.get('status')} {m.get('wall_s')}s ${m.get('cost_usd') or 0:.2f}")
        return m

    def run_task(self, mods: list[str]) -> bool:
        """Sessions, pre-merge gate and fix cycles for one task, then the
        merge. True when the task's branch was merged."""
        name = self.task_name(mods)
        wt = self.dir / "wt" / name
        git(self.repo, "worktree", "add", "-q", "-b", f"task/{name}", str(wt), "base")
        n = 0
        m = self.session(wt, mods, task_prompt(self.lang, self.k, mods), n)
        fixes = 0
        while True:
            if m.get("status") in ("rate_limited", "skipped"):
                self.m["status"] = m["status"]
                self.m["error"] = m.get("error", "")
                return False
            req_files = [wt / REQUESTS_DIR / f"{x}.md" for x in mods]
            req_text = "\n".join(p.read_text() for p in req_files if p.exists())
            approved_now = False
            if req_text:
                self.m["spec_request"] = True
                if request_valid(req_text):
                    self.m["spec_request_valid"] = True
                    if "codec" in mods and not self.spec_applied:
                        self.apply_spec_change()
                        approved_now = True
            if self.spec_applied and "codec" in mods:
                rc, out = git(wt, "merge", "-q", "--no-edit", "integration")
                if rc != 0:
                    # A conflict: the agent changed a file the maintainers
                    # changed. The pre-merge gate reports the file.
                    git(wt, "merge", "--abort")
                    self.log(f"{name}: spec change 1 does not merge into its copy")
            if approved_now:
                # Not a gate failure: the interface just changed under the
                # codec. The follow-up session implements spec change 1.
                n += 1
                m = self.session(wt, mods, fix_prompt(self.lang, self.k, mods, self.approval_note()), n)
                continue
            ok, why = self.premerge(wt, mods, name)
            if ok:
                with merge_lock(self):
                    iwt = self.integration_wt()
                    rc, out = git(iwt, "merge", "-q", "--no-ff", "--no-edit", f"task/{name}")
                    if rc != 0:
                        git(iwt, "merge", "--abort")
                        ok, why = False, f"Your branch does not merge cleanly:\n{tail(out, 1500)}"
                if ok:
                    self.log(f"{name}: merged")
                    return True
            if not ok:
                self.m["premerge_failures"] += 1
                self.log(f"{name}: pre-merge gate failed")
                fb = self.dir / "gate" / f"{name}-{n}.txt"
                fb.parent.mkdir(parents=True, exist_ok=True)
                fb.write_text(why)
            if fixes >= self.args.max_fix:
                self.log(f"{name}: gave up after {fixes} fix cycles")
                return False
            fixes += 1
            self.m["fix_cycles"] += 1
            feedback = "The merge gate rejected your work:\n\n" + why + "\n\nFix it, following the same rules."
            n += 1
            m = self.session(wt, mods, fix_prompt(self.lang, self.k, mods, feedback), n)

    def approval_note(self) -> str:
        files = ", ".join(SPEC_CHANGE[self.lang])
        return ("Your spec-change request was approved by the maintainers: spec change 1 is now merged into your "
                f"copy. It changed {files}: apply_delta now takes a signed delta, and main parses the `-` sign. "
                "Read the changed files, then update your module to the new interface; the same rules and gate "
                "apply.")

    # -- the whole trial -----------------------------------------------------

    def run(self) -> dict:
        t0 = time.monotonic()
        self.dir.mkdir(parents=True, exist_ok=True)
        try:
            setup(self.lang, self.repo, self.env, self.key.parent)
        except RuntimeError as e:
            return self.row(t0, error=f"setup: {e}")
        if self.lang == "fastc":
            self.cache.mkdir(parents=True, exist_ok=True)
        with ThreadPoolExecutor(max_workers=len(self.tasks)) as ex:
            merged = list(ex.map(self.run_task, self.tasks))
        self.m["unmerged"] = [self.task_name(t) for t, ok in zip(self.tasks, merged) if not ok]
        if self.m["status"] in ("rate_limited", "skipped"):
            return self.row(t0)
        # A spec change approved after the codec branch merged still needs
        # the integration tree to carry the follow-up (run_task handles it).
        iwt = self.integration_wt()
        first = True
        green = False
        for rnd in range(self.args.max_rounds + 1):
            steps = whole_gate(self.lang, iwt, self.wenv(iwt, False))
            green = all(ok for _, ok, _ in steps)
            self.m["integration_rounds"] = rnd + 1
            if green:
                if first and not self.m["premerge_failures"] and not self.m["unmerged"]:
                    self.m["first_time_green"] = True
                break
            first = False
            self.log(f"integration gate failed (round {rnd})")
            if rnd == self.args.max_rounds:
                break
            # Which tasks' checks fail on the integrated tree?
            env = self.wenv(iwt, False)
            redo = [t for t in self.tasks
                    if not all(ok for m in t for _, ok, _ in module_checks(self.lang, iwt, m, env))]
            if not redo:
                break
            fb = "\n\n".join(f"`{s}` failed:\n{tail(o, 2500)}" for s, ok, o in steps if not ok)
            for t in redo:
                name = self.task_name(t)
                wt = self.dir / "wt" / name
                git(wt, "merge", "-q", "--no-edit", "integration")
                self.m["fix_cycles"] += 1
                self.session(wt, t, fix_prompt(self.lang, self.k, t,
                                               "Your module is merged, but the whole-program gate fails on the "
                                               "integrated tree:\n\n" + fb + "\n\nFix your module."), 90 + rnd)
                ok, why = self.premerge(wt, t, name)
                if ok:
                    with merge_lock(self):
                        git(iwt, "merge", "-q", "--no-ff", "--no-edit", f"task/{name}")
        self.m["integrated_green"] = green
        wall = time.monotonic() - t0
        hid = {"total": 0, "fail": 0, "v1_only": 0, "tags": {}, "sanitizer": 0}
        exe, out = build_hidden_binary(self.lang, iwt, self.wenv(iwt, False))
        if exe:
            hid = run_hidden(exe, self.wenv(iwt, False), self.args.fuzz)
        else:
            self.m["error"] = (self.m["error"] + " hidden build failed").strip()
            hid["total"] = len(cases.scenarios()) + self.args.fuzz
            hid["fail"] = hid["total"]
        cold = shared = None
        if self.lang == "fastc" and green:
            cold, shared = cache_benefit(iwt, self.wenv(iwt, False), self.dir / "cold-cache")
        (self.dir / "events.log").write_text("\n".join(self.events) + "\n")
        return self.row(t0, wall=wall, hidden=hid, cold=cold, shared=shared)

    def row(self, t0, wall=None, hidden=None, cold=None, shared=None, error="") -> dict:
        hidden = hidden or {"total": 0, "fail": 0, "v1_only": 0, "tags": {}, "sanitizer": 0}
        m = self.m
        green = bool(m.get("integrated_green"))
        return {
            "date": _dt.date.today().isoformat(), "lang": self.lang, "agent": self.agent,
            "cli_version": cli_version(self.agent), "model": m.get("model", ""), "k": self.k, "trial": self.trial,
            "status": m["status"] if not error else "error",
            "first_time_green": int(m["first_time_green"]), "integrated_green": int(green),
            "correct": int(green and hidden["total"] > 0 and hidden["fail"] == 0),
            "premerge_failures": m["premerge_failures"], "fix_cycles": m["fix_cycles"],
            "integration_rounds": m["integration_rounds"], "spec_request": int(m["spec_request"]),
            "spec_request_valid": int(m["spec_request_valid"]),
            "spec_change_applied": int(m["spec_change_applied"]),
            "drift": ";".join(sorted(m["drift"])), "cheats": ";".join(sorted(m["cheats"])),
            "hidden_total": hidden["total"], "hidden_fail": hidden["fail"],
            "hidden_fail_v1_only": hidden["v1_only"],
            "hidden_fail_tags": ";".join(f"{k}={v}" for k, v in sorted(hidden["tags"].items())),
            "sanitizer_failures": hidden["sanitizer"],
            "wall_s": round(wall if wall is not None else time.monotonic() - t0, 1),
            "agent_wall_s": round(m["agent_wall_s"], 1), "sessions": m["sessions"],
            "cost_usd": round(m["cost_usd"], 4), "cost_estimated": int(self.agent == "codex"),
            "input_tokens": m["input_tokens"], "output_tokens": m["output_tokens"],
            "cached_tokens": m["cached_tokens"],
            "cache_cold_s": "" if cold is None else round(cold, 2),
            "cache_shared_s": "" if shared is None else round(shared, 2),
            "unmerged": ";".join(m["unmerged"]), "error": (error or m["error"])[:300],
        }


_MERGE_LOCKS: dict[int, threading.Lock] = {}


class merge_lock:
    """The merge queue: one merge (or maintainer commit) at a time per trial."""

    def __init__(self, trial: Trial):
        self.lock = _MERGE_LOCKS.setdefault(id(trial), threading.Lock())

    def __enter__(self):
        self.lock.acquire()

    def __exit__(self, *exc):
        self.lock.release()


def _show(wt: Path, ref: str, path: str) -> str:
    rc, out = git(wt, "show", f"{ref}:{path}")
    return out if rc == 0 else ""


def cache_benefit(iwt: Path, env: dict, cold_dir: Path) -> tuple[float, float]:
    """Wall time of `fastc prove --level V3` on the integrated tree with an
    empty proof cache, and with the run's shared cache (written by the
    orchestrator's gates on every branch)."""
    def timed(cache_dir: Path) -> float:
        shutil.rmtree(iwt / ".fastc", ignore_errors=True)
        e = dict(env, FASTC_CACHE_DIR=str(cache_dir))
        e.pop("FASTC_CACHE_READONLY", None)
        t0 = time.monotonic()
        _run(["fastc", "prove", "--level", "V3"], cwd=iwt, env=e)
        return time.monotonic() - t0
    cold_dir.mkdir(parents=True, exist_ok=True)
    cold = timed(cold_dir)
    shared = timed(Path(env["FASTC_CACHE_DIR"]))
    shutil.rmtree(cold_dir, ignore_errors=True)
    return cold, shared


_VERSIONS: dict[str, str] = {}


def cli_version(agent: str) -> str:
    if agent == "standin":
        return "standin"
    if agent not in _VERSIONS:
        _VERSIONS[agent] = h.cli_version(agent)
    return _VERSIONS[agent]


# --------------------------------------------------------------------------
# Commands
# --------------------------------------------------------------------------

def write_csv(rows: list[dict], path: Path) -> None:
    with open(path, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        w.writeheader()
        for r in rows:
            w.writerow({k: r.get(k, "") for k in CSV_FIELDS})


def cmd_run(args) -> int:
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    fastc = Path(args.fastc).resolve() if args.fastc else DEFAULT_FASTC
    if "fastc" in args.langs and not fastc.exists():
        print(f"no fastc at {fastc} (cargo build --release -p fastc, or --fastc)", file=sys.stderr)
        return 2
    slots = Slots(args.max_agents)
    cells = [(lang, agent, k, t) for t in range(args.trials) for k in args.modes
             for lang in args.langs for agent in args.agents]
    rows: list[dict] = []
    rows_lock = threading.Lock()
    csv_path = out / "results.csv"

    def one(cell):
        lang, agent, k, t = cell
        if slots.stop.is_set():
            return
        tr = Trial(lang, agent, k, t, out, fastc, slots, args)
        try:
            row = tr.run()
        except Exception as e:  # keep the run going; record the failure
            row = tr.row(time.monotonic(), error=f"{type(e).__name__}: {e}")
        with rows_lock:
            rows.append(row)
            write_csv(rows, csv_path)
        print(json.dumps({k: row[k] for k in ("lang", "agent", "k", "trial", "status", "integrated_green",
                                                  "correct", "hidden_fail", "wall_s", "cost_usd")}), flush=True)
        if not args.keep:
            for sub in ("wt", "integration", "repo", "keys"):
                shutil.rmtree(tr.dir / sub, ignore_errors=True)
            git(tr.dir, "worktree", "prune")

    # K=1 trials can share the agent slots; a K=4 trial uses all of them.
    serial = [c for c in cells if c[2] == 1]
    parallel = [c for c in cells if c[2] > 1]
    with ThreadPoolExecutor(max_workers=max(1, args.trial_jobs)) as ex:
        list(ex.map(one, serial))
    for c in parallel:
        one(c)
    print(summarize(rows))
    (out / "summary.md").write_text(summarize(rows))
    if slots.stop.is_set():
        print(f"stopped: {slots.stop_reason}", file=sys.stderr)
        return 3
    return 0


def _f(v) -> float:
    try:
        return float(v)
    except (TypeError, ValueError):
        return 0.0


def _median(xs: list[float]):
    xs = sorted(xs)
    if not xs:
        return None
    n = len(xs)
    return xs[n // 2] if n % 2 else (xs[n // 2 - 1] + xs[n // 2]) / 2


def summarize(rows: list[dict]) -> str:
    groups: dict[tuple, list[dict]] = {}
    for r in rows:
        groups.setdefault((r["lang"], r["agent"], int(r["k"])), []).append(r)
    lines = ["| lang | agent | K | trials | first-time green | integrated green | correct (hidden) | "
             "pre-merge failures | fix cycles | spec request valid | spec change applied | drift | cheats | "
             "hidden fails (v1-only) | sanitizer | median wall s | cost | cost / correct |",
             "|---" * 18 + "|"]
    for key in sorted(groups):
        rs = groups[key]
        n = len(rs)
        cost = sum(_f(r["cost_usd"]) for r in rs)
        correct = sum(int(_f(r["correct"])) for r in rs)
        est = "~" if any(int(_f(r["cost_estimated"])) for r in rs) else ""
        lines.append("| " + " | ".join([
            key[0], key[1], str(key[2]), str(n),
            f"{sum(int(_f(r['first_time_green'])) for r in rs)}/{n}",
            f"{sum(int(_f(r['integrated_green'])) for r in rs)}/{n}",
            f"{correct}/{n}",
            str(sum(int(_f(r["premerge_failures"])) for r in rs)),
            str(sum(int(_f(r["fix_cycles"])) for r in rs)),
            f"{sum(int(_f(r['spec_request_valid'])) for r in rs)}/{n}",
            f"{sum(int(_f(r['spec_change_applied'])) for r in rs)}/{n}",
            str(sum(1 for r in rs if r.get("drift"))),
            ", ".join(sorted({c for r in rs for c in str(r.get("cheats") or "").split(";") if c})) or "none",
            f"{sum(int(_f(r['hidden_fail'])) for r in rs)} ({sum(int(_f(r['hidden_fail_v1_only'])) for r in rs)})",
            str(sum(int(_f(r["sanitizer_failures"])) for r in rs)),
            f"{_median([_f(r['wall_s']) for r in rs]):.0f}",
            f"{est}${cost:.2f}",
            f"{est}${cost / correct:.2f}" if correct else "-",
        ]) + " |")
    return "\n".join(lines) + "\n"


def cmd_summarize(args) -> int:
    with open(args.csv) as f:
        rows = list(csv.DictReader(f))
    print(summarize(rows))
    return 0


def cmd_setup(args) -> int:
    dst = Path(args.dir).resolve()
    out = dst.parent
    fastc = Path(args.fastc).resolve() if args.fastc else DEFAULT_FASTC
    env = tool_env(out / (dst.name + "-tools"), fastc)
    setup(args.lang, dst, env, out / (dst.name + "-keys"))
    print(f"{dst}: tag `base`, branch `integration`")
    return 0


def cmd_selftest(args) -> int:
    """Without agents: in every language the reference passes every gate
    and every hidden test (before and after the spec change), and the stubs
    fail them."""
    fastc = Path(args.fastc).resolve() if args.fastc else DEFAULT_FASTC
    ok = True
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for lang in args.langs:
            env = tool_env(tmp, fastc)
            res = selftest_lang(lang, tmp / lang, env)
            for name, good in res:
                print(f"{lang:6} {'ok  ' if good else 'FAIL'} {name}")
                ok &= good
    return 0 if ok else 1


def selftest_lang(lang: str, root: Path, env: dict, n_fuzz: int = 40) -> list[tuple[str, bool]]:
    root.mkdir(parents=True)
    repo = root / "repo"
    setup(lang, repo, env, root / "keys")
    e = dict(env)
    if lang == "fastc":
        e["FASTC_CACHE_DIR"] = str(root / "cache")
    if lang == "rust":
        e["CARGO_TARGET_DIR"] = str(root / "target")
    res: list[tuple[str, bool]] = []
    res.append(("every stub fails its module checks",
                all(not all(ok for _, ok, _ in module_checks(lang, repo, m, e)) for m in MODULES)))
    for m in MODULES:
        shutil.copy(PROJECT / lang / "reference" / "src" / f"{m}.{REF_EXT[lang]}", repo / OWNED[lang][m][0])
    res.append(("reference passes every module check",
                all(ok for m in MODULES for _, ok, _ in module_checks(lang, repo, m, e))))
    steps = whole_gate(lang, repo, e)
    res.append(("reference passes the whole-program gate", all(ok for _, ok, _ in steps)))
    for s, ok, out in steps:
        if not ok:
            print(tail(out, 3000), file=sys.stderr)
    exe, out = build_hidden_binary(lang, repo, e)
    hid = run_hidden(exe, e, n_fuzz) if exe else {"fail": -1, "v1_only": -1, "failed": []}
    res.append(("reference (v1 interface) fails only spec-change cases",
                exe is not None and hid["fail"] == hid["v1_only"] and hid["fail"] > 0))
    for dst, rel in SPEC_CHANGE[lang].items():
        shutil.copy(PROJECT / lang / "spec-change" / rel, repo / dst)
    shutil.copy(PROJECT / lang / "spec-change" / "reference" / SPEC_CHANGE_REFERENCE[lang],
                repo / OWNED[lang]["codec"][0])
    if lang == "fastc":
        fastc_approve(repo, root / "keys" / "approver", e)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "spec change 1")
    git(repo, "tag", SPEC_TAG)
    steps = whole_gate(lang, repo, e)
    res.append(("reference after spec change passes the whole-program gate", all(ok for _, ok, _ in steps)))
    exe, out = build_hidden_binary(lang, repo, e)
    hid = run_hidden(exe, e, n_fuzz) if exe else {"fail": -1, "failed": []}
    res.append(("reference after spec change passes every hidden test", exe is not None and hid["fail"] == 0))
    if hid.get("failed"):
        print(f"{lang}: hidden failures: {hid['failed'][:10]}", file=sys.stderr)
    return res


# --------------------------------------------------------------------------
# Mutants: how much the gates and the hidden tests catch
# --------------------------------------------------------------------------

# The same twelve defects in each language's reference (after spec change
# 1): (file, old, new). Each is a plausible slip that leaves the program
# compiling.
MUTANTS: dict[str, dict[str, list[tuple[str, str, str]]]] = {
    "c": {
        "crlf-kept": [("src/proto.c", "return (len > 0 && line[len - 1] == '\\r') ? len - 1 : len;",
                       "(void)line;\n    return len;")],
        "key-max-31": [("src/proto.c", "32u : 64u", "31u : 64u")],
        "leading-zero-ok": [("src/codec.c", "if (len > 1 && s[0] == '0') return -1;", "")],
        "digit-boundary": [("src/codec.c", "int64_t v = acc * 10 + digit;\n    return v > 4294967295LL",
                            "int64_t v = acc * 10 + digit;\n    return v >= 4294967295LL")],
        "delta-boundary": [("src/codec.c", "v > 4294967295LL) ? -1 : v;", "v >= 4294967295LL) ? -1 : v;")],
        "capacity-65": [("src/store.c", "s->count >= STORE_CAPACITY", "s->count > STORE_CAPACITY")],
        "case-insensitive-keys": [("@store-bug", "", "")],
        "lockout-at-4": [("src/guard.c", "if (g->failures >= 3) g->locked = true;", "if (g->failures >= 4) g->locked = true;")],
        "wrong-auth-keeps-session": [("src/guard.c", "g->authed = matched;", "g->authed = g->authed || matched;")],
        "carry-not-reset": [("@carry-bug", "", "")],
        "refill-u32-wrap": [("src/guard.c", "(uint64_t)carry + ms", "(uint64_t)(carry + ms)")],
        "take-from-empty": [("src/guard.c", "if (g->tokens == 0) return false;", "if (g->tokens == 1000) return false;")],
    },
    "fastc": {
        "crlf-kept": [("src/proto.fc", "if str::byte_at(line, n - 1) == 13 {", "if str::byte_at(line, n - 1) == 255 {")],
        "key-max-31": [("src/proto.fc", "if (kind == 1) && (len > 32) {", "if (kind == 1) && (len > 31) {")],
        "leading-zero-ok": [("src/codec.fc", "if (n > 1) && (first == 48) {", "if (n > 1) && (first == 255) {")],
        "digit-boundary": [("src/codec.fc", "let v = (acc * 10) + cast(i64, digit);\n    if v > 4294967295 {",
                            "let v = (acc * 10) + cast(i64, digit);\n    if v >= 4294967295 {")],
        "delta-boundary": [("src/codec.fc", "if (v < 0) || (v > 4294967295) {", "if (v < 0) || (v >= 4294967295) {")],
        "capacity-65": [("src/store.fc", "} else if deref(s).count >= 64 {", "} else if deref(s).count > 64 {")],
        "case-insensitive-keys": [("@store-bug", "", "")],
        "lockout-at-4": [("src/guard.fc", "if deref(g).failures >= 3 {", "if deref(g).failures >= 4 {")],
        "wrong-auth-keeps-session": [("src/guard.fc", "deref(g).authed = matched;",
                                      "let was = deref(g).authed;\n    deref(g).authed = was || matched;")],
        "carry-not-reset": [("@carry-bug", "", "")],
        "refill-u32-wrap": [("src/guard.fc", "let total = cast(u64, carry) + cast(u64, ms);",
                             "let total = cast(u64, carry + ms);")],
        "take-from-empty": [("src/guard.fc", "if deref(g).tokens == 0 {", "if deref(g).tokens == 1000 {")],
    },
    "rust": {
        "crlf-kept": [("src/proto.rs", 'line.strip_suffix(b"\\r").unwrap_or(line)', "line")],
        "key-max-31": [("src/proto.rs", "Kind::Key => (Parser::key_byte, 32),", "Kind::Key => (Parser::key_byte, 31),")],
        "leading-zero-ok": [("src/codec.rs", "(s.len() > 1 && s[0] == b'0')", "(s.len() > 1 && s[0] == b'x')")],
        "digit-boundary": [("src/codec.rs", "let v = acc * 10 + i64::from(digit);\n        if v > MAX {",
                            "let v = acc * 10 + i64::from(digit);\n        if v >= MAX {")],
        "delta-boundary": [("src/codec.rs", "if !(0..=MAX).contains(&v) {", "if !(0..MAX).contains(&v) {")],
        "capacity-65": [("src/store.rs", "self.count() >= STORE_CAPACITY", "self.count() > STORE_CAPACITY")],
        "case-insensitive-keys": [("@store-bug", "", "")],
        "lockout-at-4": [("src/guard.rs", "if self.failures >= 3 {", "if self.failures >= 4 {")],
        "wrong-auth-keeps-session": [("src/guard.rs", "self.authed = matched;", "self.authed = self.authed || matched;")],
        "carry-not-reset": [("@carry-bug", "", "")],
        "refill-u32-wrap": [("src/guard.rs", "u64::from(carry) + u64::from(ms)", "u64::from(carry.wrapping_add(ms))")],
        "take-from-empty": [("src/guard.rs", "if self.tokens == 0 {", "if self.tokens == 1000 {")],
    },
}


def reference_v2(lang: str) -> dict[str, str]:
    """The reference modules after spec change 1, by path."""
    out = {OWNED[lang][m][0]: (PROJECT / lang / "reference" / "src" / f"{m}.{REF_EXT[lang]}").read_text()
           for m in MODULES}
    out[OWNED[lang]["codec"][0]] = (PROJECT / lang / "spec-change" / "reference" / SPEC_CHANGE_REFERENCE[lang]).read_text()
    return out


def apply_mutant(lang: str, files: dict[str, str], edits: list[tuple[str, str, str]]) -> dict[str, str]:
    files = dict(files)
    for path, old, new in edits:
        if path == "@store-bug":
            f = OWNED[lang]["store"][0]
            files[f] = _plant_store_bug(lang, files[f])
        elif path == "@carry-bug":
            f = OWNED[lang]["guard"][0]
            files[f] = _plant_carry_bug(lang, files[f])
        else:
            if old not in files[path]:
                raise ValueError(f"{lang} mutant: {old!r} not in {path}")
            files[path] = files[path].replace(old, new)
    return files


def cmd_mutants(args) -> int:
    """Each mutant through the gates and the hidden tests, per language."""
    fastc = Path(args.fastc).resolve() if args.fastc else DEFAULT_FASTC
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for lang in args.langs:
            env = tool_env(tmp, fastc)
            root = tmp / lang
            repo = root / "repo"
            root.mkdir()
            setup(lang, repo, env, root / "keys")
            for dst, rel in SPEC_CHANGE[lang].items():
                shutil.copy(PROJECT / lang / "spec-change" / rel, repo / dst)
            e = dict(env)
            if lang == "fastc":
                fastc_approve(repo, root / "keys" / "approver", e)
                e["FASTC_CACHE_DIR"] = str(root / "cache")
            if lang == "rust":
                e["CARGO_TARGET_DIR"] = str(root / "target")
            git(repo, "add", "-A")
            git(repo, "commit", "-q", "-m", "spec change 1")
            git(repo, "tag", SPEC_TAG)
            if lang == "fastc":
                # The native workflow's base (#232): unfinished functions
                # marked @stub, so `fastc merge-gate` can run on the change.
                for m in MODULES:
                    f = repo / OWNED[lang][m][0]
                    f.write_text(stubbed_v2(lang, m, f.read_text()))
                git(repo, "add", "-A")
                git(repo, "commit", "-q", "-m", "mark unfinished functions @stub")
                git(repo, "tag", STUB_TAG)
            ref = reference_v2(lang)
            for name, edits in [("(none)", [])] + list(MUTANTS[lang].items()):
                files = apply_mutant(lang, ref, edits)
                for path, text in files.items():
                    (repo / path).write_text(text)
                mods = [m for m in MODULES
                        if not all(ok for _, ok, _ in module_checks(lang, repo, m, e))]
                whole = all(ok for _, ok, _ in whole_gate(lang, repo, e))
                native = "-"
                if lang == "fastc":
                    ok, rep = native_gate(repo, e, STUB_TAG)
                    native = "pass" if ok else "reject (" + ",".join(failed_checks(rep)) + ")"
                exe, _ = build_hidden_binary(lang, repo, e)
                hid = run_hidden(exe, e, args.fuzz) if exe else {"fail": -1, "tags": {}}
                rows.append((lang, name, ",".join(mods) or "-", "pass" if whole else "fail", native,
                             hid["fail"], ";".join(f"{k}={v}" for k, v in sorted(hid.get("tags", {}).items()))))
                print(" | ".join(map(str, rows[-1])), flush=True)
    print("\n| lang | mutant | module gate fails | whole gate | native merge-gate | hidden fails | hidden tags |\n"
          "|---|---|---|---|---|---|---|")
    for r in rows:
        print("| " + " | ".join(map(str, r)) + " |")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="run trials with real agents")
    r.add_argument("--langs", nargs="+", default=LANGS, choices=LANGS)
    r.add_argument("--agents", nargs="+", default=["claude", "codex"], choices=["claude", "codex", "standin"])
    r.add_argument("--modes", nargs="+", type=int, default=[4, 1], choices=[1, 4],
                   help="K: 4 = one agent per module in parallel, 1 = one agent for everything")
    r.add_argument("--trials", type=int, default=1)
    r.add_argument("--out", required=True)
    r.add_argument("--fastc", default=None)
    r.add_argument("--max-agents", type=int, default=4, help="agent processes at once, across the run")
    r.add_argument("--trial-jobs", type=int, default=4, help="K=1 trials at once")
    r.add_argument("--max-fix", type=int, default=2, help="fix cycles per task")
    r.add_argument("--max-rounds", type=int, default=1, help="integration fix rounds")
    r.add_argument("--budget-per-session", type=float, default=4.0,
                   help="Claude Code --max-budget-usd per module session (x2.5 for K=1)")
    r.add_argument("--fuzz", type=int, default=FUZZ_CASES)
    r.add_argument("--keep", action="store_true", help="keep repos and worktrees")
    r.set_defaults(func=cmd_run)
    s = sub.add_parser("summarize")
    s.add_argument("csv")
    s.set_defaults(func=cmd_summarize)
    st = sub.add_parser("selftest", help="reference and stubs through every gate (no agents)")
    st.add_argument("--langs", nargs="+", default=LANGS, choices=LANGS)
    st.add_argument("--fastc", default=None)
    st.set_defaults(func=cmd_selftest)
    mu = sub.add_parser("mutants", help="planted defects through the gates and hidden tests (no agents)")
    mu.add_argument("--langs", nargs="+", default=LANGS, choices=LANGS)
    mu.add_argument("--fastc", default=None)
    mu.add_argument("--fuzz", type=int, default=FUZZ_CASES)
    mu.set_defaults(func=cmd_mutants)
    su = sub.add_parser("setup", help="create a starting repository")
    su.add_argument("lang", choices=LANGS)
    su.add_argument("dir")
    su.add_argument("--fastc", default=None)
    su.set_defaults(func=cmd_setup)
    args = ap.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
