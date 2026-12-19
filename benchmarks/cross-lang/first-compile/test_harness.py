#!/usr/bin/env python3
"""Offline tests for run.py / summarize.py. No LLM calls: the verify
pipeline runs against the deterministic fake model.

Needs target/release/fastc; the verify tests also need z3 on PATH.

    python3 benchmarks/cross-lang/first-compile/test_harness.py
"""

from __future__ import annotations

import json
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run  # noqa: E402
import summarize  # noqa: E402

HAVE_FASTC = run.FASTC.exists()
HAVE_Z3 = shutil.which("z3") is not None


class OllamaConfig(unittest.TestCase):
    def test_default_is_cloud(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(run.ollama_api_url(), "https://ollama.com/api/chat")
            self.assertFalse(run.ollama_is_local())

    def test_local_base_url_gets_chat_path(self):
        with mock.patch.dict(os.environ, {"OLLAMA_API_URL": "http://localhost:11434"}):
            self.assertEqual(run.ollama_api_url(), "http://localhost:11434/api/chat")
            self.assertTrue(run.ollama_is_local())

    def test_local_needs_no_key(self):
        env = {"OLLAMA_API_URL": "http://127.0.0.1:11434/api/chat"}
        with mock.patch.dict(os.environ, env, clear=True), \
                mock.patch.object(run, "run_verify", return_value=[]) as rv, \
                mock.patch.object(summarize, "write_verify_csv"), \
                tempfile.TemporaryDirectory() as out:
            rc = run.main(["--mode", "verify", "--ollama-model", "loc=some-model",
                           "--llms", "loc", "--n", "1", "--out", out])
        if HAVE_FASTC:
            self.assertEqual(rc, 0)
            self.assertIn("loc", rv.call_args.args[1])

    def test_remote_without_key_is_skipped(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            rc = run.main(["--ollama-model", "cloud=x", "--llms", "cloud", "--n", "1"])
        self.assertEqual(rc, 1)


class Goals(unittest.TestCase):
    def test_norm_goal(self):
        self.assertEqual(run._norm_goal("((result >= 0))"), "result >= 0")
        self.assertEqual(run._norm_goal("(a) + (b)"), "(a) + (b)")
        self.assertEqual(run._norm_goal("  w   <= 1000 "), "w <= 1000")

    def test_missing_contracts(self):
        report = {"obligations": [
            {"function": "add_nonneg", "clause": "ensures", "goal": "(result >= a)"}]}
        self.assertEqual(run.missing_contracts("V2", report), [])
        weakened = {"obligations": [
            {"function": "add_nonneg", "clause": "ensures", "goal": "result >= 0"}]}
        self.assertEqual(run.missing_contracts("V2", weakened),
                         ["@ensures(result >= a) on add_nonneg"])


@unittest.skipUnless(HAVE_FASTC and HAVE_Z3, "needs target/release/fastc and z3")
class VerifyPipeline(unittest.TestCase):
    def run_dry(self, repair: int) -> tuple[Path, list[dict]]:
        out = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, out, ignore_errors=True)
        rc = run.main(["--mode", "verify", "--dry-run", "--n", "1",
                       "--repair", str(repair), "--out", str(out)])
        self.assertEqual(rc, 0)
        return out, summarize.load_verify_records(out, None, None)

    def test_repair_loop_fixes_disproved(self):
        out, recs = self.run_dry(repair=2)
        by_task = {r["task"]: r for r in recs}
        self.assertEqual(set(by_task), {"V1", "V2", "V3"})
        for task in ("V1", "V2"):
            r = by_task[task]
            self.assertTrue(r["passed"], task)
            self.assertEqual(r["repairs"], 1, task)
            first, last = r["turns"]
            self.assertTrue(first["compiled"])
            self.assertGreaterEqual(first["obligations"]["disproved"], 1)
            self.assertEqual(last["obligations"]["disproved"], 0)
            self.assertGreater(r["input_tokens"], 0)
            self.assertTrue((out / "verify" / task / "fake" / "00.turn1.txt").exists())
        self.assertEqual(by_task["V3"]["repairs"], 0)
        # Which tier proves them (interval or smt) is the verifier's business;
        # the harness only promises that both obligations end up proven.
        ob = by_task["V3"]["turns"][0]["obligations"]
        self.assertGreaterEqual(ob["proven"], 2, ob)

        rows = {(r["task"], r["llm"]): r for r in summarize.verify_rows(recs)}
        all_row = rows[("ALL", "fake")]
        self.assertEqual(all_row["verified"], 3)
        self.assertEqual(all_row["token_note"], "estimated")
        self.assertIsNotNone(all_row["auto_discharged_pct"])
        self.assertTrue((out / "verify-results.csv").exists())

    def test_without_repair_first_answers_fail(self):
        _, recs = self.run_dry(repair=0)
        passed = {r["task"]: r["passed"] for r in recs}
        self.assertEqual(passed, {"V1": False, "V2": False, "V3": True})


@unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
class CompilePipeline(unittest.TestCase):
    def test_dry_run_records_tokens(self):
        with tempfile.TemporaryDirectory() as out:
            rc = run.main(["--dry-run", "--n", "1", "--tasks", "T1", "--langs", "fastc",
                           "--out", out])
            self.assertEqual(rc, 0)
            usage = json.loads(
                (Path(out) / "responses/T1/fastc/fake/00.usage.json").read_text())
            self.assertGreater(usage["input_tokens"], 0)
            rows = (Path(out) / "results.csv").read_text().splitlines()
            self.assertTrue(rows[-1].startswith("T1,fastc,fake,1,1,1.00,"))


if __name__ == "__main__":
    unittest.main()
