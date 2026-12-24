#!/usr/bin/env python3
"""Check every https://docs.fastc-lang.com link in the repository against a
built copy of the documentation site.

Usage: python3 scripts/check_docs_urls.py SITE_DIR

SITE_DIR is the output of `mkdocs build` for documentation/ (CI job
"Documentation site"). The site uses directory URLs, so
documentation/docs/language/contracts.md is published at
/language/contracts/. For each link found in a git-tracked file (README,
THREAT_MODEL.md, compiler messages, the skill, the docs pages) this
reports:

- a page that does not exist in the built site;
- a page link without the trailing slash (it only works through a
  redirect, if the host adds one);
- a `#fragment` that is not an id on the page.

Exit status: 0 when every link resolves, 1 otherwise.
"""

import re
import subprocess
import sys
from pathlib import Path

URL = re.compile(r"https?://docs\.fastc-lang\.com(/[^\s)\]>\"'`\\]*)?")


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: python3 scripts/check_docs_urls.py SITE_DIR", file=sys.stderr)
        return 2
    site = Path(sys.argv[1])
    if not (site / "index.html").is_file():
        print(f"{site}: no index.html; run mkdocs build first", file=sys.stderr)
        return 2
    root = Path(
        subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    )
    files = subprocess.run(
        ["git", "ls-files", "-z"], cwd=root, check=True, capture_output=True
    ).stdout.split(b"\0")

    problems = []
    checked = 0
    for name in files:
        if not name:
            continue
        rel = name.decode()
        path = root / rel
        try:
            text = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, IsADirectoryError, FileNotFoundError):
            continue
        for lineno, line in enumerate(text.splitlines(), 1):
            for m in URL.finditer(line):
                checked += 1
                url = m.group(0).rstrip(".,;:")
                page = (m.group(1) or "/").rstrip(".,;:")
                page, _, frag = page.partition("#")
                where = f"{rel}:{lineno}: {url}"
                if page and not page.endswith("/") and not page.endswith(".html"):
                    problems.append(f"{where}: add the trailing slash (directory URLs)")
                    page += "/"
                target = site / page.lstrip("/")
                if page.endswith("/"):
                    target = target / "index.html"
                if not target.is_file():
                    problems.append(f"{where}: no such page in the built site")
                    continue
                if frag and f'id="{frag}"' not in target.read_text(encoding="utf-8"):
                    problems.append(f"{where}: no anchor #{frag} on that page")

    for p in problems:
        print(p)
    print(f"{checked} docs.fastc-lang.com links checked, {len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
