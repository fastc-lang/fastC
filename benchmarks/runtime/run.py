"""Measure generated str::push_bytes or vec::extend against preallocated memcpy."""
import argparse
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def measure(work, cc, label, reference=False, extend=False):
    exe = work / ("append.exe" if os.name == "nt" else "append")
    flags = ["-DREFERENCE"] if reference else []
    if extend:
        flags.append("-DEXTEND")
    subprocess.run([cc, "-std=gnu11", "-O3", *flags, "-I", work,
                    "-I", HERE.parents[1] / "runtime", HERE / "append.c",
                    "-o", exe], cwd=work, check=True)
    output = subprocess.check_output([exe], cwd=work, text=True)
    samples = {n: [] for n in (8, 64, 512, 4096)}
    for line in output.splitlines():
        n, ns, allocs, resizes, peak = map(int, line.split())
        if (allocs, resizes, peak) != (1, 0, 8 * 1024 * 1024) or ns <= 0:
            raise ValueError(f"unexpected runtime counters: {line}")
        samples[n].append(ns)
    for n, times in samples.items():
        if len(times) != 21:
            raise ValueError(f"incomplete measurements for {n} bytes")
        median = statistics.median(times)
        p95 = sorted(times)[19]
        print(f"{label:10} {n:5} {median / 1e6:10.3f} {p95 / 1e6:10.3f}"
              f" {8e9 / median:10.1f} {exe.stat().st_size:10}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True)
    parser.add_argument("--baseline")
    parser.add_argument("--cc", default="clang")
    parser.add_argument("--extend", action="store_true", help="measure vec::extend on bytes")
    args = parser.parse_args()
    print("variant    bytes  median_ms     p95_ms      MiB/s  exe_bytes")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for name, compiler in [("baseline", args.baseline), ("candidate", args.fastc)]:
            if not compiler:
                continue
            path = Path(shutil.which(compiler) or compiler).resolve()
            subprocess.run([path, "compile", HERE / "append.fc", "-o", work / "generated.c"],
                           cwd=work, check=True)
            measure(work, args.cc, name, extend=args.extend)
        measure(work, args.cc, "memcpy", reference=True)


if __name__ == "__main__":
    main()
