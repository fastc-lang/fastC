"""No Cargo: exercise the CI transport and compare both shard paths."""

import contextlib
import csv
import io
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

import fault_bundle as bundle
import fault_injection as fi


class Pilot(unittest.TestCase):
    def setUp(self):
        stack = self.enterContext(contextlib.ExitStack())
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=fi.ROOT))).resolve()
        self.profile = self.root / "target/faults"
        self.archive = self.root / "build.tar.zst"
        self.bins = [
            ("lib", str(self.profile / "deps/fastc-0123456789abcdef")),
            ("bin", str(self.profile / "deps/fastc-1123456789abcdef")),
            ("sample", str(self.profile / "build/fastc/4644a39fce8ebf65/out/sample-4644a39fce8ebf65")),
        ]
        tests = self.root / "crates/fastc/tests"
        tests.mkdir(parents=True)
        (tests / "sample.rs").touch()
        self.paths = bundle.files(self.root, self.bins)
        for p in self.paths:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(p.name.encode())
        stack.enter_context(patch.dict(os.environ, GITHUB_OUTPUT=str(self.root / "output")))
        if sys.platform == "win32" and not shutil.which("zstd"):
            # Only the compressor is substituted; use real zstd on Actions.
            stack.enter_context(patch("fault_bundle.subprocess.run",
                                     side_effect=lambda cmd, **kw: shutil.copyfile(cmd[-3], cmd[-1])))
        stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
        stack.enter_context(contextlib.redirect_stderr(io.StringIO()))

    def prepare(self):
        bundle.pack(self.root, self.archive, {"sha": "abc", "image": "1"}, self.bins)
        shutil.rmtree(self.profile)
        os.environ["FAULT_BUNDLE_SHA256"] = (self.root / "output").read_text().strip().split("=")[1]

    def test_exact_paths_including_cli(self):
        self.prepare()
        bins = bundle.restore(self.root, self.archive, {"sha": "abc", "image": "1"})
        self.assertEqual(list(map(tuple, bins)), self.bins)
        for p in self.paths:
            self.assertEqual(p.read_bytes(), p.name.encode())

    def test_cargo_unit_paths_are_bound_to_the_target_and_hash(self):
        directory = self.profile / "build/fastc/4644a39fce8ebf65/out"
        for filename in ("other-4644a39fce8ebf65", "sample-0000000000000000", "sample"):
            with self.subTest(filename=filename), self.assertRaises(ValueError):
                bundle.files(self.root, self.bins[:-1] + [("sample", str(directory / filename))])

    def test_context_binds_run_checkout_and_settings(self):
        env = dict.fromkeys(("GITHUB_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT",
                             "GITHUB_WORKFLOW_REF", "GITHUB_REPOSITORY", "ImageOS",
                             "ImageVersion", "RUNNER_OS", "RUNNER_ARCH"), "fixture")
        env["GITHUB_WORKSPACE"] = str(self.root)
        def output(cmd, **kw):
            return "" if cmd[:2] == ("git", "diff") else "fixture"

        with (patch.dict(os.environ, env), patch("subprocess.check_output", side_effect=output)):
            ctx = bundle.context(self.root, {"seed": "7"}, 2, 3600)
            self.assertNotEqual(ctx, bundle.context(self.root, {"seed": "8"}, 2, 3600))
            for key in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "ImageVersion", "FASTC_SOUNDNESS_ONLY"):
                with patch.dict(os.environ, {key: "changed"}):
                    self.assertNotEqual(ctx, bundle.context(self.root, {"seed": "7"}, 2, 3600))
            for key in ("GITHUB_SHA", "GITHUB_WORKSPACE"):
                with patch.dict(os.environ, {key: "changed"}), self.assertRaises(ValueError):
                    bundle.context(self.root, {"seed": "7"}, 2, 3600)

    def test_fail_closed(self):
        for bins in (self.bins[:-1], self.bins + self.bins[:1],
                     self.bins[:-1] + [("sample", str(self.root / "sample-abcd"))]):
            with self.assertRaises(ValueError):
                bundle.files(self.root, bins)
        self.paths[0].unlink()
        with self.assertRaises(ValueError):
            bundle.pack(self.root, self.archive, {}, self.bins)
        self.paths[0].write_bytes(b"cli")
        self.prepare()
        for ctx in ({"sha": "def", "image": "1"}, {"sha": "abc", "image": "2"}):
            with self.assertRaisesRegex(ValueError, "context"):
                bundle.restore(self.root, self.archive, ctx)
        self.archive.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "digest"):
            bundle.restore(self.root, self.archive, {})
        self.assertFalse(self.profile.exists())

    def test_failed_baseline_never_published(self):
        with (patch.object(sys, "argv", ["fi", "--prepare-baseline", str(self.archive)]),
              patch.object(bundle, "context", return_value={}),
              patch.object(fi, "build", return_value=self.bins),
              patch.object(fi, "run_all", return_value={"bin": (set(), False, True, 1)}),
              self.assertRaisesRegex(SystemExit, "baseline must pass")):
            fi.main()
        self.assertFalse(self.archive.exists())

    def test_shard_parity(self):
        names = [f[0] for f in fi.faults()]
        self.assertEqual(len(set(names)), 149)
        def results(bins, fault, *_):
            self.assertEqual(bins, self.bins)
            if fault in (None, names[0]) or fault in fi.HARMLESS:
                return {"lib": (set(), False, False, 0)}
            return {"lib": ({"case"}, False, False, 0)}

        with (patch.object(fi, "build", return_value=self.bins) as build,
              patch.object(fi, "run_all", side_effect=results) as run,
              patch.object(bundle, "context", return_value={}),
              patch.object(bundle, "restore", return_value=self.bins)):
            for k in range(1, 33):
                outputs = []
                for extra in ([], ["--reuse-baseline", "fixture"]):
                    argv = ["fi", "--out", str(self.root), "--shard", f"{k}/32", *extra]
                    run.reset_mock()
                    with patch.object(sys, "argv", argv):
                        status = fi.main()
                    self.assertEqual([c.args[1] for c in run.call_args_list],
                                     ([] if extra else [None]) + names[k-1::32])
                    with (self.root / "faults.csv").open() as f:
                        outputs.append((status, list(csv.DictReader(f))))
                self.assertEqual(outputs[0], outputs[1])
                self.assertEqual(outputs[0][0], int(k == 1))
            self.assertEqual(build.call_count, 32)


if __name__ == "__main__":
    unittest.main()
