"""RFC 0031: compare .fc and .fcs probes with the editor grammar.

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
    "implication": "@requires(x > 0 ==> y > 0 ==> z == 1) fn f() {}",
    "membership": "@requires(x in 0..=3 ==> y in {0, 1, 2, 3}) fn f() {}",
    "open-range": "@requires(x in 0..3) fn f() {}",
    "predicate-set": "pred space(x: u8) = x in {0x09, 10, 32};",
    "predicate-arrow": "pred p(a: bool, b: bool) = a && b && a ==> (b ==> a);",
    "predicate-quantifier": "pred p(a: bool, b: bool) = forall(i in 0..3, a && b && a ==> b);",
    "grouped-implication": "fn f() { @assert((a ==> b) ==> c); }",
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
    "nested-chain": "@requires((a && b && c)) fn f() {}",
    "body-implication": "fn f() { return a ==> b; }",
    "body-set": "fn f() { return x in {1}; }",
    "empty-set": "@requires(x in {}) fn f() {}",
    "trailing-set": "@requires(x in {1,}) fn f() {}",
    "missing-range-end": "@requires(x in 0..) fn f() {}",
    "body-quantifier-arrow": "fn f() { return forall(i in 0..3, a ==> b); }",
    "split-implication": "@requires(a == > b) fn f() {}",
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
    "empty-generics": "spec fn id[](x: i32) -> i32;",
    "validator": "@validator @verify(V3) @panics(never) spec fn valid(x: u8) -> bool;",
    "example": "@example(id(1) == 1) @ensures(result == x) spec fn id(x: i32) -> i32;",
    "signature": "spec fn id(x: i32) -> i32;",
    "opaque": "type Store; spec fn size(s: ref(Store)) -> usize;",
    "refinement": "type N = i32 where self >= 0; spec fn next(x: N) -> N;",
    "predicate": "pred positive(x: i32) = x > 0; @requires(positive(x)) spec fn f(x: i32) -> void;",
    "implied-result": "@ensures(x > 0 ==> result > 0) spec fn id(x: i32) -> i32;",
    "member-result": "@ensures(result in {1, 2}) spec fn id(x: i32) -> i32;",
    "half-open-result": "@ensures(result in 0..3) spec fn pick() -> i32;",
    "predicate-chain": "pred all(a: bool, b: bool) = a && b && a; spec fn f() -> void;",
    "predicate-implication": "pred p(a: bool, b: bool) = a ==> b; spec fn f() -> void;",
    "postcondition": "@ensures(result == (x + 1)) spec fn next(x: i32) -> i32;",
}
BAD_SPECS = {
    "spec-variadic": "spec fn f(x: i32, ...) -> void;",
    "generic-spec": "spec fn id[T](x: T) -> T;",
    "spec-body": "spec fn f(x: i32) -> void {}",
    "spec-return": "spec fn f(x: i32);",
    "spec-semicolon": "spec fn f(x: i32) -> void",
    "spec-chain": "@requires(a && b && c) spec fn f(a: bool, b: bool, c: bool) -> void;",
    "nested-spec-chain": "@requires(p(a && b && c)) spec fn f() -> void;",
    "predicate-split": "pred p(a: bool, b: bool) = a == > b; spec fn f() -> void;",
}
for i, attribute in enumerate(("@stack(<= 64)", "@implements(a::b)", "@test",
                               "@panics(no_explicit)", "@panics(always)", "@pure")):
    for prefix in ("", "@requires(x > 0) "):
        name = f"spec-attribute-{i}-{int(bool(prefix))}"
        BAD_SPECS[name] = f"{prefix}{attribute} spec fn f(x: i32) -> void;"
        NEXT[name + "-source"] = f"{prefix}{attribute} fn f(x: i32) -> void {{}}"
BAD_NEXT = {
    "nested-spec": "mod m { spec fn f(x: i32) -> void; }",
    "nested-opaque-spec": "mod m { type Store; }",
    "nested-tests": "mod m { test { fn f() {} } }",
    "nested-named-test": 'mod m { test "simple" {} }',
    "spec-in-test": "test { spec fn f(x: i32) -> void; }",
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


def editor_nodes(text, source):
    # Both frontends count bytes. Keep the CR in each CRLF line.
    starts = [0] + [m.end() for m in re.finditer(b"\n", source)]
    nodes = re.findall(r"\((\w+) \[(\d+), (\d+)\] - \[(\d+), (\d+)\]", text)
    for kind, row, col, end_row, end_col in nodes:
        a = starts[int(row)] + int(col)
        b = starts[int(end_row)] + int(end_col)
        if kind in KINDS:
            yield KINDS[kind], a, b
        elif kind == "membership_expression":
            # The compiler emits one comparison per literal and a
            # left-associated join after each subsequent literal.
            ends = [starts[int(er)] + int(ec) for k, sr, sc, er, ec in nodes
                    if k == "integer_literal" and a <= starts[int(sr)] + int(sc)
                    and starts[int(er)] + int(ec) <= b]
            if not ends:
                raise ValueError("membership without literals")
            yield "bin", a, b
            if len(ends) > 1:
                for end in ends:
                    yield "bin", a, end
                for end in ends[1:-1]:
                    yield "bin", a, end
        elif kind == "assignment_statement":
            # The compiler expands a simple compound assignment to a
            # binary expression spanning the statement up to its semicolon.
            if re.match(rb"\w+\s*(?:<<|>>|[-+*/%&|^])=", source[a:b]):
                yield "bin", a, b - 1


def compiler_nodes(text):
    nodes = re.findall(r"\((\w+)@(\d+):(\d+)", text)
    # Chain and implication lowering add synthetic parens coextensive
    # with their operands. Real parens include two extra delimiter bytes.
    # A named predicate lowers to a synthetic block covering exactly its
    # return statement. A written block also spans both braces.
    result = []
    for i, (kind, a, b) in enumerate(nodes):
        if kind not in KINDS.values():
            continue
        if i + 1 < len(nodes) and nodes[i + 1][1:] == (a, b):
            if kind == "paren" or (kind == "block" and nodes[i + 1][0] == "return"):
                continue
        result.append((kind, int(a), int(b)))
    return sorted(result)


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
        source = path.read_bytes()
        rows = source.count(b"\n")
        if not tree.stdout.startswith(f"(source_file [0, 0] - [{rows}, 0]"):
            return "editor tree does not cover the entire file"
        a, b = compiler_nodes(rust), sorted(editor_nodes(tree.stdout, source))
        if path.suffix == ".fcs":
            # Rust lowers signatures to empty blocks and predicates to
            # implicit return blocks. Neither has braces in the spec.
            a = [node for node in a if node[0] != "block"]
        if not a or a != b:
            return f"compiler nodes={a}, editor nodes={b}"
    return None


def compact_cases(fc, ts, grammar, work):
    """Pin the proposed 2.0 output without changing the 1.x default."""
    cases = {
        "bump": (
            "fn bump() -> void { let n: i32 = 1; if (n > 0) { n = (n + 1); } }",
            "fn bump() {\n    let n = 1;\n    if n > 0 {\n        n += 1;\n    }\n}",
        ),
        "refinement": (
            "type Pos = i32 where self > 0; fn pos() -> i32 { let n: Pos = 1; return n; }",
            "type Pos = i32 where self > 0;\n\nfn pos() -> i32 {\n    let n: Pos = 1;\n    return n;\n}",
        ),
        "contract": (
            "@requires((a + b) > 0) fn total(a: i32, b: i32, c: i32) -> i32 { return (a + b) + c; }",
            "@requires((a + b) > 0)\nfn total(a: i32, b: i32, c: i32) -> i32 {\n    return a + b + c;\n}",
        ),
        "grouping": (
            "fn right(a:i32,b:i32,c:i32)->i32{return a + (b + c);}",
            "fn right(a: i32, b: i32, c: i32) -> i32 {\n    return a + (b + c);\n}",
        ),
        "literal": ("fn bit() -> u8 { return cast(u8, 1); }", "fn bit() -> u8 {\n    return 1;\n}"),
        "comment": (
            "// note\nfn flag() -> void { let ok_flag: bool = true; }",
            "// note\nfn flag() {\n    let ok_flag = true;\n}",
        ),
    }
    for name, (original, expected) in cases.items():
        path = Path(work, f"compact-{name}.fc")
        for eol in ("\n", "\r\n"):
            path.write_bytes((original + "\n").replace("\n", eol).encode())
            wanted = (expected + "\n").replace("\n", eol).encode()
            for flags in ([], ["--check"], []):
                result = subprocess.run([fc, "fmt", "--compact", *flags, path],
                                        capture_output=True, timeout=30)
                if result.returncode:
                    raise RuntimeError(f"{name} {eol!r}: {result.stderr!r}")
                if path.read_bytes() != wanted:
                    raise ValueError(f"{name} {eol!r}: unexpected compact output {path.read_bytes()!r}")
            reason = compare(fc, ts, grammar, path, True)
            if reason:
                raise ValueError(f"{name} {eol!r}: {reason}")
    print(f"{len(cases)} compact forms agreed under LF and CRLF")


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
    contextual = set("==> ..= O always arena bounded effect embed exists forall ghost in io match never "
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
            compact_cases(args.fastc.resolve(), ts, grammar, work)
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
