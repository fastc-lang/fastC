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
    print("variant    bytes   case             median_ms     p95_ms      MiB/s  exe_bytes")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for name, fc in [("baseline", args.baseline), ("candidate", args.fastc),
                         ("C-memchr", args.fastc)]:
            if not fc:
                continue
            compiler = Path(shutil.which(fc) or fc).resolve()
            reference = name == "C-memchr"
            if not reference:
                subprocess.run([compiler, "compile", HERE / "search.fc",
                                "-o", work / "generated.c"], cwd=work, check=True)
            exe = work / "search.exe"
            subprocess.run([args.cc, "-O3", "-std=gnu11", "-I", work, "-I", ROOT / "runtime",
                            *(["-DREFERENCE"] if reference else []),
                            HERE / "search.c", "-o", exe], cwd=work, check=True)
            samples = {(n, flag): [] for n in (1, 8, 64) for flag in range(3)}
            for row in subprocess.check_output([exe], text=True).splitlines():
                n, flag, extent, ns = map(int, row.split())
                samples[n, flag].append((ns, extent / 2**20))
            if any(len(v) != 21 for v in samples.values()):
                raise ValueError("incomplete search benchmark")
            for (n, flag), rows in samples.items():
                case = ("distinct", "shared-prefix", "shared-ends")[flag]
                times = sorted(ns for ns, _ in rows)
                rate = statistics.median(mib * 1e9 / ns for ns, mib in rows)
                print(f"{name:10} {n:5}   {case:15} {times[10] / 1e6:10.3f}"
                      f" {times[19] / 1e6:10.3f} {rate:10.1f} {exe.stat().st_size:10}")


if __name__ == "__main__":
    main()
