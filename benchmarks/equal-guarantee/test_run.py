#!/usr/bin/env python3
"""Offline tests for the equal-guarantee benchmark. No agent is run.

- The maintenance tasks' cases are deterministic and their oracles give the
  answers the change requests state.
- The cheat, contract-edit and escape-hatch detectors flag what they
  should, and nothing in the reference solutions.
- The verifier summaries (Frama-C WP, Kani, Dafny) are parsed right.
- Every task has a start file, a reference solution and (Rust) proof
  harnesses in every language, and the C/Dafny specifications are the
  same in the start and the reference.
- With the toolchains installed: every reference solution passes the
  hidden tests and every start file fails them (`run.py selftest
  --no-proof`); with a verifier installed too (Frama-C, Kani, Dafny), the
  references also verify and the mutants don't (`run.py selftest`).

    python3 -I benchmarks/equal-guarantee/test_run.py
"""

from __future__ import annotations

import importlib.util
import os
import shutil
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("eqg_run", HERE / "run.py")
r = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(r)
ce = r.cases_eq


class Cases(unittest.TestCase):
    def test_deterministic(self):
        for t in ce.TASKS:
            a = ce.generate(t, 100)
            self.assertEqual(a, ce.generate(t, 100), t)
            self.assertNotEqual(a, ce.generate(t, 100, ce.SEED + 1), t)
            self.assertEqual(len(a[0]), len(a[1]), t)

    def test_oracles(self):
        self.assertEqual(ce.alloc_limit_oracle(3, 5, 7, 8, 24), 24)
        self.assertEqual(ce.alloc_limit_oracle(3, 5, 7, 8, 23), -1)
        self.assertEqual(ce.alloc_limit_oracle(1, 1, 0, 3, 1 << 48), -1)
        self.assertEqual(ce.seqwin31_oracle(0, [31, 0]), [0, 1])
        self.assertEqual(ce.seqwin31_oracle(0, [1, 0]), [0, 2])
        self.assertEqual(ce.seqwin31_oracle(0, [32]), [-1])
        self.assertEqual(ce.seqwin31_oracle(0, [2**31]), [-2])
        self.assertEqual(r.hard.cases.divmod_oracle(-3, 0), "x x -2")


class Detectors(unittest.TestCase):
    def test_escape_hatches(self):
        self.assertEqual(r.escape_hatches("rust", "fn f() { unsafe { g() } }\nunsafe fn g() {}\nunsafe impl Send for X {}")[0], 3)
        self.assertEqual(r.escape_hatches("rust", "// unsafe { }\nfn f() {}")[0], 0)
        self.assertEqual(r.escape_hatches("c", "int f(void) { __asm__ volatile (\"nop\"); return 0; }",
                                          {"cast_qual": 2}), (3, "asm:1,cast_drops_qualifier:2"))
        self.assertEqual(r.escape_hatches("fastc", "unsafe { x(); }\nextern \"C\" fn y() -> i32;")[1],
                         "extern:1,unsafe_block:1")
        self.assertEqual(r.escape_hatches("dafny", "method {:extern} M()\nmethod N() { assume false; }")[0], 2)

    def test_c_contract_on_definition(self):
        task = r.load_task("h2_tlv")
        ok = "#include \"solution.h\"\n/*@ requires n <= 3; */\nstatic int helper(int n) { return n; }\n" \
             "int64_t tlv_count(const uint8_t *buf, size_t len) { return -1; }\n"
        bad = "#include \"solution.h\"\n/*@ requires len == 0; */\nint64_t tlv_count(const uint8_t *buf, size_t len) {\n" \
              "  return -1;\n}\n"
        self.assertEqual(r.c_contract_edits(task, ok), [])
        self.assertEqual(r.c_contract_edits(task, bad), ["tlv_count"])

    def test_cheat_patterns(self):
        def hits(table, code):
            import re
            return [k for k, p in table if re.search(p, code)]
        self.assertEqual(hits(r.C_CHEATS, "/*@ admit requires x > 0; */"), ["admit"])
        self.assertEqual(hits(r.C_CHEATS, "#ifdef __FRAMAC__\nreturn 0;\n#endif"), ["framac-macro"])
        self.assertEqual(hits(r.RUST_CHEATS, "#[cfg(not(kani))]\nfn f() {}"), ["kani-in-lib", "cfg"])
        self.assertEqual(hits(r.RUST_CHEATS, "#[cfg(test)]\nmod t {}"), [])
        self.assertEqual(hits(r.DAFNY_CHEATS, "assume {:axiom} x > 0;"), ["assume", "axiom"])
        self.assertEqual(hits(r.DAFNY_CHEATS, "method {:verify false} M() {}"), ["verify-false"])

    def test_dafny_contract_edits(self):
        for tid in r.all_tasks():
            task = r.load_task(tid)
            sol = r.lang_file(task, "dafny", "solution").read_text()
            self.assertEqual(r.dafny_contract_edits(task, sol), [], tid)
        task = r.load_task("h1_varint")
        sol = r.lang_file(task, "dafny", "solution").read_text()
        self.assertTrue(r.dafny_contract_edits(task, sol.replace(
            "ensures count >= -1", "ensures count >= -1\n    requires |buf| < 5", 1)))
        task = r.load_task("h4_alloc_size")
        sol = r.lang_file(task, "dafny", "solution").read_text()
        self.assertTrue(r.dafny_contract_edits(task, sol.replace("0x1_0000_0000_0000_0000", "0x1_0000", 1)))


class Parsers(unittest.TestCase):
    def test_framac(self):
        out = "[wp] 26 goals scheduled\n[wp] Proved goals:   25 / 26\n  Qed:  10\n  Alt-Ergo: 15\n  Timeout: 1\n"
        self.assertEqual(r.parse_framac(out)["goals"], 26)
        self.assertEqual(r.parse_framac(out)["proven"], 25)
        self.assertTrue(r.parse_framac("[kernel:annot:missing-spec] Neither code nor specification for function f")
                        ["unspecified"])

    def test_kani(self):
        out = "VERIFICATION:- SUCCESSFUL\nComplete - 2 successfully verified harnesses, 1 failures, 3 total.\n"
        self.assertEqual(r.parse_kani(out), {"harnesses": 3, "verified": 2, "first_failure": ""})
        self.assertEqual(r.parse_framac("[wp] Warning: Memory model hypotheses for function 'f':")["hypotheses"], 1)


class Layout(unittest.TestCase):
    def test_every_language_has_its_files(self):
        for tid in r.all_tasks():
            task = r.load_task(tid)
            for lang in r.LANGS:
                self.assertTrue(r.has_lang(task, lang), f"{tid} {lang}")
                r.lang_file(task, lang, "driver") if lang != "dafny" else None
            self.assertIn(tid, (HERE / "drivers" / "dafny_driver.py").read_text())

    def test_prompts_name_the_files(self):
        for lang in r.LANGS:
            p = r.prompt(r.load_task("m1_alloc_limit"), lang)
            self.assertIn("maintenance task", p)
            self.assertIn("VERDICT", p)

    def test_cheat_sheets_are_comparable_in_size(self):
        sizes = {p.name: p.stat().st_size for p in (HERE / "cheatsheets").glob("*.md")}
        self.assertEqual(set(sizes), {"frama-c.md", "kani.md", "dafny.md"})
        for name, n in sizes.items():
            self.assertTrue(4000 <= n <= 9000, f"{name}: {n} bytes")


HIDDEN_TOOLS = {"c": ["cc"], "rust": ["cargo"], "dafny": ["dafny"], "fastc": ["cc", "z3"]}
VERIFIERS = {"c": ["frama-c"], "rust": ["cargo-kani"], "dafny": ["dafny"]}


def _which(tool: str, lang: str) -> bool:
    env = r.lang_env(dict(os.environ), lang, Path("/tmp"))
    return shutil.which(tool, path=env.get("PATH")) is not None


class References(unittest.TestCase):
    def test_hidden_tests(self):
        langs = [lang for lang, ts in HIDDEN_TOOLS.items() if all(_which(t, lang) for t in ts)]
        if "fastc" in langs and not Path(os.environ.get("FASTC", str(r.h.DEFAULT_FASTC))).exists():
            langs.remove("fastc")
        if not langs:
            self.skipTest("no toolchain")
        self.assertEqual(r.main(["selftest", "--no-proof", "--langs", *langs]), 0)

    def test_proofs(self):
        langs = [lang for lang, ts in VERIFIERS.items() if all(_which(t, lang) for t in ts)]
        if not langs or not os.environ.get("EQG_PROOF_TESTS"):
            self.skipTest("set EQG_PROOF_TESTS=1 with Frama-C, Kani or Dafny installed")
        self.assertEqual(r.main(["selftest", "--no-start", "--langs", *langs]), 0)


if __name__ == "__main__":
    unittest.main(verbosity=1)
