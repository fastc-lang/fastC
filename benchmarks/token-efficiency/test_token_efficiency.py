#!/usr/bin/env python3
"""Tests for the token-efficiency harness (RFC 0010). No network.

Needs target/release/fastc for the round-trip and eval tests, and z3 on
PATH for the prove step of the eval dry run; those tests skip otherwise.

    python3 benchmarks/token-efficiency/test_token_efficiency.py
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
import compact  # noqa: E402
import corpus  # noqa: E402
import desugar  # noqa: E402
import eval_compact  # noqa: E402
import fclex  # noqa: E402

FASTC = desugar.FASTC
HAVE_FASTC = FASTC.exists()
HAVE_Z3 = shutil.which("z3") is not None and shutil.which("cc") is not None


def _native() -> bool:
    """Does the compiler implement the shorthand itself (fastC 1.6)? Then
    `fastc check` is no oracle for desugar.py, which only exists to run the
    eval with a 1.5 compiler."""
    if not HAVE_FASTC:
        return False
    return desugar.fastc_check("fn main() -> i32 {\n    let x = 0;\n    return x;\n}\n",
                               FASTC) == []


NATIVE = _native()
ONLY_15 = "needs a 1.5 compiler: fastc implements RFC 0010 natively, so desugar.py's oracle is moot"


def fn(body: str, sig: str = "fn f(a: i64, n: usize) -> i64") -> str:
    return f"{sig} {{\n{body}\n}}\n"


class Lexer(unittest.TestCase):
    def test_lossless_on_corpus(self):
        for name, src in corpus.corpus():
            self.assertEqual(fclex.join(fclex.lex(src)), src, name)
            self.assertEqual(fclex.tree_text(fclex.build_tree(fclex.lex(src))), src, name)

    def test_compact_tokens(self):
        kinds = [t.text for t in fclex.lex("x += 1; a..b; c <<= 2") if t.sig]
        self.assertIn("+=", kinds)
        self.assertIn("..", kinds)
        self.assertIn("<<=", kinds)

    def test_literal_fits(self):
        self.assertTrue(fclex.literal_fits("255", "u8"))
        self.assertFalse(fclex.literal_fits("256", "u8"))
        self.assertFalse(fclex.literal_fits("-1", "usize"))
        self.assertTrue(fclex.literal_fits("-128", "i8"))
        self.assertTrue(fclex.literal_fits("0xFF", "u8"))


class Candidates(unittest.TestCase):
    def check(self, cid: str, before: str, after: str, sites: int = 1):
        out, n = compact.CANDIDATES[cid][1](before)
        self.assertEqual(out, after)
        self.assertEqual(n, sites)

    def test_c1_let_inference(self):
        self.check("C1", "    let x: i32 = 0;", "    let x = 0;")
        self.check("C1", "    let x: u8 = 0;", "    let x: u8 = 0;", 0)
        self.check("C1", "    let p: P = P { a: 1 };", "    let p = P { a: 1 };")
        self.check("C1", "    let t: i64 = cast(i64, 0);", "    let t = cast(i64, 0);")
        self.check("C1", fn("    let m: usize = n;"), fn("    let m = n;"))
        self.check("C1a", fn("    let m: usize = n;"), fn("    let m: usize = n;"), 0)

    def test_c2_literal_typing(self):
        self.check("C2", fn("    let t: i64 = cast(i64, 0);"), fn("    let t: i64 = 0;"))
        self.check("C2", fn("    return (a + cast(i64, 1));"), fn("    return (a + 1);"))
        self.check("C2", fn("    return cast(i64, 1);"), fn("    return 1;"))
        # no context: both operands literals, an unannotated let, a generic call
        self.check("C2", fn("    return (cast(i64, 1) + cast(i64, 2));"),
                   fn("    return (cast(i64, 1) + cast(i64, 2));"), 0)
        self.check("C2", fn("    let t = cast(i64, 0);"), fn("    let t = cast(i64, 0);"), 0)
        self.check("C2", fn("    let v: Vec[u8] = vec::new(cast(u8, 0));"),
                   fn("    let v: Vec[u8] = vec::new(cast(u8, 0));"), 0)
        # does not fit
        self.check("C2", fn("    let b: u8 = cast(u8, 300);"), fn("    let b: u8 = cast(u8, 300);"), 0)

    def test_c3_chains(self):
        self.check("C3", "    return ((a + b) + c);", "    return (a + b + c);")
        self.check("C3", "    return (((a + b) + c) + d);", "    return (a + b + c + d);", 2)
        # right-nested keeps its grouping: it overflows differently
        self.check("C3", "    return (a + (b + c));", "    return (a + (b + c));", 0)
        self.check("C3", "    return ((a - b) - c);", "    return ((a - b) - c);", 0)
        self.check("C3", "    return ((a + b) * c);", "    return ((a + b) * c);", 0)
        self.check("C3b", "    return ((a - b) + c);", "    return (a - b + c);")

    def test_c4_void(self):
        self.check("C4", "fn f(x: i32) -> void {\n}", "fn f(x: i32) {\n}")
        self.check("C4", "fn drop(self: mref(Self)) -> void;", "fn drop(self: mref(Self));")
        self.check("C4", "let g: fn(i32) -> void = h;", "let g: fn(i32) -> void = h;", 0)

    def test_c5_conditions(self):
        self.check("C5", "    if (x > 0) {\n    }", "    if x > 0 {\n    }")
        self.check("C5", "    while (i < n) {\n    }", "    while i < n {\n    }")
        self.check("C5", "    if let v = unwrap_checked(o) {\n    }",
                   "    if let v = unwrap_checked(o) {\n    }", 0)

    def test_c6_for_range(self):
        self.check("C6", "    for (let i: i32 = 0; (i < n); i = (i + 1)) {\n    }",
                   "    for i in 0..n {\n    }")

    def test_c7_c8_refs_and_caps(self):
        self.check("C7", "    g(addr(x), addrm(y));", "    g(x, addrm(y));")
        self.check("C7m", "    g(addr(x), addrm(y));", "    g(x, y);", 2)
        self.check("C8", "fn f(c: ref(CapFsRead)) -> i32 {\n    return h(addr(caps.fs_read));\n}",
                   "fn f(c: CapFsRead) -> i32 {\n    return h(caps.fs_read);\n}", 2)

    def test_c9_compound(self):
        self.check("C9", "    i = (i + 1);", "    i += 1;")
        self.check("C9", "    t = (t + cast(i64, x));", "    t += cast(i64, x);")
        self.check("C9", "    i = (j + 1);", "    i = (j + 1);", 0)
        self.check("C9", "    for (let i: i32 = 0; (i < n); i = (i + 1)) {\n    }",
                   "    for (let i: i32 = 0; (i < n); i += 1) {\n    }")

    def test_c10_c11(self):
        self.check("C10", "    let x: i32 = at(s, i);", "    let x: i32 = s[i];")
        self.check("C11", "    return (deref(self) == deref(other));", "    return (self == other);", 2)
        self.check("C11", "    deref(p) = 1;", "    deref(p) = 1;", 0)

    def test_spec_layer_untouched(self):
        src = ("@requires((a + cast(i64, 1)) > cast(i64, 0))\n@ensures(((result + 1) + 2) >= 0)\n"
               "fn f(a: i64) -> i64 {\n    return a;\n}\n")
        for cid in compact.CANDIDATES:
            out, _ = compact.CANDIDATES[cid][1](src)
            self.assertEqual(out.split("fn f")[0], src.split("fn f")[0], cid)


class Desugar(unittest.TestCase):
    def ds(self, src: str, oracle: bool = False) -> str:
        return desugar.desugar(src, FASTC, use_oracle=oracle).text

    def test_syntactic(self):
        self.assertEqual(self.ds("fn f() {\n}\n"), "fn f() -> void {\n}\n")
        self.assertEqual(self.ds(fn("    i += 1;")), fn("    i = (i + 1);"))
        self.assertEqual(self.ds(fn("    t += a * 2;")), fn("    t = (t + (a * 2));"))
        self.assertEqual(self.ds(fn("    if a > 0 {\n    }")), fn("    if (a > 0) {\n    }"))
        self.assertEqual(self.ds(fn("    return a + b + c;")), fn("    return (a + b) + c;"))
        self.assertEqual(self.ds(fn("    return (a + b + c + d);")), fn("    return (((a + b) + c) + d);"))
        self.assertEqual(self.ds("    g(|x: i32| {\n    });"), "    g(|x: i32| -> void {\n    });")

    def test_mixed_precedence_is_left_for_the_parser(self):
        self.assertEqual(self.ds(fn("    return a + b * c;")), fn("    return a + b * c;"))
        self.assertEqual(self.ds(fn("    return a - b - c;")), fn("    return a - b - c;"))

    def test_spec_layer_not_desugared(self):
        src = "@ensures(result >= a + b + c)\nfn f(a: i32, b: i32, c: i32) -> i32 {\n    return a;\n}\n"
        self.assertEqual(self.ds(src), src)

    def test_syntactic_let_inference(self):
        out = self.ds(fn("    let k = 0;\n    let m = n;\n    let t = cast(i64, 0);"))
        self.assertIn("let k: i32 = 0;", out)
        self.assertIn("let m: usize = n;", out)
        self.assertIn("let t: i64 = cast(i64, 0);", out)

    def test_no_oracle_reports_unresolved(self):
        r = desugar.desugar(fn("    let v = mystery(1);"), FASTC, use_oracle=False)
        self.assertEqual(r.unresolved, ["v"])
        self.assertIn("could not infer", r.notes[0])

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
    @unittest.skipIf(NATIVE, ONLY_15)
    def test_oracle_lets_and_literals(self):
        src = ("fn g(x: u8) -> u8 {\n    return x;\n}\n\n"
               "fn main() -> i32 {\n    let v = vec::new(0);\n    vec::push(addrm(v), 1);\n"
               "    let n = vec::len(addr(v));\n    let big: i64 = 5;\n    let b = g(7);\n"
               "    if n < 3 {\n        return 1;\n    }\n    discard(b);\n    discard(big);\n"
               "    return 0;\n}\n")
        r = desugar.desugar(src, FASTC)
        self.assertEqual(r.unresolved, [])
        self.assertIn("let v: Vec[i32] = vec::new(0);", r.text)
        self.assertIn("let n: usize = vec::len(addr(v));", r.text)
        self.assertIn("let big: i64 = cast(i64, 5);", r.text)
        self.assertIn("g(cast(u8, 7))", r.text)
        self.assertIn("if (n < cast(usize, 3))", r.text)
        self.assertEqual(r.text.count("\n"), src.count("\n"))
        self.assertEqual(desugar.fastc_check(r.text, FASTC), [])

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
    @unittest.skipIf(NATIVE, ONLY_15)
    def test_oracle_leaves_overflowing_literal(self):
        r = desugar.desugar("fn main() -> i32 {\n    let b: u8 = 300;\n    return 0;\n}\n", FASTC)
        self.assertIn("let b: u8 = 300;", r.text)
        self.assertTrue(any("does not fit" in n for n in r.notes))


@unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
class Corpus(unittest.TestCase):
    """The eval dialect is pure sugar: on every example that compiles
    today, current -> compact -> desugar emits the same C (up to how a
    literal's cast is spelled), and desugar leaves current syntax alone."""

    @unittest.skipIf(NATIVE, ONLY_15)
    def test_round_trip_emits_identical_c(self):
        norm_re = re.compile(r"#line[^\n]*|/\*.*?\*/", re.DOTALL)
        # A literal the compact text left bare (`at(s, 0)`, `put_char(10)`)
        # is emitted as `0` instead of `((size_t)0)`: same value, same C type
        # after the usual conversions.
        lit_cast = re.compile(r"\(\((?:u?int(?:8|16|32|64)_t|size_t|ptrdiff_t)\)(-?[0-9]+)\)")

        def norm(c: str) -> str:
            c = lit_cast.sub(r"\1", norm_re.sub("", c))
            return "\n".join(ln for ln in c.splitlines() if ln.strip())

        checked = 0
        for name, src in corpus.corpus()[1:]:
            with tempfile.TemporaryDirectory() as d:
                orig = subprocess.run([str(FASTC), "compile", str(corpus.REPO / name),
                                       "-o", f"{d}/a.c"], capture_output=True)
                if orig.returncode:
                    continue
                self.assertEqual(desugar.desugar(src, FASTC).text, src, f"{name}: not idempotent")
                comp, _ = compact.apply(src, compact.EVAL_DIALECT)
                back = desugar.desugar(comp, FASTC)
                Path(f"{d}/b.fc").write_text(back.text)
                r = subprocess.run([str(FASTC), "compile", f"{d}/b.fc", "-o", f"{d}/b.c"],
                                   capture_output=True, text=True)
                self.assertEqual(r.returncode, 0, f"{name}: {r.stderr[-800:]}")
                a = norm(Path(f"{d}/a.c").read_text())
                b = norm(Path(f"{d}/b.c").read_text())
                self.assertEqual(a, b, f"{name}: emitted C differs")
                checked += 1
        self.assertGreater(checked, 80)

    @unittest.skipUnless(NATIVE, "needs fastC 1.6")
    def test_compact_dialect_compiles_natively(self):
        """compact.py's eval dialect is what fastC 1.6 accepts: every
        example that compiles, rewritten, still compiles, and gives the
        same C up to redundant parentheses and how a literal's cast is
        spelled (the Rust tests check exact identity for `fmt --compact`)."""
        drop = re.compile(r"#line[^\n]*|/\*.*?\*/|[()\s]", re.DOTALL)
        lit_cast = re.compile(r"\(\((?:u?int(?:8|16|32|64)_t|size_t|ptrdiff_t)\)(-?[0-9]+)\)")
        checked = 0
        for name, src in corpus.corpus()[1:]:
            with tempfile.TemporaryDirectory() as d:
                orig = subprocess.run([str(FASTC), "compile", str(corpus.REPO / name),
                                       "-o", f"{d}/a.c"], capture_output=True)
                if orig.returncode:
                    continue
                comp, _ = compact.apply(src, compact.EVAL_DIALECT)
                # Next to the original, so a project's specs and modules resolve.
                orig_path = corpus.REPO / name
                bfc = orig_path.with_name(f".compact_test_{orig_path.name}")
                bfc.write_text(comp)
                try:
                    r = subprocess.run([str(FASTC), "compile", str(bfc), "-o", f"{d}/b.c"],
                                       capture_output=True, text=True)
                finally:
                    bfc.unlink()
                self.assertEqual(r.returncode, 0, f"{name}: {r.stderr[-800:]}")
                a = drop.sub("", lit_cast.sub(r"\1", Path(f"{d}/a.c").read_text()))
                b = drop.sub("", lit_cast.sub(r"\1", Path(f"{d}/b.c").read_text()
                                                   .replace(bfc.name, orig_path.name)))
                self.assertEqual(a, b, f"{name}: emitted C differs")
                checked += 1
        self.assertGreater(checked, 80)

    @unittest.skipIf(NATIVE, ONLY_15)
    def test_compact_reference_compiles(self):
        text = (BASE / "references" / "compact.md").read_text()
        blocks = re.findall(r"```fastc\n(.*?)```", text, re.DOTALL)
        self.assertGreaterEqual(len(blocks), 2)
        for code in blocks:
            r = desugar.desugar(code, FASTC)
            self.assertEqual(r.unresolved, [])
            self.assertEqual(desugar.fastc_check(r.text, FASTC), [], r.text)


class Stats(unittest.TestCase):
    def test_wilson(self):
        lo, hi = eval_compact.wilson(0, 10)
        self.assertEqual(lo, 0.0)
        self.assertAlmostEqual(hi, 0.2775, places=3)
        lo, hi = eval_compact.wilson(12, 12)
        self.assertAlmostEqual(lo, 0.7575, places=3)

    def test_fisher(self):
        self.assertAlmostEqual(eval_compact.fisher_two_sided(3, 3, 0, 3), 0.1, places=6)
        self.assertAlmostEqual(eval_compact.fisher_two_sided(5, 10, 5, 10), 1.0, places=6)
        self.assertAlmostEqual(eval_compact.fisher_two_sided(10, 10, 4, 10), 0.01083591, places=6)

    def test_newcombe(self):
        d, lo, hi = eval_compact.newcombe(9, 10, 9, 10)
        self.assertEqual(d, 0)
        self.assertLess(lo, -0.2)
        self.assertGreater(hi, 0.2)


class Study(unittest.TestCase):
    def test_runs_and_covers_every_candidate(self):
        with tempfile.TemporaryDirectory() as d:
            import token_study
            self.assertEqual(token_study.main(["--out", d]), 0)
            study = json.loads((Path(d) / "static-study.json").read_text())
        ids = {r["id"] for r in study["candidates"]}
        self.assertEqual(ids, set(compact.CANDIDATES))
        for r in study["candidates"]:
            self.assertGreaterEqual(r["saved"]["chars"], 0, r["id"])
        self.assertGreater(study["bundles"]["eval"]["saved"]["lexical"], 0)


@unittest.skipUnless(HAVE_FASTC and HAVE_Z3, "needs target/release/fastc, z3 and cc")
class EvalDryRun(unittest.TestCase):
    def test_both_arms_pass_with_one_repair(self):
        with tempfile.TemporaryDirectory() as d:
            rc = eval_compact.main(["--dry-run", "--n", "1", "--repair", "1", "--out", d])
            self.assertEqual(rc, 0)
            recs = eval_compact.load_records(Path(d))
            self.assertTrue((Path(d) / "summary.md").exists())
        self.assertEqual(len(recs), 8)
        for r in recs:
            self.assertTrue(r["passed"], (r["arm"], r["task"]))
            self.assertEqual(r["repairs"], 1 if r["task"] in ("V1", "V2") else 0)
            self.assertTrue(r["turns"][-1]["output_ok"])
        compact_first = [r["turns"][0] for r in recs if r["arm"] == "compact"]
        self.assertTrue(all(t["desugared"] for t in compact_first))
        current_first = [r["turns"][0] for r in recs if r["arm"] == "current"]
        self.assertFalse(any(t["desugared"] for t in current_first))

    def test_current_arm_does_not_get_sugar(self):
        with tempfile.TemporaryDirectory() as d:
            turn = eval_compact.evaluate("T1", "current",
                                         "fn main() -> i32 {\n    let x = 0;\n    return x;\n}\n",
                                         Path(d))
        # Compiled as written; a 1.5 compiler rejects it, 1.6 accepts it.
        self.assertFalse(turn["desugared"])
        self.assertEqual(turn["compiled"], NATIVE)


if __name__ == "__main__":
    unittest.main()
