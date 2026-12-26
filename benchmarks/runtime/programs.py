"""Compare whole-program latency and exact output of two generated binaries."""
import argparse
from pathlib import Path
import runpy
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
wait_usage = runpy.run_path(str(ROOT / "benchmarks/process_memory.py"))["wait_usage"]


def memory_run(cmd, data, expected):
    # Use a separate run so collecting memory does not change the pipe timings.
    # File-backed stdin avoids blocking on two full pipes before wait4.
    # Linux wait4 may include Python's resident set inherited at fork.
    # GNU time forks from a much smaller process, isolating the workload
    # from buffers retained by the benchmark driver.
    linux = sys.platform.startswith("linux")
    with tempfile.TemporaryFile() as source, tempfile.TemporaryDirectory() as tmp:
        source.write(data)
        source.seek(0)
        report = Path(tmp, "rss")
        measure = ["/usr/bin/time", "-f", "%M", "-o", report, "--", *cmd] if linux else cmd
        with subprocess.Popen(measure, stdin=source, stdout=subprocess.PIPE) as child:
            output = child.stdout.read()
            _, peak = wait_usage(child)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, cmd)
            if output != expected:
                raise ValueError(f"memory run output mismatch in {cmd[0]}")
            if linux:
                kib = int(report.read_text().strip())
                return kib / 1024 if kib > 0 else None
            return peak


def compare(exes, label, flags, data, expected):
    samples = [[], []]
    for cycle in range(22):
        for j in (cycle % 2, 1 - cycle % 2):
            start = time.perf_counter_ns()
            out = subprocess.check_output([exes[j], *flags], input=data)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            if expected is None:
                if len(out) < 10000:
                    raise ValueError(f"{label}: unexpectedly short baseline")
                expected = out
            if out != expected:
                raise ValueError(f"{label}: output mismatch in {exes[j]}")
            if cycle:
                samples[j].append(elapsed)
    for name, times, exe in zip(("baseline", "candidate"), samples, exes):
        peak = memory_run([exe, *flags], data, expected)
        memory = "n/a" if peak is None else f"{peak:.2f}"
        print(f"{label:10} {name:10} {len(expected):9} "
              f"{statistics.median(times):10.3f} {sorted(times)[19]:10.3f} "
              f"{memory:>10} {exe.stat().st_size:10}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True)
    parser.add_argument("--baseline", required=True)
    parser.add_argument("--cc", default="clang")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--lines-only", action="store_true")
    modes.add_argument("--repeat-only", action="store_true")
    args = parser.parse_args()
    print("workload   variant    out_bytes  median_ms     p95_ms   peak_MiB  exe_bytes")
    with tempfile.TemporaryDirectory() as tmp:
        workloads = [("lines", "benchmarks/runtime/lines.fc"),
                     ("repeat", "benchmarks/runtime/repeat.fc"),
                     ("frontend", "selfhost/src/main.fc")]
        for name, source in workloads:
            if (args.lines_only and name != "lines") or (args.repeat_only and name != "repeat"):
                continue
            exes = []
            for i, fc in enumerate([args.baseline, args.fastc]):
                compiler = Path(shutil.which(fc) or fc).resolve()
                c = Path(tmp, f"{name}{i}.c")
                exe = c.with_suffix(".exe")
                subprocess.run([compiler, "compile", "--level", "V3", ROOT / source,
                                "-o", c], cwd=tmp, check=True)
                subprocess.run([args.cc, "-O3", "-I", ROOT / "runtime", c,
                                "-o", exe], cwd=tmp, check=True)
                exes.append(exe)
            if name == "lines":
                expected = (b"0123456789abcde\0" * 256 + b"\n") * 1024
                compare(exes, name, [], b"", expected)
            elif name == "repeat":
                compare(exes, name, [], b"", b"0123456789abcde\0" * 262144 + b"\n")
            else:
                data = (ROOT / "selfhost/src/parser.fc").read_bytes()
                for mode in ["tokens", "syntax", "pretty"]:
                    flags = [] if mode == "syntax" else ["--" + mode]
                    compare(exes, mode, flags, data, None)


if __name__ == "__main__":
    main()
