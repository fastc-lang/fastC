"""Compare a built selfhost --pretty with Rust fmt on tracked .fc files."""
import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fastc", required=True, type=Path)
    parser.add_argument("--selfhost", required=True, type=Path)
    parser.add_argument("--strict", action="store_true",
                        help="also fail on layout and comment differences")
    parser.add_argument("--list", action="store_true", help="list differing paths")
    args = parser.parse_args()
    rust, frontend = args.fastc.resolve(), args.selfhost.resolve()
    paths = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "*.fc"], cwd=ROOT
    ).decode().split("\0")

    def pretty(source):
        return subprocess.check_output([frontend, "--pretty"], input=source, cwd=ROOT)

    exact = accepted = rejected = failed = 0
    for path in filter(None, paths):
        source = (ROOT / path).read_bytes()
        expected = subprocess.run([rust, "fmt", path, "-o", "-"], cwd=ROOT,
                                  capture_output=True)
        actual = pretty(source)
        if expected.returncode:
            # Only exclude syntax errors. A crash or formatter failure on
            # parseable source must never improve the reported percentage.
            tree = subprocess.check_output([rust, "dump-syntax", path], cwd=ROOT)
            if tree == actual == b"error\n":
                rejected += 1
                continue
            print(f"{path}: acceptance mismatch or fmt failed", file=sys.stderr)
            failed += 1
            continue
        accepted += 1
        if actual == b"error\n" or pretty(actual) != actual:
            print(f"{path}: rejected or unstable", file=sys.stderr)
            failed += 1
        elif expected.stdout == actual:
            exact += 1
        elif args.list:
            print(path)
    print(f"Rust fmt byte matches: {exact}/{accepted}; "
          f"joint syntax rejections: {rejected}; errors: {failed}")
    return int(not accepted or failed or (args.strict and exact != accepted))


if __name__ == "__main__":
    sys.exit(main())
