"""Prepare the #104 scalar experiment. This command never runs WP."""

import argparse
from collections import Counter, defaultdict
import json
import os
from pathlib import Path
import re
import subprocess


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DEFAULT = ROOT / "target" / "frama-c"
DEMO = ROOT / "examples" / "ensures_demo.fc"
SAMPLE = ("pick_larger", "g0_area", "g0_withdraw", "g0_grow")
HEADER = "#include <stdint.h>\n#define FC_INTERNAL static\n\n"
CLAUSE = re.compile(r"^@(requires|ensures)\((.+)\)$", re.M)
FUNCTION = re.compile(
    r"^((?:@(?:requires|ensures)\(.+\)\n)+)fn (\w+)\(([^()\n]+)\) -> i32 \{", re.M)
DEFINITION = re.compile(
    r"^FC_INTERNAL int32_t (\w+)\(([^;\n]*)\) \{\n(.*?)^}", re.M | re.S)
# Exclusion evidence only: 1.6 and #404 emit different overflow handlers.
SUB_GUARD = re.compile(
    r"^ +if \(__builtin_sub_overflow\((?P<lhs>0|hi), (?P<rhs>x|lo), \(&__tmp\d+\)\)\) \{\n"
    r" +(?:fc_trap\(\)|"
    r'fc_trap_site\("overflow at (?:ensures_demo|main)\.fc:\d+ \[(?P<id>PO-[0-9a-f]{10})\]", '
    r"FC_OVERFLOW_SIGNED, \(\(uint64_t\)(?P=lhs)\), \(\(uint64_t\)(?P=rhs)\)\));\n"
    r" +}$", re.M)


def check(ok, detail):
    if not ok:
        raise ValueError(detail)


def inventory():
    """Lexical counts only. No claim to parse arbitrary fastC."""
    files = {}
    for path in sorted((ROOT / "examples").rglob("*.fc")):
        clauses = re.findall(r"^\s*@(requires|ensures)\s*\(", path.read_text(encoding="utf-8"), re.M)
        files[path.relative_to(ROOT).as_posix()] = dict(Counter(clauses))
    return files


def acsl(source, obligations, params):
    """Read predicates from source; cross-check identity and order against fastC."""
    lines = ["/*@"]
    for kind in ("requires", "ensures"):
        if kind == "ensures":
            lines.append(r"  assigns \nothing;")
        clauses = [expr for k, expr in CLAUSE.findall(source) if k == kind]
        rows = [o for o in obligations if o["clause"] == kind]
        check([(o["index"], o["goal"]) for o in rows] == list(enumerate(clauses)), source)
        for expr, row in zip(clauses, rows):
            match = re.fullmatch(r"(\w+) (>=|<=) (\w+)", expr)
            check(match, expr)
            left, op, right = match.groups()
            check(left in params if kind == "requires" else left == "result", expr)
            check(right in params or (right.isdecimal() and int(right) <= 2147483647), expr)
            if kind == "requires":
                lines.append(f"  requires {expr};")
            else:
                check(row["status"] == "proven" and not row["runtime_check"], row)
                check(re.fullmatch(r"PO-[0-9a-f]{10}", row["id"]), row)
                label = row["id"].replace("-", "_")
                lines.append(f"  ensures {label}: \\result {op} {right};")
    return "\n".join(lines) + "\n*/\n"


def scalar_definition(match, params):
    """Fail closed on changes to the emitted subset. Return the original text."""
    check(match[2] == ", ".join("int32_t " + p for p in params), match[0])
    body = re.sub(r'^#line \d+ "(?:ensures_demo|main)\.fc"\n', "", match[3], flags=re.M)
    # No calls, macros, writes to parameters or runtime checks. Keep the
    # emitted operands/operators for WP, including any incorrect ones.
    value = "(?:" + "|".join(params) + r"|[0-9]+)"
    expr = rf"(?:{value}|\(\({value} [*+-] {value}\)\))"
    ret = rf"\s*int32_t __ensures_result = {expr};\s+return __ensures_result;\s*"
    branch = rf"\s*if \({value} [<>] {value}\) \{{{ret}\}}"
    check(re.fullmatch(rf"(?:{branch})?{ret}", body), match[0])
    return match[0] + "\n"


def extract(src, emitted, report, units):
    source = src.read_text(encoding="utf-8")
    functions = {m[2]: m for m in FUNCTION.finditer(source)}
    definitions = {m[1]: m for m in DEFINITION.finditer(emitted)}
    obligations = defaultdict(list)
    for row in report["obligations"]:
        if row["clause"] in ("requires", "ensures"):
            obligations[row["function"]].append(row)
    checks = defaultdict(list)
    for row in report["checks"]:
        checks[row["function"]].append(row)

    records = []
    for name, rows in obligations.items():
        goals = [o for o in rows if o["clause"] == "ensures"]
        if not goals:
            continue
        decl = functions[name]
        definition = definitions["fc_user_abs" if name == "abs" else name]
        record = {"function": name, "goals": goals, "safety": checks[name]}
        records.append(record)
        if name == "abs" or re.fullmatch(r"g\d+_span", name):
            guard = SUB_GUARD.search(definition[3])
            check(guard and any(c["kind"] == "overflow" and not c["check_removed"]
                                and (guard["id"] is None or guard["id"] == c["id"])
                                for c in checks[name]), name)
            record["excluded"] = "checked subtraction and trap"
            continue
        check(name == "pick_larger" or re.fullmatch(r"g\d+_(area|withdraw|grow)", name), name)
        check(all(c["status"] == "proven" and c["check_removed"] for c in checks[name]), name)
        params = [p.removesuffix(": i32") for p in decl[3].split(", ")]
        check(all(re.fullmatch(r"[a-z]+", p) for p in params), decl[3])
        contract = acsl(decl[1], rows, params)
        units[name] = contract + scalar_definition(definition, params)
    check(sum(len(r["goals"]) for r in records) == source.count("\n@ensures("), src)
    return records


def smoke(out, units, cc):
    # Compile all selected definitions together and run the same concrete
    # witness on the positive and the post-emission negative control.
    for control in (False, True):
        names = ["mutant"] if control else list(units)
        includes = "".join(f'#include "units/{n}.c"\n' for n in names)
        driver = "int main(void) { return pick_larger(1, 0) == 1 ? 0 : 1; }\n"
        (out / "test.c").write_text(includes + driver, encoding="utf-8")
        exe = out / ("test.exe" if os.name == "nt" else "test")
        subprocess.run([cc, "-std=c11", "-pedantic-errors", "test.c", "-o", exe],
                       cwd=out, check=True)
        result = subprocess.run([exe], cwd=out)
        check(result.returncode == int(control), f"unexpected witness result: {result}")
    print("C witness pick_larger(1, 0): original passed, mutant failed as expected")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=DEFAULT)
    parser.add_argument("--fastc", default="fastc")
    parser.add_argument("--cc", default="clang")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    (out / "units").mkdir()
    env = dict(os.environ, FASTC_CACHE_DIR=str(out / "cache"), FASTC_SOLVER="z3")

    def fastc(*cmd):
        subprocess.run([args.fastc, *cmd], check=True, env=env)

    fastc("--version")
    fastc("bench", "--write-fixture", "contracts_10k", "--fixture-dir", out)
    files = inventory()
    print(f"examples: {len(files)} .fc files, {sum(map(bool, files.values()))} with clauses",
          sum((Counter(v) for v in files.values()), Counter()))
    units = {}
    coverage = {"examples_lexical": files}
    for key, src in [("demo", DEMO), ("fixture", out / "contracts_10k/src/main.fc")]:
        c, report = out / f"{key}.c", out / f"{key}.json"
        fastc("compile", src, "--level", "V2", "--prove", "--reproducible",
              "-o", c, "--discharge-output", report)
        records = extract(src, c.read_text(encoding="utf-8"),
                          json.loads(report.read_text(encoding="utf-8")), units)
        coverage[key] = records
        total = sum(len(r["goals"]) for r in records)
        selected = sum(len(r["goals"]) for r in records if "excluded" not in r)
        print(f"{key}: {selected}/{total} postconditions prepared")
        check((selected, total) == ((2, 3) if key == "demo" else (784, 980)), key)

    sample = HEADER + "\n".join(units[name] for name in SAMPLE)
    (out / "sample.c").write_text(sample, encoding="utf-8")
    check(sample == (HERE / "sample.c").read_text(encoding="utf-8"), "sample.c changed")
    for name, unit in units.items():
        (out / "units" / f"{name}.c").write_text(HEADER + unit, encoding="utf-8")
    original = units["pick_larger"]
    check(original.count("__ensures_result = a;") == 1, original)
    mutant = original.replace("__ensures_result = a;", "__ensures_result = b;")
    (out / "units/mutant.c").write_text(HEADER + mutant, encoding="utf-8")
    smoke(out, units, args.cc)
    (out / "coverage.json").write_text(json.dumps(coverage, indent=2), encoding="utf-8")
    print(f"{len(units)} functions prepared; WP not run. Output: {out}")


if __name__ == "__main__":
    main()
