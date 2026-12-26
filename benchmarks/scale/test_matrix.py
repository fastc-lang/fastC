import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import equiv
import matrix
import ab
import run as scale


class Measurements(unittest.TestCase):
    def test_daemon_peak_is_distinct_from_current_residency(self):
        self.assertEqual(matrix.daemon_memory(["VmHWM: 6144 kB", "VmRSS: 1536 kB"]),
                         (1.5, 6.0))
        self.assertEqual(matrix.daemon_memory(["VmSize: 2048 kB"]), (None, None))
        with self.assertRaises(ValueError):
            matrix.daemon_memory(["VmRSS: 500 bytes"])

    def test_report_separates_daemon_snapshots_and_lifetime_peaks(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work, "measurements.json")
            row = {"min_s": 1.0, "min_cpu_s": 0.8, "max_rss_mb": 29}
            for peak, expected in [(None, "29 / 29 |"), (94, "29 / 29 (94) |")]:
                daemon = dict(row)
                if peak is not None:
                    daemon["max_daemon_hwm_mb"] = peak
                sizes = {"10k": {"fresh": {"check/body": row},
                                 "dev+daemon": {"check/body": daemon}}}
                path.write_text(json.dumps({"sizes": sizes}))
                with contextlib.redirect_stdout(io.StringIO()) as out:
                    matrix.report(path)
                self.assertIn(expected, out.getvalue())

    def test_each_cold_check_starts_clean(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work, "scale_10k")
            (root / "src").mkdir(parents=True)
            args = type("Args", (), dict(fastc="fc", generator=None, work=work,
                                         runs=4, cold_runs=2))
            bench = scale.Bench(args)
            caches = [root / ".fastc", root / "build", Path(bench.env["FASTC_USER_CACHE_HOME"])]
            seen = []

            def check(cmd, cwd, env):
                if cmd[1] != "check":
                    raise StopIteration
                seen.append([d.exists() for d in caches])
                for d in caches:
                    d.mkdir(exist_ok=True)
                return 1, 1, 1, ""

            with patch.object(scale.subprocess, "run"), patch.object(scale, "run", check):
                with self.assertRaises(StopIteration):
                    bench.size("10k")
            self.assertEqual(seen, [[False] * 3] * 2 + [[True] * 3] * 12)

    def test_ab_isolates_both_sides_and_preserves_work(self):
        with tempfile.TemporaryDirectory() as work:
            sentinel = Path(work, "before")
            sentinel.mkdir()
            homes = {}

            def sample(cmd, root, env):
                self.assertNotIn("FASTC_CACHE_DIR", env)
                self.assertNotIn("FASTC_DAEMON", env)
                homes.setdefault(cmd[0], set()).add(env["FASTC_USER_CACHE_HOME"])
                return 1, 1, 1, ""

            argv = ["ab", "--before", "old", "--after", "new", "--work", work]
            with patch.object(sys, "argv", argv), patch.object(ab.subprocess, "run"), \
                    patch.dict(ab.os.environ, FASTC_CACHE_DIR="shared", FASTC_DAEMON="1"), \
                    patch.object(ab.os, "getloadavg", create=True, return_value=None), \
                    patch.object(ab, "run", sample), contextlib.redirect_stdout(io.StringIO()):
                ab.main()
            self.assertEqual(len(homes), 2)
            self.assertEqual(len(set.union(*homes.values())), 2)
            self.assertEqual(list(Path(work).iterdir()), [sentinel])

    def test_clean_v3_build_cannot_reuse_default_build(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work, "fixture")
            src = root / "src"
            src.mkdir(parents=True)
            for name, text in [("m0003.fc", "return (w * h);"),
                               ("m0007.fc", "@ensures(result <= 2000)"),
                               ("main.fc", "(total % 7)")]:
                (src / name).write_text(text)
            clean_levels = []

            def build(fc, cwd, env, level, timing):
                home = Path(env["FASTC_USER_CACHE_HOME"])
                dirs = [root / ".fastc", root / "build", home / "fastc"]
                if timing is None:
                    clean_levels.append(level)
                    self.assertEqual(env["FASTC_BUILD_CACHE"], "0")
                    self.assertEqual(env["FASTC_DAEMON"], "0")
                    self.assertFalse(any(d.exists() for d in dirs))
                elif level or clean_levels:
                    self.assertTrue(all(d.exists() for d in dirs))
                for d in dirs:
                    d.mkdir(parents=True, exist_ok=True)
                return "exit 0\n"

            with patch.object(equiv.subprocess, "run"), \
                    patch.object(equiv, "build_and_run", build), \
                    contextlib.redirect_stdout(io.StringIO()):
                equiv.suite("fastc", work, "fixture", {"build", "build_v3"})
            self.assertTrue(clean_levels)
            self.assertEqual(clean_levels, [None, "V3"] * (len(clean_levels) // 2))

    def test_daemon_fallback_cannot_reuse_a_previous_sample(self):
        with tempfile.TemporaryDirectory() as work:
            side = matrix.Side("dev+daemon", "fastc", work, "fastc", {})
            side.log_path = Path(work, "daemon.log")
            side.log_offset = 0
            side.log_path.write_bytes(b"starting\nfastc daemon: served `fastc check` in root: exit 0\n")
            side.require_served()
            with self.assertRaisesRegex(SystemExit, "fallback timing"):
                side.require_served()

    def test_matrix_rejects_ambiguous_comparisons_before_running(self):
        for extra in (["--fastc", "dev=other"], ["--fastc", "=other"],
                      ["--sizes", "10k,10k"], ["--sizes", "unknown"]):
            args = ["matrix", "--fastc", "dev=fastc", "--work", "unused", *extra]
            with self.subTest(extra=extra), patch.object(sys, "argv", args), \
                    patch.object(matrix, "measure") as measure, contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    matrix.main()
                self.assertEqual(error.exception.code, 2)
                measure.assert_not_called()

    def test_matrix_uses_private_work_and_cleans_up_on_error(self):
        with tempfile.TemporaryDirectory() as work:
            sentinel = Path(work, "dev", "scale_10k", "build", "keep")
            sentinel.parent.mkdir(parents=True)
            sentinel.write_text("existing file")
            args = ["matrix", "--fastc", "dev=fastc", "--work", work, "--commands", "check"]

            def fail(_ap, _args, sides):
                side, = sides
                self.assertEqual(Path(side.work).parent.parent, Path(work))
                side.clear(str(Path(side.work, "scale_10k")))
                raise RuntimeError("fixture failed")

            with patch.object(sys, "argv", args), patch.object(matrix, "measure", side_effect=fail):
                with self.assertRaisesRegex(RuntimeError, "fixture failed"):
                    matrix.main()
            self.assertEqual(sentinel.read_text(), "existing file")
            self.assertEqual(list(Path(work).iterdir()), [Path(work, "dev")])

    def test_equivalence_needs_a_working_baseline(self):
        with tempfile.TemporaryDirectory() as parent:
            sentinel = Path(parent) / "keep"
            sentinel.write_text("existing file")
            args = ["equiv", "--fastc", "unused", "--work", parent, "--steps", "check"]
            with patch.object(sys, "argv", args), patch.object(equiv.subprocess, "run"), \
                    patch.object(equiv, "run", return_value="exit 1\nmissing compiler"):
                with self.assertRaisesRegex(SystemExit, "cold check failed"):
                    equiv.main()
            self.assertEqual(list(Path(parent).iterdir()), [sentinel])

    def test_equivalence_rejects_empty_suite(self):
        args = ["equiv", "--fastc", "unused", "--work", "unused", "--steps", "typo"]
        with patch.object(sys, "argv", args), contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as error:
                equiv.main()
            self.assertEqual(error.exception.code, 2)

    def test_run(self):
        code, wall, cpu, rss, output = matrix.run(
            [sys.executable, "-c", "print('done'); raise SystemExit(7)"], None, None)
        self.assertEqual(code, 7)
        self.assertEqual(output.strip(), "done")
        self.assertGreater(wall, 0)
        if matrix.os.name == "nt":
            self.assertIsNone(cpu)
            self.assertGreater(rss, 0)
        elif hasattr(matrix.os, "wait4"):
            self.assertGreaterEqual(cpu, 0)
            self.assertGreater(rss, 0)
        else:
            self.assertIsNone(cpu)
            self.assertIsNone(rss)

    @unittest.skipUnless(matrix.os.name == "nt", "Windows working set")
    def test_peak_includes_freed_memory(self):
        code, _, cpu, peak, _ = matrix.run(
            [sys.executable, "-c", "x = b'x' * (32 * 1024**2); del x"], None, None)
        self.assertEqual(code, 0)
        self.assertIsNone(cpu)
        self.assertGreaterEqual(peak, 32)
        self.assertLess(peak, 1024)
        self.assertIsNone(matrix.windows_peak_mb(object()))

    def test_side_ignores_shared_settings(self):
        env = {"FASTC_CACHE_DIR": "shared", "FASTC_DAEMON": "1"}
        side = matrix.Side("dev", "fastc", "work", "fastc", env)
        self.assertNotIn("FASTC_CACHE_DIR", side.env)
        self.assertNotIn("FASTC_DAEMON", side.env)
        self.assertEqual(env["FASTC_CACHE_DIR"], "shared")

    def test_failed_sample_is_never_a_timing(self):
        with tempfile.TemporaryDirectory() as work:
            args = ["matrix", "--fastc", "dev=fastc", "--work", work, "--commands",
                    "check", "--edits", "cold", "--sizes", "10k"]
            for code in (0, 1):
                with self.subTest(code=code), patch.object(sys, "argv", args), \
                        patch.object(matrix.Side, "fixture", return_value=str(Path(work) / "fixture")), \
                        patch.object(matrix.subprocess, "run", return_value=type("Version", (), {"stdout": "v"})), \
                        patch.object(matrix, "run", return_value=(code, 1.25, None, None, "")), \
                        contextlib.redirect_stdout(io.StringIO()) as output, \
                        contextlib.redirect_stderr(io.StringIO()):
                    if code:
                        with self.assertRaises(SystemExit) as error:
                            matrix.main()
                        self.assertEqual(error.exception.code, 1)
                    else:
                        matrix.main()
                    path = Path(work) / "result.json"
                    path.write_text(output.getvalue(), encoding="utf-8-sig")
                    row = json.loads(output.getvalue())["sizes"]["10k"]["dev"]["check/cold"]
                    self.assertIsNone(row["min_cpu_s"])
                    with contextlib.redirect_stdout(io.StringIO()) as table:
                        matrix.report(path)
                    self.assertIn("failed" if code else "1.25 s | n/a", table.getvalue())


if __name__ == "__main__":
    unittest.main()
