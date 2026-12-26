#!/usr/bin/env python3
"""V3 adoption (#285): how many of the repository's programs pass V3, before
and after `fastc fix --v3`.

The corpus is every `examples/**/*.fc` file and every documentation block
(```fastc, under documentation/docs/ and docs/) that has a `main` and is
meant to compile (not `expect-error`, `expect-cc-error`, `fragment` or
`project`). Each program is proven with `fastc prove --level V3`; then a
copy gets `fastc fix --v3 --write` and is proven again. A program passes
when the verdict passes (`verdict.passes`).

Programs that deliberately keep a check that can fail (they demonstrate a
trap, a disproved call, a failing contract, or are an intermediate step of
a tutorial) are left out of the totals: a documentation block marked
`<!-- doc-test: traps -->`, an example with a line
`// v3-adoption: traps (<reason>)` (or listed in `TRAPS_PINNED` below when
a transcript pins the file's text). They are still proven (before the fix
only) and listed as excluded; `--check` requires a failing verdict with
at least one blocker for each. A compiler error is not a trap witness.
Failed tool invocations and malformed verdicts also fail the gate.

    python3 -I benchmarks/v3-adoption/run.py --fastc target/release/fastc \
        [--jobs 8] [--trials 64] [--out results.json] [--check baseline.json] [--min-percent 90]

`--check` fails (exit 1) when fewer programs pass after the fix than the
baseline records, minus `--tolerance` (Z3 releases differ a little).
`--min-percent` also requires each full corpus to reach the specified
percentage after fix, with no rounding or tolerance.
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
TRAPS_DOC = "traps"
TRAPS_EXAMPLE = re.compile(r"^\s*//\s*v3-adoption:\s*traps\b", re.M)
# Examples whose text a transcript pins (so they can't carry the comment).
TRAPS_PINNED = {
    "examples/showcase/agent-bug/before.fc":
        "the showcase's buggy version: `fastc prove` disproving its @ensures is the point "
        "(its text is pinned by expected.txt)",
}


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
        traps = rel in TRAPS_PINNED or bool(TRAPS_EXAMPLE.search(p.read_text(encoding="utf-8")))
        progs.append({"name": rel, "kind": "example", "path": p, "root": root, "traps": traps})
    for base in ("documentation/docs", "docs"):
        for p in sorted((repo / base).rglob("*.md")):
            lines = p.read_text(encoding="utf-8").split("\n")
            i = 0
            while i < len(lines):
                outer = re.match(r"(````+)", lines[i].strip())
                if outer:
                    # A longer fence quotes text that may hold ```fastc
                    # fences (e.g. a `fastc review` transcript): not programs.
                    j = i + 1
                    while j < len(lines) and lines[j].strip() != outer.group(1):
                        j += 1
                    i = j + 1
                    continue
                if lines[i].strip() == "```fastc":
                    j = i + 1
                    while j < len(lines) and lines[j].strip() != "```":
                        j += 1
                    marker = lines[i - 1] if i > 0 else ""
                    src = "\n".join(lines[i + 1:j]) + "\n"
                    words = marker.split() if "doc-test" in marker else []
                    skip = any(m in marker for m in SKIP_MARKERS) if words else False
                    if not skip and re.search(r"\bfn main\s*\(", src):
                        progs.append({"name": f"{p.relative_to(repo).as_posix()}:{i + 1}",
                                      "kind": "docs", "source": src, "traps": TRAPS_DOC in words})
                    i = j
                i += 1
    return progs


def prove(fastc: str, path: Path, cwd: Path, env: dict) -> dict:
    r = subprocess.run([fastc, "prove", "--level", "V3", "--no-suggest", "--output-format", "json", str(path)],
                       capture_output=True, text=True, cwd=cwd, env=env, timeout=1800)
    try:
        v = json.loads(r.stdout)
    except ValueError:
        return {"error": (r.stderr or r.stdout).strip()[-300:], "tool_error": True}
    if not isinstance(v, dict):
        return {"error": "expected a JSON object from prove", "tool_error": True}
    verdict = v.get("verdict") or {}
    if v.get("status") == "error":
        return {"error": "does not compile"}
    if (not isinstance(verdict, dict) or not isinstance(verdict.get("passes"), bool)
            or r.returncode != (0 if verdict["passes"] else 1)):
        return {"error": f"invalid prove verdict or exit status {r.returncode}", "tool_error": True}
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
        if prog["traps"]:
            out["traps"] = True
            out["after"] = before
            out["added"] = []
            return out
        if before.get("passes") or "error" in before:
            out["after"] = before
            out["added"] = []
            return out
        r = subprocess.run([fastc, "fix", "--v3", "--write", "--trials", str(trials), "--output-format", "json",
                            str(path)], capture_output=True, text=True, cwd=path.parent, env=env, timeout=3600)
        try:
            fix = json.loads(r.stdout)
        except ValueError:
            fix = None
        if r.returncode or not isinstance(fix, dict) or not isinstance(fix.get("added"), list):
            out["fix_error"] = f"fix exited {r.returncode}: {(r.stderr or r.stdout).strip()[-300:]}"
            fix = {"added": []}
        out["added"] = [{"function": a["function"], "kind": a["kind"], "clauses": a["clauses"]}
                        for a in fix.get("added", [])]
        out["after"] = prove(fastc, path, path.parent, env)
        return out


def summary(results: list[dict]) -> dict:
    s = {}
    for kind in ("example", "docs"):
        rs = [r for r in results if r["kind"] == kind and not r.get("traps")]
        s[kind] = {
            "programs": len(rs),
            "pass_before": sum(1 for r in rs if r["before"].get("passes")),
            "pass_after": sum(1 for r in rs if r["after"].get("passes")),
            "fixed_with_clauses": sum(1 for r in rs if r["added"]),
            "clauses_added": sum(len(a["clauses"]) for r in rs for a in r["added"]),
            "excluded_traps": sum(1 for r in results if r["kind"] == kind and r.get("traps")),
        }
    tot = {k: s["example"][k] + s["docs"][k] for k in s["example"]}
    s["total"] = tot
    return s


def table(s: dict) -> str:
    rows = ["| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added "
            "| excluded (intentional traps) |",
            "|---|---|---|---|---|---|---|"]
    for k, label in (("example", "examples/"), ("docs", "documentation blocks"), ("total", "total")):
        r = s[k]
        pct = lambda n: f"{n} ({100.0 * n / r['programs']:.1f}%)" if r["programs"] else "0"
        rows.append(f"| {label} | {r['programs']} | {pct(r['pass_before'])} | {pct(r['pass_after'])} | "
                    f"{r['fixed_with_clauses']} | {r['clauses_added']} | {r['excluded_traps']} |")
    return "\n".join(rows)


def measurement_errors(results):
    for result in results:
        name = result["name"]
        before = result["before"]
        if result.get("traps"):
            if before.get("passes"):
                yield f"{name}: marked as an intentional trap, but it passes V3; remove the marker"
            elif not before.get("blocking"):
                yield f"{name}: no V3 blocker for intentional trap: {before.get('error', 'empty verdict')}"
        elif before.get("tool_error"):
            yield f"{name}: prove failed: {before['error']}"
        elif "fix_error" in result:
            yield f"{name}: {result['fix_error']}"
        elif result["after"].get("tool_error") or ("error" in result["after"] and "error" not in before):
            yield f"{name}: prove after fix failed: {result['after']['error']}"


def adoption_errors(stats, baseline, tolerance, minimum):
    for kind in ("example", "docs"):
        passed = stats[kind]["pass_after"]
        count = stats[kind]["programs"]
        previous = baseline[kind]["pass_after"]
        if passed + tolerance < previous:
            yield (f"{kind}: {passed} pass V3 after the fix, the baseline has "
                   f"{previous} (tolerance {tolerance})")
        if minimum is not None:
            required = (count * minimum + 99) // 100
            if not count:
                yield f"{kind}: empty adoption corpus"
            elif passed < required:
                yield f"{kind}: {passed}/{count} pass after fix; {minimum}% requires {required}"


def baseline_counts(path, only, programs):
    baseline = json.loads(Path(path).read_text(encoding="utf-8"))
    if only is not None:
        rows = baseline.get("programs")
        if not isinstance(rows, list) or {r["name"] for r in rows} != {p["name"] for p in programs}:
            raise ValueError("--only needs a baseline from --out with the same selected programs")
    return baseline["summary"]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--fastc", default=str(REPO / "target" / "release" / "fastc"))
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--trials", type=int, default=64, help="fastc fix --v3 --trials")
    ap.add_argument("--only", help="regex: only programs whose name matches")
    ap.add_argument("--out", help="write every program's result here (JSON)")
    ap.add_argument("--check", help="baseline JSON (a previous --out): fail if fewer pass after the fix")
    ap.add_argument("--tolerance", type=int, default=3)
    ap.add_argument("--min-percent", type=int, help="minimum post-fix percentage in each corpus")
    a = ap.parse_args()
    if a.min_percent is not None:
        if not 1 <= a.min_percent <= 100:
            ap.error("--min-percent must be between 1 and 100")
        if not a.check or a.only is not None:
            ap.error("--min-percent requires --check on the full corpus (no --only)")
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
    if not progs:
        ap.error("no programs selected")
    if a.check:
        try:
            base = baseline_counts(a.check, a.only, progs)
        except (OSError, ValueError, KeyError, TypeError) as error:
            ap.error(f"invalid baseline: {error}")
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        results = list(ex.map(lambda p: run_one(p, a.fastc, a.trials), progs))
    s = summary(results)
    print(table(s))
    excluded = sorted(r["name"] for r in results if r.get("traps"))
    if a.out:
        Path(a.out).write_text(json.dumps({"summary": s, "excluded_traps": excluded, "programs": results},
                                          indent=1) + "\n")
    if a.check:
        failed = False
        for error in measurement_errors(results):
            print(error, file=sys.stderr)
            failed = True
        for error in adoption_errors(s, base, a.tolerance, a.min_percent):
            print(error, file=sys.stderr)
            failed = True
        if failed:
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
