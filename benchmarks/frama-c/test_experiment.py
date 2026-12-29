"""Adapter checks; no Frama-C installation needed."""

import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from prepare import DEFINITION, HERE, acsl, extract, scalar_definition
from wp import collect


SITE = ('fc_trap_site("overflow at ensures_demo.fc:19 [PO-1f5fe117cd]", '
        'FC_OVERFLOW_SIGNED, ((uint64_t)0), ((uint64_t)x));')


class ExperimentTests(unittest.TestCase):
    def test_checked_subtraction_stays_excluded(self):
        source = "\n@ensures(result >= 0)\nfn abs(x: i32) -> i32 {\n    return (0 - x);\n}\n"
        body = """FC_INTERNAL int32_t fc_user_abs(int32_t x) {
    int32_t __tmp634;
    if (__builtin_sub_overflow(0, x, (&__tmp634))) {
        TRAP
    }
    return __tmp634;
}"""
        kept = dict(function="abs", kind="overflow", id="PO-1f5fe117cd", check_removed=False)
        report = dict(obligations=[dict(function="abs", clause="ensures")], checks=[kept])
        with tempfile.TemporaryDirectory() as temp:
            src = Path(temp) / "ensures_demo.fc"
            src.write_text(source, encoding="utf-8")
            for trap in ("fc_trap();", SITE):
                emitted = body.replace("TRAP", trap)
                units = {}
                records = extract(src, emitted, report, units)
                self.assertEqual(records[0]["excluded"], "checked subtraction and trap")
                self.assertEqual(units, {})
                for checks in ([], [dict(kept, check_removed=True)], [dict(kept, kind="bounds")]):
                    with self.assertRaises(ValueError):
                        extract(src, emitted, dict(report, checks=checks), {})
                with self.assertRaises(ValueError):
                    extract(src, emitted.replace("sub_overflow", "add_overflow"), report, {})
            for trap in ("", "fc_trap_site();", SITE.replace("SIGNED", "UNSIGNED"),
                         SITE.replace("1f5fe117cd", "0000000000"), SITE.replace(")x", ")0")):
                with self.assertRaises(ValueError):
                    extract(src, body.replace("TRAP", trap), report, {})

    def test_preserve_definition_and_reject_helpers(self):
        text = (HERE / "sample.c").read_text(encoding="utf-8")
        match = DEFINITION.search(text)
        self.assertEqual(scalar_definition(match, ["a", "b"]), match[0] + "\n")
        for change in ("fc_trap();", SITE, "a = b;", "if (helper(a)) return b;"):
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
            self.assertIn("qed,alt-ergo", json.loads(runs[0])["command"])
            with patch("wp.SAMPLE", ["pick_larger"]):
                collect(work, False, "unused", "cvc4")
            sample = (work / "wp-sample/runs.jsonl").read_text(encoding="utf-8").splitlines()
            self.assertEqual([json.loads(row)["status"] for row in sample], ["needs_review"] * 2)
            for row in sample:
                self.assertIn("qed,cvc4", json.loads(row)["command"])


if __name__ == "__main__":
    unittest.main()
