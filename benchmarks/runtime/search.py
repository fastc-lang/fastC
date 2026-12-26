"""Check generated substring search and time late matches in a 1 MiB buffer."""
import argparse
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True)
    parser.add_argument("--baseline")
    parser.add_argument("--cc", default="clang")
    args = parser.parse_args()
    print("variant    bytes   distinct_ms   shared_prefix_ms   shared_ends_ms")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for name, fc in [("baseline", args.baseline), ("candidate", args.fastc)]:
            if not fc:
                continue
            compiler = Path(shutil.which(fc) or fc).resolve()
            subprocess.run([compiler, "compile", HERE / "search.fc",
                            "-o", work / "generated.c"], cwd=work, check=True)
            exe = work / "search.exe"
            subprocess.run([args.cc, "-O3", "-std=gnu11", "-I", work, "-I", ROOT / "runtime",
                            HERE / "search.c", "-o", exe], cwd=work, check=True)
            samples = {(n, flag): [] for n in (1, 8, 64) for flag in range(3)}
            for row in subprocess.check_output([exe], text=True).splitlines():
                n, flag, ns = map(int, row.split())
                samples[n, flag].append(ns / 1e6)
            if any(len(v) != 11 for v in samples.values()):
                raise ValueError("incomplete search benchmark")
            for n in (1, 8, 64):
                print(f"{name:10} {n:5} {statistics.median(samples[n, 0]):13.3f}"
                      f" {statistics.median(samples[n, 1]):18.3f}"
                      f" {statistics.median(samples[n, 2]):16.3f}")


if __name__ == "__main__":
    main()
