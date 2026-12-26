"""RFC 0031: compare one-line .fc and .fcs probes with the editor grammar.

Run with --fastc PATH --grammar PATH after installing the grammar's CLI.
The default runs all cases. --core selects the common 1.4 syntax subset.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile


CORE = {
    "module-field": "mod css { struct CodePoint { c: u32, } }",
    "left-group": "fn pick(x: i32) -> i32 { let y: i32 = (x + 1) * 2; return y; }",
    "right-group": "fn pick(x: i32) -> i32 { return x + (1 * 2); }",
    "two-parameters": "fn sum(x: i32, y: i32) -> i32 { return x + y; }",
    "contract": "@requires(x > 0) fn id(x: i32) -> i32 { return x; }",
    "nested": "mod a { mod b { fn zero() -> i32 { return 0; } } }",
}
NEGATIVE = {
    "mixed": "fn f(x: i32) -> i32 { return x + 1 * 2; }",
    "subtraction": "fn f(x: i32) -> i32 { return x - 1 - 2; }",
    "missing-semicolon": "fn f(x: i32) -> i32 { return x }",
    "missing-brace": "mod css { struct Point { x: i32, }",
    "trailing-junk": "fn zero() -> i32 { return 0; } )",
    "bad-parameter": "fn id(x:) -> i32 { return x; }",
    "contract-chain": "@requires(a && b && c) fn flag(a: bool, b: bool, c: bool) -> void {}",
    "ghost-type": "fn f() -> void { ghost let y = 1; }",
    "empty-array": "fn f() -> void { let a: arr(i32, 0) = []; }",
}
NEXT = {
    "ieee-cast": "fn bits(x: f32ieee) -> u32 { return bit_cast(u32, x); }",
    "float-predicate": "fn finite(x: f64ieee) -> bool { return is_finite(x); }",
    "wide-product": "fn high(x: u64, y: u64) -> u64 { return mul_hi(x, y); }",
    "function-flags": "@terminates @export_checked fn done() -> void {}",
    "wrapping": "@overflow(wrap) fn sum(a: u8, b: u8) -> u8 { return a + b; }",
    "inferred-local": "fn compact(x: i32) -> i32 { let y = x; return y; }",
    "implicit-void": "fn empty() {}",
    "generic-enum": "enum Maybe[T] { Nothing, Just(T), }",
    "character": "fn newline() -> u8 { return '\\n'; }",
    "array": "fn f() -> i32 { let a: arr(i32, 2) = [1, 2]; return at(a, 0); }",
    "repeat": "fn run() { let x = [1; 2]; }",
}
# Tree-sitter shares a root for source and specification files. Exercise
# spec declarations here; the compiler enforces spec-only file contents.
SPECS = {
    "signature": "spec fn id(x: i32) -> i32;",
    "opaque": "type Store; spec fn size(s: ref(Store)) -> usize;",
    "refinement": "type N = i32 where self >= 0; spec fn next(x: N) -> N;",
    "predicate": "pred positive(x: i32) = x > 0; @requires(positive(x)) spec fn f(x: i32) -> void;",
    "postcondition": "@ensures(result == (x + 1)) spec fn next(x: i32) -> i32;",
}
BAD_SPECS = {
    "generic-spec": "spec fn id[T](x: T) -> T;",
    "spec-body": "spec fn f(x: i32) -> void {}",
    "spec-return": "spec fn f(x: i32);",
    "spec-semicolon": "spec fn f(x: i32) -> void",
    "spec-chain": "@requires(a && b && c) spec fn f(a: bool, b: bool, c: bool) -> void;",
}
BAD_NEXT = {
    "missing-multiplier": "fn f(x: u64) -> u64 { return mul_hi(x); }",
    "extra-float-argument": "fn f(x: f32ieee) -> bool { return is_nan(x, x); }",
    "missing-bit-cast-value": "fn f() -> u32 { return bit_cast(u32); }",
}
CHAINS = ("+", "*", "&&", "||", "&", "|", "^")
OPERATORS = CHAINS + ("-", "/", "%", "==", "!=", "<", "<=", ">", ">=", "<<", ">>")
for operator in CHAINS:
    typ = "bool" if operator in ("&&", "||") else "i32"
    NEXT[f"chain-{len(NEXT)}"] = (
        f"fn many(a: {typ}, b: {typ}, c: {typ}) -> {typ} "
        f"{{ return a {operator} b {operator} c; }}"
    )

# Byte ranges of bindings and grouping are comparable even when the two
# trees have different wrappers or order annotations differently.
KINDS = {
    "parameter": "param", "let_declaration": "let",
    "field_declaration": "field", "binary_expression": "bin",
    "parenthesized_expression": "paren", "block": "block",
    "enum_variant": "variant",
    "array_expression": "array",
}


def project(text, editor):
    if editor:
        nodes = re.findall(r"\((\w+) \[0, (\d+)\] - \[0, (\d+)\]", text)
        return sorted((KINDS[k], int(a), int(b)) for k, a, b in nodes if k in KINDS)
    nodes = re.findall(r"\((\w+)@(\d+):(\d+)", text)
    # The compiler folds a chain left and adds a synthetic parenthesis
    # exactly coextensive with its inner binary node. Real parens extend
    # beyond that node, and remain part of the comparison.
    binaries = {(a, b) for k, a, b in nodes if k == "bin"}
    return sorted((k, int(a), int(b)) for k, a, b in nodes if k in KINDS.values()
                  and not (k == "paren" and (a, b) in binaries))


def compare(fc, ts, grammar, path, valid):
    rust = subprocess.run([fc, "dump-syntax", path], capture_output=True,
                          text=True, check=True, timeout=30).stdout.strip()
    tree = subprocess.run([ts, "parse", path], cwd=grammar, capture_output=True,
                          text=True, timeout=60)
    if not rust.startswith("(") and rust != "error":
        raise RuntimeError(f"unexpected compiler output: {rust!r}")
    if not tree.stdout.startswith("(source_file ") or tree.returncode not in (0, 1):
        raise RuntimeError(f"tree-sitter failed: {tree.stderr}\n{tree.stdout}")
    recovered = bool(re.search(r"\((ERROR|MISSING)\b", tree.stdout))
    if recovered != (tree.returncode == 1):
        raise RuntimeError(f"inconsistent tree-sitter result: {tree.stdout}")
    if (rust != "error") != valid or (not recovered) != valid:
        return f"expected valid={valid}, compiler={rust != 'error'}, editor={not recovered}"
    if valid:
        if not tree.stdout.startswith("(source_file [0, 0] - [1, 0]"):
            return "editor tree does not cover the entire file"
        a, b = project(rust, False), project(tree.stdout, True)
        if path.suffix == ".fcs":
            # Rust lowers signatures to empty blocks and predicates to
            # implicit return blocks. Neither has braces in the spec.
            a = [node for node in a if node[0] != "block"]
        if not a or a != b:
            return f"compiler nodes={a}, editor nodes={b}"
    return None


def operator_cases():
    """RFC 0010 is syntactic: even ill-typed combinations must group consistently."""
    for i, left in enumerate(OPERATORS):
        for j, right in enumerate(OPERATORS):
            expr = f"a {left} b {right} c"
            valid = left == right and left in CHAINS
            yield f"return-{i}-{j}.fc", f"fn f() {{ return {expr}; }}", valid
            yield f"condition-{i}-{j}.fc", f"fn f() {{ if {expr} {{}} }}", valid
            yield f"requires-{i}-{j}.fcs", f"@requires({expr}) spec fn f(x: i32) -> void;", False
        for side, grouped in [("lhs", f"(a {left} b) + c"), ("rhs", f"a + (b {left} c)")]:
            yield f"group-{side}-{i}.fc", f"fn f() {{ return {grouped}; }}", True
            yield f"group-{side}-{i}.fcs", f"@requires({grouped}) spec fn f(x: i32) -> void;", True


def literals(node):
    if isinstance(node, dict):
        if node.get("type") == "STRING":
            yield node["value"]
        for child in node.values():
            yield from literals(child)
    elif isinstance(node, list):
        for child in node:
            yield from literals(child)


def inventory(fc, grammar, work):
    root = Path(__file__).resolve().parents[1]
    reference = (root / "docs/rfcs/0031-stability.md").read_text(encoding="utf-8")
    section = reference.split("### Reserved inventory\n", 1)[1].split("\n## ", 1)[0]
    groups = re.findall(r"```text\n(.*?)\n```", section, re.S)
    words = " ".join(groups).split()
    expected = set(words)
    if len(groups) != 3 or len(expected) != len(words):
        raise ValueError("expected three disjoint RFC 0031 token lists without duplicates")

    def check(label, actual, wanted):
        if actual != wanted:
            raise ValueError(f"{label}: missing {sorted(wanted - actual)}, "
                             f"unexpected {sorted(actual - wanted)}")

    rust = (root / "crates/fastc/src/lexer/token.rs").read_text(encoding="utf-8")
    fixed = set(re.findall(r'#\[token\("([^"]+)"', rust))
    reserved = set(re.search(r'"@\(([\w|]+)\)"', rust).group(1).split("|"))
    reasons = rust.split("pub const RESERVED_ANNOTATIONS:", 1)[1].split("];", 1)[0]
    check("reserved annotations", set(re.findall(r'\("(\w+)",', reasons)), reserved)
    annotations = {"@" + word for word in reserved}
    check("Rust lexer", fixed | annotations, expected)
    table = (root / "selfhost/src/tokens.fc").read_text(encoding="utf-8")
    tokens = re.findall(r'bytes\("([^"]+)"\)', table)
    for category, group in zip(("KW", "ANN", "PUNCT"), groups):
        start, end = (int(re.search(fr"{category}_{bound}: u8 = (\d+);", table).group(1))
                      for bound in ("FIRST", "LAST"))
        entries = tokens[start:end + 1]
        check(f"self-hosted {category}", set(entries), set(group.split()))
        if len(entries) != len(set(entries)):
            raise ValueError(f"duplicate self-hosted {category} token")

    # Compare actual token identities and byte offsets, including shared prefixes.
    path = Path(work, "inventory.fc")
    path.write_bytes(" ".join(words).encode("ascii"))
    dump = subprocess.check_output([fc, "dump-syntax", "--tokens", path], text=True, timeout=30)
    offset = 0
    lines = []
    for word in words:
        lines.append(f"{word} {offset} {offset + len(word)}")
        offset += len(word) + 1
    lines.append(f"eof {offset - 1} {offset - 1}")
    if dump.splitlines() != lines:
        raise ValueError("compiler token identities or spans differ from RFC 0031")

    # No productions yet: the editor accepts these via identifier / attribute.
    generic = annotations | set("capture dyn frozen view unwrap unwrap_err to_raw to_rawm "
                                "from_raw from_rawm from_raw_unchecked from_rawm_unchecked".split())
    contextual = set("O always arena bounded effect embed exists forall ghost in io match never "
                     "no_explicit null on pred pure spec test type where wrap".split())
    strings = set(literals(json.loads((grammar / "src/grammar.json").read_text(encoding="utf-8"))))
    check("editor grammar", strings, (expected - generic) | contextual | {'"', '/*', '//', '//!', '///', '////'})
    print(f"{len(expected)} fixed tokens checked ({len(generic)} generic editor spellings)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True, type=Path)
    parser.add_argument("--grammar", required=True, type=Path)
    parser.add_argument("--core", action="store_true")
    args = parser.parse_args()
    grammar = args.grammar.resolve()
    ts = grammar / "node_modules/tree-sitter-cli" / (
        "tree-sitter.exe" if sys.platform == "win32" else "tree-sitter")
    cases = CORE | NEGATIVE
    if not args.core:
        cases.update(NEXT)
        cases.update(BAD_NEXT)
        cases.update(SPECS)
        cases.update(BAD_SPECS)
    probes = []
    for name, source in cases.items():
        suffix = ".fcs" if name in SPECS or name in BAD_SPECS else ".fc"
        probes.append((name + suffix, source, name not in NEGATIVE and name not in BAD_SPECS
                       and name not in BAD_NEXT))
    if not args.core:
        probes.extend(operator_cases())
    failures = 0
    with tempfile.TemporaryDirectory() as work:
        if not args.core:
            inventory(args.fastc.resolve(), grammar, work)
        for name, source, valid in probes:
            path = Path(work, name)
            path.write_bytes(source.encode("ascii") + b"\n")
            reason = compare(args.fastc.resolve(), ts, grammar, path, valid)
            if reason:
                print(f"{name}: {reason}", file=sys.stderr)
                failures += 1
    print(f"{len(probes) - failures}/{len(probes)} parser probes agreed")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
