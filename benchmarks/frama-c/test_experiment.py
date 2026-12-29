"""Adapter checks; no Frama-C installation needed."""

import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from prepare import DEFINITION, HERE, acsl, scalar_definition
from wp import collect


class ExperimentTests(unittest.TestCase):
    def test_preserve_definition_and_reject_helpers(self):
        text = (HERE / "sample.c").read_text(encoding="utf-8")
        match = DEFINITION.search(text)
        self.assertEqual(scalar_definition(match, ["a", "b"]), match[0] + "\n")
        for change in ("fc_trap();", "a = b;", "if (helper(a)) return b;"):
            edited = text.replace("if (a > b)", change + " if (a > b)")
            with self.assertRaises(ValueError):
                scalar_definition(DEFINITION.search(edited), ["a", "b"])

    def test_no_strengthening_or_dropped_preconditions(self):
        pre = dict(clause="requires", index=0, goal="x >= 0")
        post = dict(clause="ensures", index=0, goal="result >= x", id="PO-0123456789",
                    status="proven", runtime_check=False)
        source = "@requires(x >= 0)\n@ensures(result >= x)\n"
        self.assertIn(r"ensures PO_0123456789: \result >= x;", acsl(source, [pre, post], ["x"]))
        for rows in ([post], [dict(pre, goal="x >= 1"), post],
                     [pre, dict(post, runtime_check=True)], [pre, dict(post, status="unknown")]):
            with self.assertRaises(ValueError):
                acsl(source, rows, ["x"])
        with self.assertRaises(ValueError):
            acsl(source.replace(">= x", ">= x + 1"),
                 [pre, dict(post, goal="result >= x + 1")], ["x"])

    @patch("wp.subprocess.run")
    def test_tool_exit_never_means_valid(self, invoke):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            record = {"function": "pick_larger", "goals": [{"id": "PO-ef752fbe93"}]}
            data = {"demo": [record], "fixture": []}
            (work / "coverage.json").write_text(json.dumps(data), encoding="utf-8")
            (work / "units").mkdir()
            for unit in ("pick_larger", "mutant"):
                (work / "units" / f"{unit}.c").write_text("ensures PO_ef752fbe93:", encoding="utf-8")
            invoke.return_value.returncode = 0
            collect(work, True, "unused")
            runs = (work / "wp-all/runs.jsonl").read_text(encoding="utf-8").splitlines()
            self.assertEqual([json.loads(row)["status"] for row in runs], ["needs_review"] * 2)
            self.assertTrue(json.loads(runs[1])["negative_control"])


if __name__ == "__main__":
    unittest.main()
