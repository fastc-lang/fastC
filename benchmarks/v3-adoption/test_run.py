import json
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

import run


class Adoption(unittest.TestCase):
    def test_filtered_baseline_must_cover_the_selection(self):
        selected = [{"name": "slot_map"}]
        base = {"summary": {"example": {"pass_after": 1}}}
        with patch.object(Path, "read_text", return_value=json.dumps(base)):
            self.assertEqual(run.baseline_counts("base", None, selected), base["summary"])
            with self.assertRaisesRegex(ValueError, "same selected programs"):
                run.baseline_counts("base", "slot", selected)
        for rows in [selected, [{"name": "other"}], selected + [{"name": "other"}]]:
            with patch.object(Path, "read_text", return_value=json.dumps(dict(base, programs=rows))):
                if rows == selected:
                    self.assertEqual(run.baseline_counts("base", "slot", selected), base["summary"])
                else:
                    with self.assertRaises(ValueError):
                        run.baseline_counts("base", "slot", selected)

    def test_percentage_does_not_round_or_pool_corpora(self):
        stats = {"example": dict(programs=124, pass_after=111),
                 "docs": dict(programs=188, pass_after=188)}
        errors = list(run.adoption_errors(stats, stats, 10, 90))
        self.assertEqual(errors, ["example: 111/124 pass after fix; 90% requires 112"])
        stats["example"]["pass_after"] = 112
        stats["docs"]["pass_after"] = 170
        self.assertFalse(list(run.adoption_errors(stats, stats, 0, 90)))
        stats["docs"]["pass_after"] = 169
        self.assertEqual(len(list(run.adoption_errors(stats, stats, 10, 90))), 1)

    def test_empty_corpus_and_count_regression(self):
        stats = {"example": dict(programs=0, pass_after=0),
                 "docs": dict(programs=100, pass_after=90)}
        base = {"example": dict(pass_after=0), "docs": dict(pass_after=94)}
        self.assertEqual(len(list(run.adoption_errors(stats, base, 3, 90))), 2)
        self.assertFalse(list(run.adoption_errors(stats, base, 4, None)))

    def errors(self, before, **kwargs):
        row = dict(name="demo", before=before, after=before)
        row.update(kwargs)
        return list(run.measurement_errors([row]))

    def test_traps_need_a_blocker(self):
        self.assertFalse(self.errors({"passes": False, "blocking": 1}, traps=True))
        for bad in ({"passes": True}, {"error": "does not compile"}, {"passes": False, "blocking": 0}):
            self.assertTrue(self.errors(bad, traps=True))

    def test_fix_failure_is_reported(self):
        self.assertTrue(self.errors({"passes": False}, fix_error="failed"))
        self.assertTrue(self.errors({"passes": False}, after={"error": "does not compile"}))
        # Unsupported platform features stay in the denominator as failures.
        self.assertFalse(self.errors({"error": "does not compile"}))

    def test_prove_requires_consistent_status(self):
        for code, text in [(1, '{"verdict":{"passes":true}}'), (0, '{}'), (2, ''), (0, 'null')]:
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess(
                    [], code, text, "")):
                self.assertTrue(self.errors(run.prove("fastc", Path("main.fc"), Path("."), {})))


if __name__ == "__main__":
    unittest.main()
