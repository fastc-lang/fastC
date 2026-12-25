#!/usr/bin/env python3
"""V3 adoption (#285): how many of the repository's programs pass V3, before
and after `fastc fix --v3`.

The corpus is every `examples/**/*.fc` file and every documentation block
(```fastc, under documentation/docs/ and docs/) that has a `main` and is
meant to compile (not `expect-error`, `expect-cc-error`, `fragment` or
`project`). Each program is proven with `fastc prove --level V3`; then a
copy gets `fastc fix --v3 --write` and is proven again. A program passes
when the verdict passes (`verdict.passes`).

    python3 -I benchmarks/v3-adoption/run.py --fastc target/release/fastc \
        [--jobs 8] [--trials 64] [--out results.json] [--check baseline.json]

`--check` fails (exit 1) when fewer programs pass after the fix than the
baseline records, minus `--tolerance` (Z3 releases differ a little).
Needs z3 on PATH. Writes nothing in the repository.
"""

import argparse
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SKIP_MARKERS = ("expect-error", "expect-cc-error", "fragment", "project")


def corpus(repo: Path) -> list[dict]:
    """Every program: {name, kind, source, root} (root: a directory to copy
    for examples that load modules or have a fastc.toml)."""
    progs = []
    for p in sorted((repo / "examples").rglob("*.fc")):
        rel = p.relative_to(repo).as_posix()
        if "/src/" in rel and p.name != "main.fc":
            continue  # a module of a project example; proven through main.fc
        root = p.parent
        for d in [p.parent, *p.parent.parents]:
            if d == repo / "examples":
                break
            if (d / "fastc.toml").exists():
                root = d
                break
        progs.append({"name": rel, "kind": "example", "path": p, "root": root})
    for base in ("documentation/docs", "docs"):
        for p in sorted((repo / base).rglob("*.md")):
            lines = p.read_text(encoding="utf-8").split("\n")
            i = 0
            while i < len(lines):
                if lines[i].strip() == "```fastc":
                    j = i + 1
                    while j < len(lines) and lines[j].strip() != "```":
                        j += 1
                    marker = lines[i - 1] if i > 0 else ""
                    src = "\n".join(lines[i + 1:j]) + "\n"
                    skip = "doc-test" in marker and any(m in marker for m in SKIP_MARKERS)
                    if not skip and re.search(r"\bfn main\s*\(", src):
                        progs.append({"name": f"{p.relative_to(repo).as_posix()}:{i + 1}",
                                      "kind": "docs", "source": src})
                    i = j
                i += 1
    return progs


def prove(fastc: str, path: Path, cwd: Path, env: dict) -> dict:
    r = subprocess.run([fastc, "prove", "--level", "V3", "--no-suggest", "--output-format", "json", str(path)],
                       capture_output=True, text=True, cwd=cwd, env=env, timeout=1800)
    try:
        v = json.loads(r.stdout)
    except ValueError:
        return {"error": (r.stderr or r.stdout).strip()[-300:]}
    verdict = v.get("verdict") or {}
    if v.get("status") == "error":
        return {"error": "does not compile"}
    kinds: dict[str, int] = {}
    for b in verdict.get("blocking") or []:
        k = b.get("clause") or b.get("kind") or "?"
        if b.get("function") == "main":
            k += " in main"
        kinds[k] = kinds.get(k, 0) + 1
    blockers = [{"function": b.get("function"), "clause": b.get("clause") or b.get("kind"),
                 "goal": (b.get("goal") or "")[:120], "reason": (b.get("reason") or "")[:200]}
                for b in verdict.get("blocking") or []]
    return {"passes": bool(verdict.get("passes")), "blocking": len(verdict.get("blocking") or []),
            "kinds": kinds, "blockers": blockers}


def run_one(prog: dict, fastc: str, trials: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="fastc-v3a-") as t:
        t = Path(t)
        env = dict(os.environ, XDG_CACHE_HOME=str(t / "xdg"))
        if prog["kind"] == "example":
            dst = t / "prog"
            shutil.copytree(prog["root"], dst, ignore=shutil.ignore_patterns(".fastc", "build", "target"))
            path = dst / prog["path"].relative_to(prog["root"])
        else:
            dst = t
            path = t / "main.fc"
            path.write_text(prog["source"])
        before = prove(fastc, path, path.parent, env)
        out = {"name": prog["name"], "kind": prog["kind"], "before": before}
        if before.get("passes") or "error" in before:
            out["after"] = before
            out["added"] = []
            return out
        r = subprocess.run([fastc, "fix", "--v3", "--write", "--trials", str(trials), "--output-format", "json",
                            str(path)], capture_output=True, text=True, cwd=path.parent, env=env, timeout=3600)
        try:
            fix = json.loads(r.stdout)
        except ValueError:
            fix = {"added": [], "error": (r.stderr or r.stdout).strip()[-300:]}
        out["added"] = [{"function": a["function"], "kind": a["kind"], "clauses": a["clauses"]}
                        for a in fix.get("added", [])]
        out["after"] = prove(fastc, path, path.parent, env)
        return out


def summary(results: list[dict]) -> dict:
    s = {}
    for kind in ("example", "docs"):
        rs = [r for r in results if r["kind"] == kind]
        s[kind] = {
            "programs": len(rs),
            "pass_before": sum(1 for r in rs if r["before"].get("passes")),
            "pass_after": sum(1 for r in rs if r["after"].get("passes")),
            "fixed_with_clauses": sum(1 for r in rs if r["added"]),
            "clauses_added": sum(len(a["clauses"]) for r in rs for a in r["added"]),
        }
    tot = {k: s["example"][k] + s["docs"][k] for k in s["example"]}
    s["total"] = tot
    return s


def table(s: dict) -> str:
    rows = ["| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added |",
            "|---|---|---|---|---|---|"]
    for k, label in (("example", "examples/"), ("docs", "documentation blocks"), ("total", "total")):
        r = s[k]
        pct = lambda n: f"{n} ({100.0 * n / r['programs']:.0f}%)" if r["programs"] else "0"
        rows.append(f"| {label} | {r['programs']} | {pct(r['pass_before'])} | {pct(r['pass_after'])} | "
                    f"{r['fixed_with_clauses']} | {r['clauses_added']} |")
    return "\n".join(rows)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--fastc", default=str(REPO / "target" / "release" / "fastc"))
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--trials", type=int, default=64, help="fastc fix --v3 --trials")
    ap.add_argument("--only", help="regex: only programs whose name matches")
    ap.add_argument("--out", help="write every program's result here (JSON)")
    ap.add_argument("--check", help="baseline JSON (a previous --out): fail if fewer pass after the fix")
    ap.add_argument("--tolerance", type=int, default=3)
    a = ap.parse_args()
    # Programs run in temporary directories: a relative --fastc would not
    # resolve there.
    if os.sep in a.fastc or (os.altsep and os.altsep in a.fastc):
        a.fastc = str(Path(a.fastc).resolve())
    if shutil.which("z3") is None and not os.environ.get("FASTC_Z3"):
        print("z3 is required", file=sys.stderr)
        return 2
    progs = corpus(REPO)
    if a.only:
        progs = [p for p in progs if re.search(a.only, p["name"])]
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        results = list(ex.map(lambda p: run_one(p, a.fastc, a.trials), progs))
    s = summary(results)
    print(table(s))
    if a.out:
        Path(a.out).write_text(json.dumps({"summary": s, "programs": results}, indent=1) + "\n")
    if a.check:
        base = json.loads(Path(a.check).read_text())["summary"]
        failed = False
        for k in ("example", "docs"):
            if s[k]["pass_after"] + a.tolerance < base[k]["pass_after"]:
                print(f"{k}: {s[k]['pass_after']} pass V3 after the fix, the baseline has "
                      f"{base[k]['pass_after']} (tolerance {a.tolerance})", file=sys.stderr)
                failed = True
        if failed:
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
