from pathlib import Path
import runpy
import subprocess
import sys
import unittest

memory_run = runpy.run_path(str(Path(__file__).with_name("programs.py")))["memory_run"]


class ProgramMemory(unittest.TestCase):
    def test_binary_input_and_output_larger_than_a_pipe(self):
        data = bytes(range(256)) * 4096
        cmd = [sys.executable, "-c",
               "import sys; sys.stdout.buffer.write(sys.stdin.buffer.read()[::-1])"]
        peak = memory_run(cmd, data, data[::-1])
        if peak is not None:
            self.assertGreater(peak, 0)

    def test_failure_even_with_expected_output(self):
        with self.assertRaises(subprocess.CalledProcessError) as caught:
            memory_run([sys.executable, "-c", "raise SystemExit(17)"], b"", b"")
        self.assertEqual(caught.exception.returncode, 17)

    def test_different_output_fails(self):
        with self.assertRaisesRegex(ValueError, "output mismatch"):
            memory_run([sys.executable, "-c", "pass"], b"", b"missing")


if __name__ == "__main__":
    unittest.main()
