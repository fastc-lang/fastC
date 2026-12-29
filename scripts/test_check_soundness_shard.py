"""Regression tests for the long differential CI evidence check."""

import unittest

from check_soundness_shard import check


LOG = """soundness: 3000 programs, seed 7, compilers gcc,clang,zigcc, opt O0,O2
soundness (@panics(never)): 47 programs, 191 functions annotated
test proven_never_panics_functions_never_trap ... ok
soundness: finished 47/47 programs (last index 2755)
soundness: 47 programs (1 with a V3 build), 70950 runs under 5 other compiler/optimisation builds; 6340 inputs compared with the VIR evaluator (755 undecided)
test proven_obligations_never_fail_at_runtime ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out
"""


class Evidence(unittest.TestCase):
    def test_interleaved_libtest_output(self):
        header, panics, first, progress, summary, second, result = LOG.splitlines()
        merged = "\n".join([
            header, first.removesuffix("ok") + panics, "ok",
            second.removesuffix("ok") + progress, summary, "ok", result,
        ])
        check(merged, 3000, "7", "0/64")
        for bad in (merged.replace("\nok\n", "\nFAILED\n", 1),
                    merged.replace("\nok\n", "\n", 1),
                    merged.replace("\nok\n", "\nignored\n", 1),
                    merged + "\n" + first):
            with self.assertRaises(ValueError):
                check(bad, 3000, "7", "0/64")

    def test_unequal_shards(self):
        check(LOG, 3000, "7", "55/64")
        check(LOG.replace("47", "46"), 3000, "7", "56/64")
        with self.assertRaises(ValueError):
            check(LOG, 3000, "7", "56/64")

    def test_both_modes_and_all_tools_required(self):
        for line in LOG.splitlines():
            with self.subTest(line=line), self.assertRaises(ValueError):
                check(LOG.replace(line, ""), 3000, "7", "0/64")
        for bad in [LOG * 2, LOG.replace("6340 inputs", "0 inputs"),
                    LOG.replace("5 other", "3 other"), LOG + "skipping: z3 not on PATH"]:
            with self.assertRaises(ValueError):
                check(bad, 3000, "7", "0/64")

    def test_wrong_and_invalid_seed(self):
        for seed in ["5", "x", "0x", str(2**64)]:
            with self.assertRaises(ValueError):
                check(LOG, 3000, seed, "0/64")
        check(LOG.replace("seed 7", "seed 0x07"), 3000, "0x07", "0/64")


if __name__ == "__main__":
    unittest.main()
