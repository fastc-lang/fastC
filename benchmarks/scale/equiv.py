#!/usr/bin/env python3
"""Incremental equals clean (#231, RFC 0015): run a scripted sequence of
edits on a scale fixture and, after each one, compare what fastC reports
with warm caches (the per-module check records, the proof caches) against
a clean run of the same sources (no caches, per-module checking off).

Usage: equiv.py --fastc target/release/fastc --work /tmp/fastc-equiv
                [--size 10k] [--steps check,prove,build]

Compared after each edit:
  check  `fastc check` (text and exit code) and `fastc check
         --output-format json`
  prove  `fastc prove --output-format json` (needs z3 on PATH)
  build  `fastc build --cc` and the program it builds: exit codes, the
         program's output, and the C and assumptions the build wrote (on
         the `_nospec` fixture: the spec gate refuses unapproved specs)

Exits 1 on the first difference, printing both outputs. The fixture is
written by the compiler under test (`fastc bench --write-fixture`); the
edits are the fixture's own (`--edit body|contract|reset`) plus text edits
that add and remove a type error, a misleading contract and an edit of
the entry file.
"""
import argparse
import difflib
import json
import os
import shutil
import subprocess
import sys
import tempfile


def run(cmd, cwd, env):
    p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    stderr = "".join(l for l in p.stderr.splitlines(True)
                     if not l.startswith("Timing report written to"))
    return f"exit {p.returncode}\n--- stdout\n{p.stdout}\n--- stderr\n{stderr}"


def commands(steps, timing):
    out = []
    if "check" in steps:
        # The timing report says which modules were checked from their
        # records (`salsa_cache_hits`).
        out.append(("check", ["check", "--timing", "--timing-output", timing, "src/main.fc"]))
        out.append(("check-json", ["check", "--output-format", "json", "src/main.fc"]))
    if "prove" in steps:
        out.append(("prove-json", ["prove", "--output-format", "json", "--timing",
                                   "--timing-output", timing + ".prove", "src/main.fc"]))
    return out


def build_and_run(fastc, root, env):
    """`fastc build --cc`, then the program: their exit codes, the
    program's output, and the C and verdict the build wrote."""
    out = run([fastc, "build", "--cc"], root, env)
    status = out.split("\n", 1)[0]
    if status != "exit 0":
        return out
    exe = os.path.join(root, "build", "main.exe" if os.name == "nt" else "main")
    prog = run([exe], root, env)
    files = []
    for rel in ["build/main.c", "build/main.h", "build/assumptions.json"]:
        with open(os.path.join(root, rel), encoding="utf-8") as f:
            files.append(f"--- {rel}\n{f.read()}")
    return "\n".join([status, "--- program", prog] + files)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fastc", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--size", default="10k")
    ap.add_argument("--steps", default="check,prove")
    args = ap.parse_args()
    fastc = os.path.abspath(args.fastc)
    steps = set(args.steps.split(","))
    work = os.path.abspath(args.work)
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    # `fastc build` refuses specs no person approved, so it builds the
    # fixture without them.
    if steps & {"check", "prove"}:
        suite(fastc, work, f"scale_{args.size}", steps - {"build"})
    if "build" in steps:
        suite(fastc, work, f"scale_{args.size}_nospec", {"build"})
    print("incremental equals clean")


def suite(fastc, work, name, steps):
    base_env = dict(os.environ)
    base_env.pop("FASTC_CACHE_DIR", None)
    base_env.pop("FASTC_INCREMENTAL", None)
    inc_env = dict(base_env, XDG_CACHE_HOME=os.path.join(work, "xdg-inc-" + name))
    subprocess.run([fastc, "bench", "--write-fixture", name, "--fixture-dir", work],
                   check=True, stdout=subprocess.DEVNULL, env=inc_env)
    root = os.path.join(work, name)
    src = os.path.join(root, "src")

    def fixture_edit(kind, n=0):
        def go():
            cmd = [fastc, "bench", "--write-fixture", name, "--fixture-dir", work,
                   "--edit", kind]
            if kind != "reset":
                cmd += ["--edit-n", str(n)]
            subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, env=inc_env)
        return go

    originals = {}

    def text_edit(module, old, new):
        def go():
            path = os.path.join(src, module)
            text = open(path).read()
            originals.setdefault(module, text)
            if old not in text:
                sys.exit(f"equiv.py: {module} has no {old!r}")
            open(path, "w").write(text.replace(old, new, 1))
        return go

    def restore(module):
        def go():
            open(os.path.join(src, module), "w").write(originals[module])
        return go

    edits = [
        ("cold", None),
        ("no-op", None),
        ("body edit", fixture_edit("body", 1)),
        ("another body edit", fixture_edit("body", 2)),
        ("contract edit", fixture_edit("contract", 3)),
        ("reset", fixture_edit("reset")),
        ("type error in a module", text_edit("m0003.fc", "return (w * h);", "return (w * true);")),
        ("type error fixed", restore("m0003.fc")),
        ("misleading contract", text_edit("m0007.fc", "@ensures(result <= 2000)",
                                          "@ensures(result == result)")),
        ("misleading contract removed", restore("m0007.fc")),
        ("entry file edit", text_edit("main.fc", "(total % 7)", "(total % 5)")),
        ("entry file restored", restore("main.fc")),
        ("no-op again", None),
    ]
    timing = os.path.join(work, "timing.json")
    cmds = commands(steps, timing)
    if "build" in steps:
        cmds.append(("build-run", None))

    def run_all(env):
        return {k: (run([fastc] + c, root, env) if c else build_and_run(fastc, root, env))
                for k, c in cmds}

    for label, edit in edits:
        if edit:
            edit()
        inc = run_all(inc_env)
        # A failing check writes no timing report.
        ok = "check" in steps and inc["check"].startswith("exit 0")
        hits = json.load(open(timing))["salsa_cache_hits"] if ok else None
        proved = None
        if "prove" in steps and inc["prove-json"].startswith("exit 0"):
            proved = json.load(open(timing + ".prove"))["salsa_cache_hits"]
        # Clean: the same sources, no caches and no earlier build at all.
        stashed = []
        for d in [".fastc", "build"]:
            path = os.path.join(root, d)
            if os.path.exists(path):
                aside = os.path.join(work, "stash-" + d.strip("."))
                shutil.rmtree(aside, ignore_errors=True)
                shutil.move(path, aside)
                stashed.append((aside, path))
        with tempfile.TemporaryDirectory(dir=work) as xdg:
            clean_env = dict(base_env, XDG_CACHE_HOME=xdg, FASTC_INCREMENTAL="0")
            clean = run_all(clean_env)
        for aside, path in stashed:
            shutil.rmtree(path, ignore_errors=True)
            shutil.move(aside, path)
        if "check" in steps:
            # The incremental check must have used the module records.
            if label != "cold" and hits == 0:
                sys.exit(f"equiv.py: no module was checked from its record after '{label}'")
        if label != "cold" and proved == 0:
            sys.exit(f"equiv.py: no module was proven from its record after '{label}'")
        for k, _ in cmds:
            if inc[k] != clean[k]:
                print(f"DIFFERENT after '{label}' ({name}): {k}")
                sys.stdout.writelines(difflib.unified_diff(
                    clean[k].splitlines(True), inc[k].splitlines(True),
                    "clean", "incremental"))
                sys.exit(1)
        print(f"same after '{label}' ({name}): {', '.join(k for k, _ in cmds)}"
              + (f" (from their records: {hits} modules checked" if hits is not None else " (")
              + (f", {proved} proven)" if proved is not None else ")"))


if __name__ == "__main__":
    main()
