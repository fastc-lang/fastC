#!/usr/bin/env python3
"""Offline tests for the agent-task runner (#98). No agent is run.

- The committed hidden tests are what gen_hidden.py generates.
- Comment and test stripping for the banned-call check, and LOC counting.
- With fastc, z3, cc, cargo and zig available (and vera, for its tasks):
  every reference solution passes the grader and every start file fails
  (`run.py selftest`, run here per language that is installed).

    python3 -I benchmarks/agent-tasks/test_run.py
"""

from __future__ import annotations

import importlib.util
import shutil
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("agent_tasks_run", HERE / "run.py")
r = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(r)


class Generated(unittest.TestCase):
    def test_hidden_tests_are_generated(self):
        written: dict[tuple[str, str, str], str] = {}
        orig = r.gen.w
        r.gen.w = lambda t, lang, name, lines: written.__setitem__((t, lang, name), "\n".join(lines) + "\n")
        try:
            r.gen.gen_vera()
            for g in (r.gen.gen_a1, r.gen.gen_a2, r.gen.gen_a3, r.gen.gen_a4, r.gen.gen_a5, r.gen.gen_a6):
                g()
        finally:
            r.gen.w = orig
        self.assertTrue(written)
        for (t, lang, name), text in written.items():
            self.assertEqual((r.TASKS_DIR / t / lang / name).read_text(), text, f"{t}/{lang}/{name} is stale")


class Text(unittest.TestCase):
    def test_strip_comments_and_tests(self):
        rs = "/// uses std::str::from_utf8\npub fn f() {}\n#[cfg(test)]\nmod t { fn g() { from_utf8(x); } }\n"
        code = r.strip_tests(r.strip_comments(rs, "rust"), "rust")
        self.assertNotIn("from_utf8", code)
        self.assertIn("pub fn f", code)
        zig = 'pub fn f() void {}\ntest "x" { _ = std.unicode.utf8ValidateSlice("a"); }\n'
        self.assertNotIn("unicode", r.strip_tests(zig, "zig"))
        self.assertNotIn("bytes_to_string", r.strip_comments("-- no bytes_to_string\nfn", "vera"))

    def test_loc(self):
        self.assertEqual(r.loc("// c\n\nint x;\n/* a\n b */\nint y;\n", "c"), 2)
        self.assertEqual(r.loc("-- c\npublic fn f()\n", "vera"), 1)


TOOLS = {"fastc": ["cc", "z3"], "c": ["cc"], "rust": ["cargo"], "zig": ["zig"], "vera": ["vera"]}


class References(unittest.TestCase):
    def test_selftest(self):
        if not r.h.DEFAULT_FASTC.exists():
            self.skipTest("no target/release/fastc")
        langs = [lang for lang, tools in TOOLS.items()
                 if all(shutil.which(t) for t in tools) and (lang != "vera" or r.vera_bin())]
        if not langs:
            self.skipTest("no toolchain")
        self.assertEqual(r.main(["selftest", "--langs", *langs]), 0)


if __name__ == "__main__":
    unittest.main(verbosity=1)
