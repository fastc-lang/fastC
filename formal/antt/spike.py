"""Offline VIR query experiment (#34). Never feeds a result back to fastC."""

import argparse
import itertools
import json
import operator
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path


HERE = Path(__file__).resolve().parent
# Independent reference for checks.fc: (reaches the site, operation is safe).
CASES = {
    "difference": ("y - x", lambda b, x, y: (b and x < y, y - x >= 0)),
    "quotient": ("x / y", lambda b, x, y: (not b and x <= y and x != y, y != 0)),
    "unsafe_difference": ("x - y", lambda b, x, y: (b and x < y, x - y >= 0)),
    "unsafe_quotient": ("x / y", lambda b, x, y: (not b and x <= y, y != 0)),
}

# Match Query::script in full. In particular, never drop a second assertion,
# an extra assumption, a nontrivial else branch or a change of signedness.
HEADER = """(set-option :rlimit 10000000)
(set-logic QF_BV)
(declare-const p.enabled Bool)
(declare-const p.x (_ BitVec 8))
(declare-const p.y (_ BitVec 8))
"""
FOOTER = "(check-sat)\n(get-model)\n"
ASSERT = re.compile(
    r"\(assert \(not \(and \(=> (?P<guard>.+) (?P<goal>\(.+\))\) "
    r"\(=> \(not (?P=guard)\) true\)\)\)\)\n"
)


def translate(script):
    if len(script) > 512 or not script.startswith(HEADER) or not script.endswith(FOOTER):
        raise ValueError("unsupported query envelope")
    match = ASSERT.fullmatch(script[len(HEADER):-len(FOOTER)])
    if not match:
        raise ValueError("expected one guarded safety check")
    guard, goal = match.groups()
    # In unsigned order, x <= y and x != y iff x < y.
    if guard == "(and (and (not p.enabled) (bvule p.x p.y)) (distinct p.x p.y))":
        guard = "(and (not p.enabled) (bvult p.x p.y))"
    condition = re.fullmatch(
        r"\(and (p\.enabled|\(not p\.enabled\)) \((bvult|bvule) p\.x p\.y\)\)", guard
    )
    if not condition:
        raise ValueError("unsupported guard")
    flag, order = condition.groups()
    premises = ["b < 2", "x < 256", "y < 256",
                "0 < b" if flag == "p.enabled" else "b < 1",
                "x < y" if order == "bvult" else "x ≤ y"]
    subtraction = re.fullmatch(r"\(bvule p\.([xy]) p\.([xy])\)", goal)
    if subtraction:
        conclusion = " ≤ ".join(subtraction.groups())
    elif goal == "(distinct p.y (_ bv0 8))":
        conclusion = "0 < y"
    else:
        raise ValueError("unsupported safety predicate")
    return " → ".join([*premises, conclusion])


def exhaustive(name, statement):
    """Read back the emitted inequalities and compare even vacuous paths."""
    comparisons = [part.split() for part in statement.split(" → ")]
    compare = {"<": operator.lt, "≤": operator.le}
    reference = CASES[name][1]
    failures = 0
    first = None
    for b, x, y in itertools.product(range(2), range(256), range(256)):
        values = {"b": b, "x": x, "y": y, "0": 0, "1": 1, "2": 2, "256": 256}
        *conditions, safe = [
            compare[op](values[l], values[r])
            for l, op, r in comparisons
        ]
        reached = all(conditions)
        if (reached, safe) != reference(b, x, y):
            raise ValueError(f"{name}: translation mismatch at {(b, x, y)}")
        if reached and not safe:
            first = first or (b, x, y)
            failures += 1
    if bool(failures) != name.startswith("unsafe_"):
        raise ValueError(f"{name}: unexpected safety outcome")
    print(f"{name}: {failures}/131072 violations; first (b,x,y)={first}")


def reject_mutations(script):
    for old, new in [
        ("BitVec 8", "BitVec 16"),
        ("bvule", "bvsle"),
        ("(not (and p.enabled", "(not (and false"),
        (" true)", " false)"),
        ("(check-sat)", "(assert false)\n(check-sat)"),
    ]:
        try:
            translate(script.replace(old, new))
        except ValueError:
            continue
        raise ValueError(f"accepted unsupported mutation: {old} -> {new}")


def replay(fastc, work, scripts):
    """Rebuild from the fixture, check all answers, then join by obligation ID."""
    bundle = work / "bundle"
    subprocess.run([fastc, "prove", HERE / "checks.fc", "--level", "V2",
                    "--cache-dir", work / "cache", "--bundle", bundle],
                   check=True, timeout=90)
    subprocess.run([fastc, "recheck", bundle], check=True, timeout=90)
    manifest = json.loads((bundle / "manifest.json").read_text(encoding="utf-8"))
    checks = json.loads((bundle / "report.json").read_text(encoding="utf-8"))["checks"]
    if (manifest["schema"] != "fastc.bundle.v1"
            or sorted(c["function"] for c in checks) != sorted(CASES)):
        raise ValueError("unexpected bundle or checks")
    for check in checks:
        name = check["function"]
        safe = not name.startswith("unsafe_")
        if (check["goal"] != CASES[name][0] or check["check_removed"] != safe
                or check["status"] != ("proven" if safe else "runtime")
                or (safe and check.get("tier") != "smt")):
            raise ValueError(f"{name}: unexpected fastC verdict")
        # SAT can also have a model-minimization query with the same ID.
        primary = []
        for query in manifest["queries"]:
            if query["obligations"] == [check["id"]]:
                text = (bundle / query["file"]).read_text(encoding="ascii")
                if "\n(minimize " not in text:
                    primary.append((text, query["answer"]))
        if primary != [(scripts[name], "unsat" if safe else "sat")]:
            raise ValueError(f"{name}: missing, changed or ambiguous primary query")
        print(f"{name}: matched {check['id']}")


def emit(root, name, statement):
    src = root / "src"
    src.mkdir(parents=True)
    (root / "antt-project.json").write_text(
        '{"name":"spike","src":"src","native-extensions":["nat"]}\n', encoding="utf-8"
    )
    code = ("from Prim.Native.Nat use ℕ, ◌<◌, ◌≤◌\n\n"
            f"pub {name} : (b x y : ℕ) → {statement}\n"
            f"{name} b x y hb hx hy flag order = omega\n")
    (src / "Lib.antt").write_text(code, encoding="utf-8", newline="\n")
    print(code)


def check_antt(project, name, cache):
    cache.mkdir()
    env = dict(os.environ, ANTT_CACHE_DIR=str(cache))
    run = subprocess.run(["antt", "check", "src"], env=env, cwd=project, timeout=90,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8")
    print(run.stdout)
    if name.startswith("unsafe_"):
        diagnostic = " ".join(run.stdout.split())
        if run.returncode != 1 or "the goal does not follow from what it read" not in diagnostic:
            raise ValueError(f"{name}: expected omega's counterexample diagnostic")
        return
    run.check_returncode()
    subprocess.run(["antt-core", "--kernel", "proved", "--allow-native-ext", "nat",
                    "--show", f"spike.{name}", cache], cwd=project, check=True, timeout=90)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", help="also rebuild and recheck with this fastc and Z3")
    parser.add_argument("--emit", type=Path, help="keep the four projects in a new directory")
    parser.add_argument("--check", action="store_true", help="require antt and antt-core on PATH")
    args = parser.parse_args()
    if args.check and not all(shutil.which(tool) for tool in ("antt", "antt-core")):
        parser.error("AnTT NOT run: --check requires antt and antt-core on PATH")
    scripts = {n: (HERE / "queries" / f"{n}.smt2").read_text(encoding="ascii") for n in CASES}
    reject_mutations(scripts["difference"])
    with tempfile.TemporaryDirectory(dir=HERE) as temp:
        work = Path(temp)
        if args.fastc:
            replay(args.fastc, work, scripts)
        output = args.emit or work / "projects"
        output.mkdir()
        for name, script in scripts.items():
            statement = translate(script)
            exhaustive(name, statement)
            emit(output / name, name, statement)
            if args.check:
                check_antt(output / name, name, work / name)
    if not args.check:
        print("AnTT NOT run: candidates only.")


if __name__ == "__main__":
    main()
