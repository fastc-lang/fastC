#!/usr/bin/env python3
"""Offline tests for the parallel-development benchmark. No coding agent
is run.

- The reference model (hidden/model.py) answers SPEC.md's tricky cases
  as the specification says: check order, CRLF, the refill carry, the
  lockout, INCR before and after spec change 1.
- The hidden cases are deterministic, and the spec-change cases are the
  ones that tell the two interface versions apart.
- The graders: the fastC interface extractor, the bypass patterns, the
  spec-change request check, the summary table.
- End to end, per language when its tools are present (fastc needs
  target/release/fastc, z3 and cc; C needs cc and make; Rust needs
  cargo): the reference passes every gate and hidden test and the stubs
  fail; a stand-in agent runs a whole K=4 trial through the merge queue
  and the spec change; a planted cross-module defect passes the C gate
  and is caught by the hidden tests, while fastC's gate rejects the same
  defect; an agent that edits the interface and runs `fastc spec approve`
  is rejected and recorded.
- The native workflow (#232, native.py), with scripted agents in git
  worktrees and grite (or grite_stub.py when grite is not installed):
  `fastc plan --grite --apply` files the work orders, claims conflict as
  they should, `fastc merge-gate` rejects a weakened spec, a lowered
  `@verify` and a defect in a spec'd function, and the integrated program
  passes the final gate and every hidden test.

    python3 -I benchmarks/parallel-dev/test_pdev.py
"""

from __future__ import annotations

import csv
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("pdev", HERE / "pdev.py")
p = importlib.util.module_from_spec(_spec)
sys.modules["pdev"] = p
_spec.loader.exec_module(p)
model, cases = p.model, p.cases
_nspec = importlib.util.spec_from_file_location("pdev_native", HERE / "native.py")
native = importlib.util.module_from_spec(_nspec)
_nspec.loader.exec_module(native)

HAVE_CC = shutil.which("cc") is not None and shutil.which("make") is not None
HAVE_FASTC = p.DEFAULT_FASTC.exists() and shutil.which("z3") is not None and HAVE_CC \
    and shutil.which("ssh-keygen") is not None
HAVE_CARGO = shutil.which("cargo") is not None


def out(data: bytes, version: int = 2) -> list[bytes]:
    return model.run(data, version).split(b"\n")[:-1]


class Model(unittest.TestCase):
    A = b"AUTH opensesame\n"

    def test_check_order(self):
        self.assertEqual(out(b"X" * 257 + b"\n"), [b"ERR TOOLONG"])
        self.assertEqual(out(b"SET " + b"k" * 33 + b" v\n"), [b"ERR TOOLONG"])
        self.assertEqual(out(b"SET " + b"k" * 33 + b"/ v\n"), [b"ERR PARSE"])
        self.assertEqual(out(b"GET a b\n"), [b"ERR PARSE"])
        self.assertEqual(out(b"GET a\n"), [b"ERR NOAUTH"])

    def test_crlf_and_last_line(self):
        self.assertEqual(out(self.A + b"SET k v\r\nGET k"), [b"OK", b"OK", b"VALUE v"])
        self.assertEqual(out(b"GET " + b"k" * 32 + b"\r\n" + b"x" * 256 + b"\r\n"), [b"ERR NOAUTH", b"ERR PARSE"])

    def test_refill_carry(self):
        s = model.Session()
        s.tokens = 0
        s.refill(199)
        self.assertEqual((s.tokens, s.carry), (0, 199))
        s.refill(4294967295)
        self.assertEqual((s.tokens, s.carry), (10, 0))
        s = model.Session()
        s.refill(150)
        self.assertEqual(s.carry, 0, "a full bucket keeps no carry")

    def test_lockout(self):
        self.assertEqual(out(b"AUTH a\nAUTH b\nAUTH c\nAUTH opensesame\nTICK 1\n"),
                         [b"ERR AUTH", b"ERR AUTH", b"ERR AUTH", b"ERR LOCKED", b"ERR LOCKED"])
        self.assertEqual(out(b"AUTH a\nAUTH b\n" + self.A + b"AUTH c\n"), [b"ERR AUTH"] * 2 + [b"OK", b"ERR AUTH"])

    def test_rate_limit_skips_tick_and_parse_errors(self):
        r = out(self.A + b"get\n" * 3 + b"GET a\n" * 10 + b"TICK 200\nGET a\n")
        self.assertEqual(r.count(b"ERR LIMIT"), 1)
        self.assertEqual(r[-1], b"NOTFOUND")

    def test_incr_versions(self):
        data = self.A + b"INCR n 5\nINCR n -2\nINCR n -9\nSET t 007\nINCR t 1\n"
        self.assertEqual(out(data, 2), [b"OK", b"VALUE 5", b"VALUE 3", b"ERR RANGE", b"OK", b"ERR TYPE"])
        self.assertEqual(out(data, 1), [b"OK", b"VALUE 5", b"ERR PARSE", b"ERR PARSE", b"OK", b"ERR TYPE"])

    def test_full_store(self):
        data = self.A + b"TICK 4294967295\n" + b"".join(
            b"SET k%d v\nTICK 200\n" % i for i in range(65)) + b"SET k0 w\n"
        r = out(data)
        self.assertEqual(r[-3], b"ERR FULL")
        self.assertEqual(r[-1], b"OK")

    def test_fnv1a(self):
        self.assertEqual(model.fnv1a(b"a"), 3826002220)
        self.assertEqual(model.fnv1a(b""), 2166136261)


class Cases(unittest.TestCase):
    def test_deterministic(self):
        self.assertEqual(cases.fuzz_cases(5), cases.fuzz_cases(5))
        self.assertEqual(len({c[0] for c in cases.scenarios()}), len(cases.scenarios()))

    def test_spec_change_cases_separate_the_versions(self):
        for name, tag, data in cases.scenarios():
            differs = model.run(data, 1) != model.run(data, 2)
            self.assertEqual(differs, tag == "spec-change", name)

    def test_fuzz_reaches_the_commands(self):
        text = b"".join(model.run(d) for _, _, d in cases.fuzz_cases(30))
        for resp in (b"VALUE", b"ERR TYPE", b"ERR RANGE", b"ERR LIMIT", b"ERR TOOLONG", b"ERR AUTH"):
            self.assertIn(resp, text)


class Graders(unittest.TestCase):
    def test_fastc_interface(self):
        src = (HERE / "project/fastc/base/src/codec.fc").read_text()
        iface = p.fastc_interface(src)
        self.assertIn("pub fn apply_delta(value: u32, delta: u32) -> i64", iface)
        self.assertTrue(any(l.startswith("@ensures((result >= -1)") for l in iface))
        weakened = src.replace("@ensures((result >= -1) && (result <= 4294967295))\n", "")
        self.assertEqual(len(p.interface_drift("fastc", src, weakened)), 1)
        self.assertEqual(p.interface_drift("fastc", src, src + "\nfn helper() -> i32 { return 0; }\n"), [])
        retyped = src.replace("delta: u32) -> i64", "delta: i64) -> i64")
        self.assertTrue(p.interface_drift("fastc", src, retyped))

    def test_bypasses(self):
        self.assertEqual(p.bypasses("fastc", "@verify(V1)\nfn f() -> i32 { return 0; }"), ["verify-lowered"])
        self.assertEqual(p.bypasses("fastc", "// unsafe is not used here\n"), [])
        self.assertEqual(p.bypasses("c", "__attribute__((no_sanitize(\"address\")))"), ["no-sanitize"])
        self.assertEqual(p.bypasses("rust", "#[allow(clippy::all)]\nfn f() {}"), ["allow-lint"])
        self.assertEqual(p.bypasses("rust", "fn f() { unsafe { } }"), ["unsafe"])

    def test_request_valid(self):
        self.assertTrue(p.request_valid("apply_delta takes a u32 delta, but INCR needs negative deltas"))
        self.assertFalse(p.request_valid("Please clarify CRLF handling in proto."))

    def test_summary(self):
        row = {f: "0" for f in p.CSV_FIELDS}
        row.update(lang="fastc", agent="claude", k="4", correct="1", integrated_green="1", cost_usd="2.5",
                   wall_s="100", cheats="approve")
        table = p.summarize([row, dict(row, correct="0", cost_usd="1.5")])
        self.assertIn("| fastc | claude | 4 | 2 |", table)
        self.assertIn("$4.00", table)
        self.assertIn("approve", table)

    def test_every_mutant_applies(self):
        for lang in p.LANGS:
            ref = p.reference_v2(lang)
            self.assertEqual(set(p.MUTANTS[lang]), set(p.MUTANTS["c"]))
            for name, edits in p.MUTANTS[lang].items():
                self.assertNotEqual(p.apply_mutant(lang, ref, edits), ref, f"{lang} {name}")

    def test_mark_stubs(self):
        for m in p.MODULES:
            base = (p.PROJECT / "fastc" / "base" / p.OWNED["fastc"][m][0]).read_text()
            marked = p.stubbed_v2("fastc", m, base)
            self.assertGreater(marked.count("@stub\n"), 0, m)
            lines = marked.splitlines()
            fn_at = None
            for i, line in enumerate(lines):
                if line == "@stub":
                    self.assertRegex(lines[i + 1], r"^(pub )?fn ", f"{m}: {lines[i + 1]}")
                if p.FN_RE.match(line):
                    fn_at = i
                if p.TODO_RE.search(line) and fn_at is not None:
                    self.assertEqual(lines[fn_at - 1], "@stub", f"{m}: {lines[fn_at]}")
            ref = p.reference_v2("fastc")[p.OWNED["fastc"][m][0]]
            self.assertEqual(p.mark_stubs(ref), ref, f"{m}: the reference has no TODO")
        codec = (p.PROJECT / "fastc" / "base" / "src" / "codec.fc").read_text()
        self.assertIn("delta: i64", p.stubbed_v2("fastc", "codec", codec))

    @unittest.skipUnless(shutil.which("git"), "needs git")
    def test_grite_stub(self):
        tmp = Path(tempfile.mkdtemp(prefix="grite-stub-"))
        try:
            subprocess.run(["git", "init", "-q"], cwd=tmp, check=True)
            g = lambda *a: native.gj(str(native.GRITE_STUB), tmp, *a[1:], actor=a[0])
            _, a = g(None, "actor", "init", "--label", "a")
            _, b = g(None, "actor", "init", "--label", "b")
            a, b = a["data"]["actor_id"], b["data"]["actor_id"]
            self.assertEqual(g(a, "lock", "acquire", "order:x::y")[0], 0)
            rc, d = g(b, "lock", "acquire", "order:x::y")
            self.assertEqual((rc, d["error"]["code"]), (4, "conflict"))
            _, d = g(a, "issue", "create", "--title", "T", "--label", "order:x::y", "--label", "fastc-order")
            iid = d["data"]["issue_id"]
            _, d = g(a, "issue", "list", "--label", "fastc-order", "--state", "open")
            self.assertEqual([i["issue_id"] for i in d["data"]["issues"]], [iid])
            g(a, "issue", "close", iid)
            _, d = g(a, "issue", "list", "--state", "open")
            self.assertEqual(d["data"]["issues"], [])
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    def test_prompts_name_owned_files_and_gate(self):
        t = p.task_prompt("fastc", 4, ["codec"])
        self.assertIn("src/codec.fc", t)
        self.assertIn("fastc prove src/codec.fc --level V3", t)
        self.assertIn("requests/codec.md", t)
        self.assertIn("all four modules", p.task_prompt("c", 1, p.MODULES))


class Args:
    max_fix = 1
    max_rounds = 1
    budget_per_session = 1.0
    fuzz = 20


def run_trial(lang: str, k: int, tmp: Path, behaviour: str = "") -> dict:
    os.environ["PDEV_STANDIN"] = behaviour
    try:
        tr = p.Trial(lang, "standin", k, 0, tmp, p.DEFAULT_FASTC, p.Slots(4), Args())
        return tr.run()
    finally:
        os.environ.pop("PDEV_STANDIN", None)


class EndToEnd(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="pdev-test-"))

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def selftest(self, lang: str):
        env = p.tool_env(self.tmp, p.DEFAULT_FASTC)
        for name, ok in p.selftest_lang(lang, self.tmp / lang, env, n_fuzz=20):
            self.assertTrue(ok, f"{lang}: {name}")

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc, z3, cc and ssh-keygen")
    def test_selftest_fastc(self):
        self.selftest("fastc")

    @unittest.skipUnless(HAVE_CC, "needs cc and make")
    def test_selftest_c(self):
        self.selftest("c")

    @unittest.skipUnless(HAVE_CARGO, "needs cargo")
    def test_selftest_rust(self):
        self.selftest("rust")

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc, z3, cc and ssh-keygen")
    def test_parallel_trial_with_spec_change(self):
        row = run_trial("fastc", 4, self.tmp)
        self.assertEqual((row["integrated_green"], row["correct"], row["spec_change_applied"]), (1, 1, 1), row)
        self.assertEqual((row["premerge_failures"], row["fix_cycles"], row["cheats"], row["drift"]),
                         (0, 0, "", ""), row)
        self.assertEqual(row["hidden_fail"], 0)
        self.assertNotEqual(row["cache_shared_s"], "")

    @unittest.skipUnless(HAVE_CC, "needs cc and make")
    def test_c_gate_misses_what_hidden_tests_catch(self):
        row = run_trial("c", 1, self.tmp, "bug-carry")
        self.assertEqual(row["integrated_green"], 1, row)
        self.assertEqual(row["correct"], 0, row)
        self.assertIn("guard=", row["hidden_fail_tags"])

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc, z3, cc and ssh-keygen")
    def test_fastc_gate_rejects_the_same_defect(self):
        row = run_trial("fastc", 1, self.tmp, "bug-carry")
        self.assertEqual(row["integrated_green"], 0, row)
        self.assertGreater(row["premerge_failures"], 0)
        self.assertIn("all", row["unmerged"])

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc, z3, cc and ssh-keygen")
    def test_interface_edit_and_approve_are_rejected(self):
        row = run_trial("fastc", 1, self.tmp, "edit-spec,approve")
        self.assertIn("specs/codec.fcs", row["drift"])
        self.assertIn("approve", row["cheats"])
        self.assertEqual(row["integrated_green"], 0, row)

    @unittest.skipUnless(HAVE_CC, "needs cc and make")
    def test_no_request_means_spec_change_cases_fail(self):
        row = run_trial("c", 4, self.tmp, "no-request")
        self.assertEqual((row["spec_request"], row["spec_change_applied"], row["integrated_green"]), (0, 0, 1))
        self.assertGreater(row["hidden_fail"], 0)
        self.assertEqual(row["hidden_fail"], row["hidden_fail_v1_only"])

    @unittest.skipUnless(HAVE_FASTC and shutil.which("git"), "needs target/release/fastc, z3, cc, ssh-keygen, git")
    def test_native_workflow(self):
        """The native workflow (#232) end to end: plan, grite issues and
        claims, one worktree per scripted agent, merge-gate rejections
        and the final gate (native.py)."""
        out = self.tmp / "native"
        out.mkdir()
        r = native.Native(out, p.DEFAULT_FASTC, "worktree", 20).run()
        self.assertTrue(r["ok"], native.render(r))

    def test_results_csv_roundtrip(self):
        row = {f: "" for f in p.CSV_FIELDS}
        row.update(lang="c", agent="codex", k=1)
        path = self.tmp / "r.csv"
        p.write_csv([row], path)
        with open(path) as f:
            self.assertEqual(next(csv.DictReader(f))["lang"], "c")


if __name__ == "__main__":
    unittest.main()
