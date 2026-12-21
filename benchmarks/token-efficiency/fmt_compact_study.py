#!/usr/bin/env python3
"""Static token savings of the implemented shorthand (fastC 1.6).

token_study.py estimates what each RFC 0010 candidate could save, using
compact.py (which has a type oracle). This script measures what fastC 1.6
actually does: every corpus file (the prelude and examples/**/*.fc) is
formatted with `fastc fmt` (the baseline, so layout differences do not
count) and with `fastc fmt --compact`, comments are removed from both, and
the tokens are counted with tiktoken (o200k_base, cl100k_base).

`fmt --compact` only rewrites where the program stays identical, using what
one file says about types, so this is a lower bound on what an agent saves
by writing compact bodies: it never infers the type of a call into another
module's generic function, or drops a cast on a generic argument. For
examples that compile, `tests/body_shorthand.rs` checks the compact file
gives the same C.

    /tmp/tokvenv/bin/python fmt_compact_study.py [--fastc PATH] [--json OUT]
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
from corpus import REPO, corpus  # noqa: E402
from fclex import strip_comments  # noqa: E402


def fmt(fastc: Path, src: str, compact: bool, tmp: Path) -> str | None:
    p = tmp / "f.fc"
    p.write_text(src)
    cmd = [str(fastc), "fmt", str(p), "-o", "-"]
    if compact:
        cmd.insert(2, "--compact")
    r = subprocess.run(cmd, capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else None


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--fastc", type=Path, default=REPO / "target" / "release" / "fastc")
    ap.add_argument("--json", type=Path, default=None)
    args = ap.parse_args(argv)
    try:
        import tiktoken
    except ImportError:
        print("error: needs tiktoken (pip install tiktoken)", file=sys.stderr)
        return 1
    encs = {n: tiktoken.get_encoding(n) for n in ("o200k_base", "cl100k_base")}

    def count(text: str) -> dict:
        return {n: len(e.encode(text, disallowed_special=())) for n, e in encs.items()}

    tmp = Path(tempfile.mkdtemp(prefix="fmt_compact_study_"))
    totals = {g: {"long": {n: 0 for n in encs}, "compact": {n: 0 for n in encs}, "files": 0}
              for g in ("all", "examples", "prelude")}
    skipped = []
    per_file = []
    for name, src in corpus():
        long_ = fmt(args.fastc, src, False, tmp)
        short = fmt(args.fastc, src, True, tmp)
        if long_ is None or short is None:
            skipped.append(name)
            continue
        a, b = count(strip_comments(long_)), count(strip_comments(short))
        groups = ["all", "prelude" if name == "<prelude>" else "examples"]
        for g in groups:
            totals[g]["files"] += 1
            for n in encs:
                totals[g]["long"][n] += a[n]
                totals[g]["compact"][n] += b[n]
        per_file.append({"file": name, "long": a, "compact": b})

    print("| Corpus | Files | Long form (o200k) | `fmt --compact` (o200k) | Saved | Saved (cl100k) |")
    print("|---|---:|---:|---:|---:|---:|")
    for g in ("all", "examples", "prelude"):
        t = totals[g]
        lo, co = t["long"]["o200k_base"], t["compact"]["o200k_base"]
        lc, cc = t["long"]["cl100k_base"], t["compact"]["cl100k_base"]
        print(f"| {g} | {t['files']} | {lo:,} | {co:,} | {lo - co:,} ({100 * (lo - co) / lo:.1f}%) "
              f"| {lc - cc:,} ({100 * (lc - cc) / lc:.1f}%) |")
    if skipped:
        print(f"\nSkipped (fmt failed): {', '.join(skipped)}")
    if args.json:
        args.json.write_text(json.dumps({"totals": totals, "skipped": skipped,
                                         "files": per_file}, indent=1) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
