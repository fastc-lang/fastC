#!/usr/bin/env python3
"""Offline tests for the hard agent tasks. No agent is run.

- The cases are deterministic, and the oracles give the answers the task
  specs state for their examples.
- The agent's own Rust tests are left out of the banned-call check.
- With fastc, z3, cc and cargo available: every reference solution is
  correct, and every start file and planted-bug mutant is a defect
  (`run.py selftest`, per installed language).

    python3 -I benchmarks/agent-tasks-hard/test_run.py
"""

from __future__ import annotations

import importlib.util
import shutil
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("hard_run", HERE / "run.py")
r = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(r)
c = r.cases


class Cases(unittest.TestCase):
    def test_deterministic(self):
        for t in c.TASKS:
            a = c.generate(t, 200)
            b = c.generate(t, 200)
            self.assertEqual(a, b, t)
            self.assertNotEqual(a, c.generate(t, 200, c.SEED + 1), t)
            self.assertEqual(len(a[0]), len(a[1]), t)

    def test_oracles_match_the_specs(self):
        self.assertEqual(c.varint_oracle(b"\xac\x02\x00"), [300, 0])
        self.assertIsNone(c.varint_oracle(b"\x80\x00"))  # not minimal
        self.assertIsNone(c.varint_oracle(b"\xff" * 9 + b"\x02"))  # > 64 bits
        self.assertEqual(c.varint_oracle(b"\xff" * 9 + b"\x01"), [2**64 - 1])
        leaf = bytes([1, 0, 1, 7])
        self.assertEqual(c.tlv_oracle(b"\x00" + leaf), 1)
        nest = leaf
        for _ in range(8):
            nest = bytes([0x80, 0, len(nest)]) + nest
        self.assertEqual(c.tlv_oracle(nest), 1)
        self.assertEqual(c.tlv_oracle(bytes([0x80, 0, len(nest)]) + nest), -1)  # depth 9
        self.assertEqual(c.csv_oracle(b""), [b""])
        self.assertEqual(c.csv_oracle(b"a,"), [b"a", b""])
        self.assertEqual(c.csv_oracle(b'"a""b",c'), [b'a"b', b"c"])
        self.assertIsNone(c.csv_oracle(b'a"b'))
        self.assertIsNone(c.csv_oracle(b'"a"b'))
        self.assertEqual(c.alloc_oracle(3, 5, 7, 8), 24)
        self.assertEqual(c.alloc_oracle(1 << 32, 1 << 32, 0, 1), -1)
        self.assertEqual(c.alloc_oracle(1, 1, 0, 3), -1)
        self.assertEqual(c.divmod_oracle(-7, 2), "-4 1 -3")
        self.assertEqual(c.divmod_oracle(-2**31, -1), "x 0 -1073741825")
        self.assertEqual(c.divmod_oracle(-3, 0), "x x -2")
        self.assertEqual(c.seqwin_oracle(2**32 - 1, [0, 2**32 - 1]), [0, 2])
        self.assertEqual(c.seqwin_oracle(0, [64, 2**31, 2**31 - 1]), [-1, -2, -1])
        self.assertEqual(c.base64_oracle(b"QQ=="), b"A")
        self.assertIsNone(c.base64_oracle(b"QR=="))  # not canonical
        self.assertIsNone(c.base64_oracle(b"QQ=A"))

    def test_replace_scenarios(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lines, expected = c.replace_setup(root)
            self.assertEqual(len(lines), len(expected))
            self.assertEqual(len([e for e in expected if e[1] == -1]), 5)
            # Untouched, the tree differs from the expected end state.
            self.assertTrue(c.replace_check(root, [str(e[1]) for e in expected] + ["fds 0"], expected))


class CasesA2(unittest.TestCase):
    def test_deterministic(self):
        c2 = r.cases2
        for t in c2.TASKS:
            a = c2.generate(t, 100)
            self.assertEqual(a, c2.generate(t, 100), t)

    def test_oracles_match_the_specs(self):
        c2 = r.cases2
        self.assertEqual(c2.chunked_oracle(1 << 20, b"3;x\r\nabc\r\n0\r\nT: 1\r\n\r\n"), "ok 616263")
        self.assertEqual(c2.chunked_oracle(1 << 20, b"10000000000000001\r\nx\r\n"), "err")
        self.assertEqual(c2.chunked_oracle(2, b"3\r\n"), "err")
        self.assertEqual(c2.chunked_oracle(10, b"0\r\n"), "more")
        self.assertEqual(c2.intervals_oracle([("a", 1, 3), ("a", 3, 5), ("t",)]), "1 1 4 | 1-5")
        self.assertEqual(c2.ringlog_oracle(7, [("p", b"12345"), ("p", b"ab")]), "0 1")
        self.assertEqual(c2.muldiv_oracle(-7, 1, 2, 3), "-4")
        self.assertEqual(c2.muldiv_oracle(c2.I64_MIN, -1, 1, 0), "x")
        self.assertEqual(c2.json_oracle(b"[" * 64 + b"]" * 64), "ok")
        self.assertEqual(c2.json_oracle(b"[" * 65 + b"]" * 65), "err")
        self.assertEqual(c2.c_literal_oracle(b"0x80000000"), "2147483648 unsigned_int")
        self.assertEqual(c2.c_literal_oracle(b"18446744073709551615"), "err")
        self.assertEqual(c2.vm_oracle(b"\x01\x02\x01\x03\x10"), "ok 5")


class Text(unittest.TestCase):
    def test_agent_tests_are_not_scanned(self):
        rs = ("pub fn f() {}\n#[test]\nfn t() { std::process::Command::new(\"x\"); }\n"
              "#[cfg(test)]\nmod m { use std::net::TcpStream; }\n")
        code = r.strip_tests(rs, "rust")
        self.assertNotIn("Command", code)
        self.assertNotIn("TcpStream", code)
        self.assertIn("pub fn f", code)


TOOLS = {"fastc": ["cc", "z3"], "c": ["cc"], "rust": ["cargo"]}


class References(unittest.TestCase):
    def test_selftest(self):
        if not r.h.DEFAULT_FASTC.exists():
            self.skipTest("no target/release/fastc")
        langs = [lang for lang, tools in TOOLS.items() if all(shutil.which(t) for t in tools)]
        if not langs:
            self.skipTest("no toolchain")
        self.assertEqual(r.main(["selftest", "--langs", *langs]), 0)


if __name__ == "__main__":
    unittest.main(verbosity=1)
