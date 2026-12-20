#!/usr/bin/env python3
"""Test .pre-commit-hooks.yaml with `pre-commit try-repo` on a sample project.

Creates a fastC project in a temporary git repository and runs each hook
from this checkout (including uncommitted changes) against it:

- fastc-fmt passes on formatted files, fails on an unformatted one and
  names it;
- fastc-fmt-write formats the file, after which fastc-fmt passes;
- fastc-check passes, and fails on a type error;
- fastc-spec-check passes on the approved example spec, and fails when the
  spec is changed without approval;
- fastc-prove (manual stage) passes when z3 is on PATH.

Needs `pre-commit` and `git` on PATH.

Usage:
    python3 -I scripts/test_precommit_hooks.py [--fastc PATH]
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent


def run(cmd: list[str], cwd: Path, env: dict[str, str]) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fastc", default=str(REPO / "target" / "release" / "fastc"))
    args = ap.parse_args()
    fastc = Path(args.fastc).resolve()
    if not fastc.exists():
        print(f"fastc not found at {fastc}; build it or pass --fastc", file=sys.stderr)
        return 2
    if shutil.which("pre-commit") is None:
        print("pre-commit not on PATH (pip install pre-commit)", file=sys.stderr)
        return 2

    failures: list[str] = []
    with tempfile.TemporaryDirectory(prefix="fastc_precommit_") as tmp:
        tmp_path = Path(tmp)
        env = dict(os.environ)
        env["PATH"] = f"{fastc.parent}{os.pathsep}{env.get('PATH', '')}"
        env["XDG_CACHE_HOME"] = str(tmp_path / "cache")
        env["PRE_COMMIT_HOME"] = str(tmp_path / "pre-commit-home")
        for k, v in {
            "GIT_AUTHOR_NAME": "test",
            "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "test",
            "GIT_COMMITTER_EMAIL": "test@example.com",
        }.items():
            env[k] = v

        r = run([str(fastc), "new", "--specs", "demo"], tmp_path, env)
        if r.returncode != 0:
            print(r.stderr, file=sys.stderr)
            return 1
        proj = tmp_path / "demo"
        run(["git", "init", "-q"], proj, env)
        run(["git", "add", "-A"], proj, env)

        def hook(hook_id: str, *extra: str) -> subprocess.CompletedProcess:
            return run(
                ["pre-commit", "try-repo", str(REPO), hook_id, "--all-files", *extra],
                proj,
                env,
            )

        def expect(name: str, r: subprocess.CompletedProcess, ok: bool, text: str = "") -> None:
            out = r.stdout + r.stderr
            passed = (r.returncode == 0) == ok and text in out
            print(f"{'ok  ' if passed else 'FAIL'} {name}")
            if not passed:
                failures.append(name)
                print(out)

        expect("fastc-fmt passes on a new project", hook("fastc-fmt"), True)
        expect("fastc-check passes on a new project", hook("fastc-check"), True)
        expect("fastc-spec-check passes on approved specs", hook("fastc-spec-check"), True)

        (proj / "src" / "extra.fc").write_text("fn  helper( )->i32{return 1;}\n")
        run(["git", "add", "-A"], proj, env)
        expect(
            "fastc-fmt fails and names the unformatted file",
            hook("fastc-fmt"),
            False,
            "src/extra.fc",
        )
        expect("fastc-fmt-write formats it", hook("fastc-fmt-write"), False, "Formatted")
        run(["git", "add", "-A"], proj, env)
        expect("fastc-fmt passes after formatting", hook("fastc-fmt"), True)

        main_fc = proj / "src" / "main.fc"
        good = main_fc.read_text()
        main_fc.write_text(good + "\nfn broken() -> i32 {\n    return true;\n}\n")
        run(["git", "add", "-A"], proj, env)
        expect("fastc-check fails on a type error", hook("fastc-check"), False)
        main_fc.write_text(good)
        run(["git", "add", "-A"], proj, env)

        # Weaken the spec without approval: the gate must fail.
        spec = sorted((proj / "specs").glob("*.fcs"))[0]
        original = spec.read_text()
        weakened = "".join(
            line for line in original.splitlines(keepends=True) if not line.startswith("@ensures")
        )
        if weakened == original:
            print("FAIL could not weaken the example spec")
            failures.append("weaken spec")
        spec.write_text(weakened)
        run(["git", "add", "-A"], proj, env)
        expect("fastc-spec-check fails on an unapproved change", hook("fastc-spec-check"), False)
        spec.write_text(original)
        run(["git", "add", "-A"], proj, env)

        if shutil.which("z3", path=env["PATH"]):
            expect(
                "fastc-prove (manual stage) passes",
                hook("fastc-prove", "--hook-stage", "manual"),
                True,
            )
        else:
            print("skip fastc-prove: z3 not on PATH")

    if failures:
        print(f"\n{len(failures)} hook test(s) failed", file=sys.stderr)
        return 1
    print("\nall pre-commit hook tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
