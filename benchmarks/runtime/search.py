"""Check generated substring search and time late matches in a 1 MiB buffer."""
import argparse
from pathlib import Path
import runpy
import shutil
import statistics
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
measured_output = runpy.run_path(str(HERE.parent / "process_memory.py"))["measured_output"]


def measure(cmd):
    output, peak = measured_output(cmd)
    return output.decode("ascii").splitlines(), peak


def css_samples(exe, path, data):
    for pattern in (b"/*", b"*/", b"url(", b"@media", b"background-color"):
        output, peak = measure([exe, path, pattern.decode()])
        lines = iter(output)
        start = count = total = 0
        while (index := data.find(pattern, start)) != -1:
            if next(lines, None) != f"offset {index}":
                raise ValueError(f"CSS offset mismatch for {pattern!r} at {index}")
            count += 1
            total += index
            start = index + len(pattern)
        times = []
        for line in lines:
            hits, offsets, ns = map(int, line.split())
            if (hits, offsets) != (count, total):
                raise ValueError(f"CSS match mismatch for {pattern!r}")
            times.append(ns)
        if len(times) != 21:
            raise ValueError("incomplete CSS scan")
        yield (len(pattern), pattern.decode()), ([(ns, len(data) / 2**20) for ns in times], peak)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True)
    parser.add_argument("--baseline")
    parser.add_argument("--cc", default="clang")
    parser.add_argument("--css-dir", type=Path)
    args = parser.parse_args()
    print("variant    bytes   case             median_ms     p95_ms      MiB/s  exe_bytes peak_MiB")
    with tempfile.TemporaryDirectory() as tmp:
        css = Path(tmp) / "styles.css"
        if args.css_dir:
            data = b"\n".join(p.read_bytes() for p in sorted(args.css_dir.glob("*.css")))
            if not data:
                raise ValueError("empty stylesheet corpus")
            css.write_bytes(data)
        for name, fc in [("baseline", args.baseline), ("candidate", args.fastc),
                         ("C-memchr", args.fastc)]:
            if not fc:
                continue
            compiler = Path(shutil.which(fc) or fc).resolve()
            reference = name == "C-memchr"
            # Keep each compiler's generated C and runtime header together.
            work = Path(tmp) / ("candidate" if reference else name)
            if not reference:
                work.mkdir()
                subprocess.run([compiler, "compile", HERE / "search.fc",
                                "-o", work / "generated.c"], cwd=work, check=True)
            exe = work / "search.exe"
            subprocess.run([args.cc, "-O3", "-std=gnu11", "-I", work, "-I", ROOT / "runtime",
                            *(["-DREFERENCE"] if reference else []),
                            HERE / "search.c", "-o", exe], cwd=work, check=True)
            cases = ("distinct", "shared-prefix", "shared-ends", "frequent-end")
            output, peak = measure([exe])
            samples = {(n, flag): ([], peak) for n in (1, 8, 64) for flag in range(len(cases))}
            for row in output:
                n, flag, extent, ns = map(int, row.split())
                samples[n, flag][0].append((ns, extent / 2**20))
            if any(len(v) != 21 for v, _ in samples.values()):
                raise ValueError("incomplete search benchmark")
            if args.css_dir:
                samples.update(css_samples(exe, css, data))
            for (n, flag), (rows, peak) in samples.items():
                case = cases[flag] if isinstance(flag, int) else flag
                memory = "n/a" if peak is None else f"{peak:.2f}"
                times = sorted(ns for ns, _ in rows)
                rate = statistics.median(mib * 1e9 / ns for ns, mib in rows)
                print(f"{name:10} {n:5}   {case:15} {times[10] / 1e6:10.3f}"
                      f" {times[19] / 1e6:10.3f} {rate:10.1f} {exe.stat().st_size:10} {memory:>8}")


if __name__ == "__main__":
    main()
