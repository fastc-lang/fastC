"""Compare a built selfhost --pretty with Rust fmt on tracked sources and specs."""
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
    parser.add_argument("--spec-dir", type=Path,
                        help="also require exact formatting of .fcs files under this directory")
    args = parser.parse_args()
    rust, frontend = args.fastc.resolve(), args.selfhost.resolve()
    source_status = compare(rust, frontend, ".fc", args.strict, args.list)
    spec_status = compare(rust, frontend, ".fcs", True, args.list)
    external = 0
    if args.spec_dir:
        paths = sorted(args.spec_dir.resolve().rglob("*.fcs"))
        external = compare(rust, frontend, ".fcs", True, args.list, paths)
    return max(source_status, spec_status, external)


def compare(rust, frontend, suffix, strict, list_paths, paths=None):
    label = suffix
    if paths is None:
        paths = subprocess.check_output(
            ["git", "ls-files", "-z", "--", "*" + suffix], cwd=ROOT
        ).decode().split("\0")
    else:
        label = "external " + suffix
    flags = ["--spec"] if suffix == ".fcs" else []

    def pretty(source):
        return subprocess.check_output([frontend, *flags, "--pretty"], input=source, cwd=ROOT)

    exact = accepted = rejected = failed = syntax = 0
    for path in filter(None, paths):
        source = (ROOT / path).read_bytes()
        tree = subprocess.check_output([rust, "dump-syntax", path], cwd=ROOT)
        parsed = subprocess.check_output([frontend, *flags], input=source, cwd=ROOT)
        tokens = subprocess.check_output([rust, "dump-syntax", "--tokens", path], cwd=ROOT)
        lexed = subprocess.check_output([frontend, "--tokens"], input=source, cwd=ROOT)
        if tokens != lexed or tree != parsed:
            stage = "tokens" if tokens != lexed else "syntax tree"
            print(f"{path}: {stage} differ", file=sys.stderr)
            failed += 1
            continue
        syntax += 1
        expected = subprocess.run([rust, "fmt", path, "-o", "-"], cwd=ROOT,
                                  capture_output=True)
        actual = pretty(source)
        if expected.returncode:
            # Only exclude syntax errors. A crash or formatter failure on
            # parseable source must never improve the reported percentage.
            if tree == actual == b"error\n":
                rejected += 1
                continue
            print(f"{path}: acceptance mismatch or fmt failed", file=sys.stderr)
            failed += 1
            continue
        accepted += 1
        if tree == b"error\n" or actual == b"error\n" or pretty(actual) != actual:
            print(f"{path}: rejected or unstable", file=sys.stderr)
            failed += 1
        elif expected.stdout == actual:
            exact += 1
        elif list_paths or strict:
            print(path)
    print(f"{label} matching tokens and trees: {syntax}; Rust fmt byte matches: {exact}/{accepted}; "
          f"joint syntax rejections: {rejected}; errors: {failed}")
    return int(not accepted or failed or (strict and exact != accepted))


if __name__ == "__main__":
    sys.exit(main())
