#!/usr/bin/env python3
"""Secondary (post-hoc) code-size measures for an eval_compact.py run.

The pre-registered metric is the o200k size of each first answer as
written. It is noisy: answers differ in algorithm, helpers and comments
between arms. This script adds two measures, labelled post hoc in the RFC:

- the first answers without comments;
- paired: each first answer formatted with `fastc fmt` and with
  `fastc fmt --compact` (fastC 1.6), comments removed, i.e. the same
  program in both forms. On the current arm this is what the compact form
  would have saved; on the compact arm, how much was left to compact.

    /tmp/tokvenv/bin/python paired_sizes.py results/eval-claude-code --fastc PATH
"""

from __future__ import annotations

import argparse
import re
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
from corpus import REPO  # noqa: E402
from fclex import strip_comments  # noqa: E402


def first_code(text: str) -> str | None:
    m = re.search(r"```(?:fastc|fc)?\n(.*?)```", text, re.DOTALL)
    return m.group(1) if m else None


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out", type=Path)
    ap.add_argument("--fastc", type=Path, default=REPO / "target" / "release" / "fastc")
    args = ap.parse_args(argv)
    import tiktoken
    enc = tiktoken.get_encoding("o200k_base")

    def tok(s: str) -> int:
        return len(enc.encode(s, disallowed_special=()))

    tmp = Path(tempfile.mkdtemp(prefix="paired_sizes_"))

    def fmt(src: str, compact: bool) -> str | None:
        p = tmp / "x.fc"
        p.write_text(src)
        cmd = [str(args.fastc), "fmt", str(p), "-o", "-"] + (["--compact"] if compact else [])
        r = subprocess.run(cmd, capture_output=True, text=True)
        return r.stdout if r.returncode == 0 else None

    print("| Arm | First answers | As written (o200k, mean) | Without comments | "
          "Same program: `fmt` -> `fmt --compact` (no comments) |")
    print("|---|---:|---:|---:|---|")
    for arm in ("current", "compact"):
        raw, bare, pairs = [], [], []
        for f in sorted(args.out.glob(f"records/{arm}/*/*/*.turn0.txt")):
            code = first_code(f.read_text())
            if not code:
                continue
            raw.append(tok(code))
            bare.append(tok(strip_comments(code)))
            a, b = fmt(code, False), fmt(code, True)
            if a and b:
                pairs.append((tok(strip_comments(a)), tok(strip_comments(b))))
        if not raw:
            continue
        la, lb = sum(p[0] for p in pairs), sum(p[1] for p in pairs)
        print(f"| {arm} | {len(raw)} | {statistics.mean(raw):.1f} | {statistics.mean(bare):.1f} | "
              f"{la / len(pairs):.1f} -> {lb / len(pairs):.1f} ({100 * (1 - lb / la):.1f}% saved, "
              f"n={len(pairs)}) |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
