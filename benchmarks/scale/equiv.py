#!/usr/bin/env python3
"""Incremental equals clean (#231, RFC 0015): run a scripted sequence of
edits on a scale fixture and, after each one, compare what fastC reports
with warm caches (the per-module check records, the proof caches) against
a clean run of the same sources (no caches, per-module checking off).

Usage: equiv.py --fastc target/release/fastc --work /tmp/fastc-equiv
                [--size 10k] [--steps check,prove,build,build_v3] [--daemon]

Compared after each edit:
  check  `fastc check` (text and exit code) and `fastc check
         --output-format json`
  prove  `fastc prove --output-format json` (needs z3 on PATH)
  build  `fastc build --cc` and the program it builds: exit codes, the
         program's output, and the C (the single file and every unit) and
         assumptions the build wrote (on the `_nospec` fixture: the spec
         gate refuses unapproved specs)
  build_v3  the same for `fastc build --level V3 --cc`, after `build`

With --daemon, the incremental builds go through `fastc daemon` (RFC 0015
phase 4): the daemon is started on the fixture and `FASTC_DAEMON=1` is
set for them; the clean builds never use it.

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
from pathlib import Path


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


def build_and_run(fastc, root, env, level=None, timing=None):
    """`fastc build --cc` (at `level`), then the program: their exit
    codes, the program's output, and the C (the single file and the
    units) and verdict the build wrote."""
    cmd = [fastc, "build", "--cc"] + (["--level", level] if level else [])
    if timing:
        cmd += ["--timing", "--timing-output", timing]
        if os.path.exists(timing):
            os.remove(timing)
    out = run(cmd, root, env)
    status = out.split("\n", 1)[0]
    if timing is None and "Cache hit:" in out:
        sys.exit("equiv.py: clean build reused a generated artifact")
    if timing and "Cache hit:" in out and os.path.exists(timing):
        os.remove(timing)  # the project cache answered: nothing compiled
    if status != "exit 0":
        return out
    exe = os.path.join(root, "build", "main.exe" if os.name == "nt" else "main")
    prog = run([exe], root, env)
    files = []
    rels = ["build/main.c", "build/main.h", "build/assumptions.json"]
    units = os.path.join(root, "build", "main.units")
    if os.path.isdir(units):
        rels += sorted(f"build/main.units/{n}" for n in os.listdir(units)
                       if n.endswith((".c", ".h")) and n != "fastc_runtime.h")
    for rel in rels:
        with open(os.path.join(root, rel), encoding="utf-8") as f:
            files.append(f"--- {rel}\n{f.read()}")
    return "\n".join([status, "--- program", prog] + files)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fastc", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--size", default="10k")
    ap.add_argument("--steps", default="check,prove")
    ap.add_argument("--daemon", action="store_true",
                    help="build through `fastc daemon` (the incremental runs)")
    args = ap.parse_args()
    fastc = os.path.abspath(args.fastc)
    steps = set(args.steps.split(","))
    unknown = steps - {"check", "prove", "build", "build_v3"}
    if unknown:
        ap.error(f"unknown steps: {sorted(unknown)}")
    if args.daemon and not steps & {"build", "build_v3"}:
        ap.error("--daemon requires a build step")
    parent = os.path.abspath(args.work)
    os.makedirs(parent, exist_ok=True)
    # Only delete fixtures we created, never the caller's work directory.
    with tempfile.TemporaryDirectory(dir=parent, prefix="equiv-") as work:
        run_suites(fastc, work, steps, args)


def run_suites(fastc, work, steps, args):
    # `fastc build` refuses specs no person approved, so it builds the
    # fixture without them.
    if steps & {"check", "prove"}:
        suite(fastc, work, f"scale_{args.size}", steps & {"check", "prove"})
    if steps & {"build", "build_v3"}:
        suite(fastc, work, f"scale_{args.size}_nospec", steps & {"build", "build_v3"},
              args.daemon)
    print("incremental equals clean")


def suite(fastc, work, name, steps, daemon=False):
    base_env = dict(os.environ)
    base_env.pop("FASTC_CACHE_DIR", None)
    base_env.pop("FASTC_CACHE_READONLY", None)
    base_env.pop("FASTC_BUILD_CACHE", None)
    base_env.pop("FASTC_INCREMENTAL", None)
    base_env.pop("FASTC_DAEMON", None)
    inc_env = dict(base_env, XDG_CACHE_HOME=os.path.join(work, "xdg-inc-" + name))
    inc_env["FASTC_USER_CACHE_HOME"] = inc_env["XDG_CACHE_HOME"]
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
            # Preserve the fixture's exact line endings. A CRLF rewrite
            # changes every following span and invalidates module records.
            path = Path(src) / module
            text = path.read_bytes()
            originals.setdefault(module, text)
            if old.encode() not in text:
                sys.exit(f"equiv.py: {module} has no {old!r}")
            path.write_bytes(text.replace(old.encode(), new.encode(), 1))
        return go

    def restore(module):
        def go():
            (Path(src) / module).write_bytes(originals[module])
        return go

    edits = [
        ("cold", None),
        ("no-op", None),
        ("body edit", fixture_edit("body", 1)),
        ("another body edit", fixture_edit("body", 2)),
        ("contract edit", fixture_edit("contract", 3)),
        ("signature edit", fixture_edit("signature", 4)),
        ("new function", fixture_edit("newfn", 5)),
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
    builds = {"build-run": None, "build-v3-run": "V3"}
    if "build" in steps:
        cmds.append(("build-run", None))
    if "build_v3" in steps:
        cmds.append(("build-v3-run", None))

    def run_one(k, c, env, timed):
        if c:
            return run([fastc] + c, root, env)
        t = f"{timing}.{k}" if timed else None
        return build_and_run(fastc, root, env, builds[k], t)

    daemon_proc = None
    served = 0
    if daemon:
        daemon_proc = subprocess.Popen([fastc, "daemon"], cwd=root, env=inc_env,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        sock = os.path.join(root, ".fastc", "daemon.sock")
        for _ in range(100):
            if os.path.exists(sock):
                break
            import time
            time.sleep(0.05)
        inc_env = dict(inc_env, FASTC_DAEMON="1")

    for label, edit in edits:
        if edit:
            edit()
        inc = {k: run_one(k, c, inc_env, True) for k, c in cmds}
        # Identical failures (e.g. no C compiler on either path) do not
        # establish equivalence. The initial, unedited fixture must work.
        if label == "cold":
            for key, result in inc.items():
                if not result.startswith("exit 0\n"):
                    sys.exit(f"equiv.py: cold {key} failed:\n{result[:1500]}")
        # A failing check writes no timing report.
        ok = "check" in steps and inc["check"].startswith("exit 0")
        hits = json.load(open(timing))["salsa_cache_hits"] if ok else None
        proved = None
        if "prove" in steps and inc["prove-json"].startswith("exit 0"):
            proved = json.load(open(timing + ".prove"))["salsa_cache_hits"]
        # Clean: the same sources, no caches and no earlier build at all.
        stashed = []
        if daemon_proc:
            # The daemon's socket is under .fastc: stop it for the clean run.
            subprocess.run([fastc, "daemon", "--stop"], cwd=root, env=base_env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            served += daemon_proc.communicate()[1].decode().count("fastc daemon: served")
        for d in [".fastc", "build"]:
            path = os.path.join(root, d)
            if os.path.exists(path):
                aside = os.path.join(work, "stash-" + d.strip("."))
                shutil.rmtree(aside, ignore_errors=True)
                shutil.move(path, aside)
                stashed.append((aside, path))
        clean = {}
        for k, c in cmds:
            # A clean V3 build must not see the V2 build's objects or
            # proofs. Likewise, prove must not inherit check's records.
            with tempfile.TemporaryDirectory(dir=work) as xdg:
                clean_env = dict(base_env, XDG_CACHE_HOME=xdg, FASTC_USER_CACHE_HOME=xdg,
                                 FASTC_INCREMENTAL="0", FASTC_BUILD_CACHE="0", FASTC_DAEMON="0")
                clean[k] = run_one(k, c, clean_env, False)
            for d in [".fastc", "build"]:
                path = os.path.join(root, d)
                if os.path.exists(path):
                    shutil.rmtree(path)
        for aside, path in stashed:
            shutil.move(aside, path)
        if daemon_proc:
            daemon_proc = subprocess.Popen([fastc, "daemon"], cwd=root,
                                           env=dict(inc_env, FASTC_DAEMON="0"),
                                           stdout=subprocess.DEVNULL,
                                           stderr=subprocess.PIPE)
            sock = os.path.join(root, ".fastc", "daemon.sock")
            for _ in range(100):
                if os.path.exists(sock):
                    break
                import time
                time.sleep(0.05)
        if "check" in steps:
            # The incremental check must have used the module records.
            if label != "cold" and hits == 0:
                sys.exit(f"equiv.py: no module was checked from its record after '{label}'")
        if label != "cold" and proved == 0:
            sys.exit(f"equiv.py: no module was proven from its record after '{label}'")
        # A build after an edit takes the unchanged modules (and their C)
        # from their records (RFC 0015): `salsa_cache_hits` of its timing.
        built = {}
        for k in builds:
            t = f"{timing}.{k}"
            if k in inc and inc[k].startswith("exit 0") and os.path.exists(t):
                built[k] = json.load(open(t))["salsa_cache_hits"]
                os.remove(t)
                if label != "cold" and built[k] == 0:
                    sys.exit(f"equiv.py: no module was built from its record after "
                             f"'{label}' ({k})")
        for k, _ in cmds:
            if inc[k] != clean[k]:
                print(f"DIFFERENT after '{label}' ({name}): {k}")
                sys.stdout.writelines(difflib.unified_diff(
                    clean[k].splitlines(True), inc[k].splitlines(True),
                    "clean", "incremental"))
                sys.exit(1)
        print(f"same after '{label}' ({name}): {', '.join(k for k, _ in cmds)}"
              + (f" (from their records: {hits} modules checked" if hits is not None else " (")
              + (f", {proved} proven" if proved is not None else "")
              + "".join(f", {v} built ({k})" for k, v in built.items()) + ")")
    if daemon_proc:
        subprocess.run([fastc, "daemon", "--stop"], cwd=root, env=base_env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        daemon_proc.wait()
        # Every incremental build went through the daemon.
        expected = len(edits) * sum(1 for k, c in cmds if c is None)
        if served != expected:
            sys.exit(f"equiv.py: the daemon served {served} of {expected} builds")
        print(f"the daemon served all {served} incremental builds")


if __name__ == "__main__":
    main()
