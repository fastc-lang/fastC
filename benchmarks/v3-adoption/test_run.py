import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

import run


class Adoption(unittest.TestCase):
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
