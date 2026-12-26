"""Benchmark CSS input preprocessing on synthetic or local UTF-8 stylesheets."""
import argparse
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def inputs(folder):
    if folder:
        files = sorted(folder.glob("*.css"))
        if not files:
            raise ValueError(f"no .css files in {folder}")
        data = b"\n".join(path.read_bytes() for path in files)
        data.decode("utf-8")
        if not data:
            raise ValueError("empty CSS corpus")
        yield "local", data
    rule = b".item:hover { color: #123; margin: 0 2px; }\n"
    yield "clean", rule * 65536
    yield "mixed", (rule + b"/*\r\n\0\f*/\r") * 65536


def prepare(work, data):
    (work / "input").write_bytes(data)
    expected = data.replace(b"\r\n", b"\n").replace(b"\r", b"\n").replace(b"\f", b"\n")
    (work / "expected").write_bytes(expected.replace(b"\0", b"\xef\xbf\xbd"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True)
    parser.add_argument("--baseline")
    parser.add_argument("--cc", default="clang")
    parser.add_argument("--css-dir", type=Path)
    args = parser.parse_args()
    # Snapshot once: a local checkout can change while compilers run.
    workloads = list(inputs(args.css_dir))
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        print("input variant bytes median_ms p95_ms MiB/s allocs peak_output_bytes exe_bytes")
        for name, fc in [("baseline", args.baseline), ("candidate", args.fastc), ("C", args.fastc)]:
            if not fc:
                continue
            if name != "C":
                compiler = Path(shutil.which(fc) or fc).resolve()
                subprocess.run([compiler, "compile", "--level", "V3", HERE / "css.fc",
                                "-o", work / "generated.c"], cwd=work, check=True)
            exe = work / "css.exe"
            flags = ["-DREFERENCE"] if name == "C" else []
            subprocess.run([args.cc, "-std=gnu11", "-O3", *flags, "-I", work,
                            "-I", HERE.parents[1] / "runtime", HERE / "css.c", "-o", exe],
                           cwd=work, check=True)
            for data in [b"", b"\r", b"\r\r\n", b"\0" * 65, b"\f\n\r", "a😀\r\né".encode()]:
                prepare(work, data)
                subprocess.run([exe], cwd=work, check=True)
            for label, data in workloads:
                prepare(work, data)
                lines = subprocess.check_output([exe, "time"], text=True, cwd=work).splitlines()
                if len(lines) != 21:
                    raise ValueError("missing CSS samples")
                times, allocations, peaks = zip(*(map(int, line.split()) for line in lines))
                median = statistics.median(times)
                print(label, name, len(data), f"{median / 1e6:.3f}", f"{sorted(times)[19] / 1e6:.3f}",
                      f"{len(data) * 1e9 / (1024**2 * median):.1f}", max(allocations),
                      max(peaks), exe.stat().st_size)


if __name__ == "__main__":
    main()
