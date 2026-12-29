"""Check shard selection and fail-closed reporting without rebuilding fastC."""
import re
import unittest

from verifier_mutants import INCLUDE, SHARDS, command, report


def results(*summaries):
    plan = [{"name": f"case-{i}"} for i in range(len(summaries))]
    rows = [{"scenario": "Baseline", "summary": "Success"}]
    for mutant, status in zip(plan, summaries):
        rows.append({"scenario": {"Mutant": mutant}, "summary": status})
    return plan, {"outcomes": rows}


class VerifierMutants(unittest.TestCase):
    def test_shards(self):
        for i in (0, SHARDS - 1):
            self.assertIn(f"{i}/{SHARDS}", command(i))
        for i in (-1, SHARDS):
            with self.assertRaises(ValueError):
                command(i)

    def test_scope(self):
        for name in ("vir/vc.rs", "discharge/spec.rs", "refine.rs", "lower/checks.rs",
                     "lower/mod.rs:308:9: replace Lower::proven_at -> bool with true"):
            self.assertRegex(f"crates/fastc/src/{name}:1:1", INCLUDE)
        for name in ("lower/mod.rs:1:1: replace Lower::new", "main.rs", "parse.rs"):
            self.assertIsNone(re.search(INCLUDE, f"crates/fastc/src/{name}"))

    def test_only_viable_mutants_contribute(self):
        plan, data = results("Unviable", "MissedMutant", "CaughtMutant")
        data["outcomes"][1:] = reversed(data["outcomes"][1:])
        text = report(plan, data)
        self.assertIn("1/2 (50.0%)", text)
        self.assertIn("Unclassified: `case-1`", text)
        self.assertIn("no viable mutants", report(*results("Unviable")))

    def test_baseline_and_timeout(self):
        for status in ("Timeout", "Failure", "Success"):
            with self.assertRaises(ValueError):
                report(*results(status))
        plan, data = results("CaughtMutant")
        data["outcomes"][0]["summary"] = "Failure"
        with self.assertRaises(ValueError):
            report(plan, data)

    def test_partial_or_duplicate_results(self):
        with self.assertRaises(ValueError):
            report(*results())
        plan, data = results("CaughtMutant", "MissedMutant")
        data["outcomes"].pop()
        with self.assertRaises(ValueError):
            report(plan, data)
        data["outcomes"].append(data["outcomes"][1])
        with self.assertRaises(ValueError):
            report(plan, data)


if __name__ == "__main__":
    unittest.main()
