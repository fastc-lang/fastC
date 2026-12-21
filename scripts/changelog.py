#!/usr/bin/env python3
"""Changelog fragments: `check` validates changes/*.md; `assemble VERSION DATE`
folds them into CHANGELOG.md and deletes them. Stdlib only."""
import pathlib, re, sys

ORDER = ["Added", "Changed", "Changed (stricter)", "Fixed", "Documentation", "Security", "Removed"]
ROOT = pathlib.Path(__file__).resolve().parent.parent
FRAG_DIR = ROOT / "changes"


def fragments():
    return sorted(p for p in FRAG_DIR.glob("*.md") if p.name != "README.md")


def parse(path):
    sections, current = {}, None
    for line in path.read_text(encoding="utf-8").splitlines():
        m = re.match(r"^### (.+?)\s*$", line)
        if m:
            current = m.group(1)
            if current not in ORDER:
                raise SystemExit(f"{path.name}: unknown heading '### {current}' (allowed: {', '.join(ORDER)})")
            sections.setdefault(current, [])
        elif line.strip():
            if current is None:
                raise SystemExit(f"{path.name}: text before the first '### ' heading")
            sections[current].append(line.rstrip())
    if not any(sections.values()):
        raise SystemExit(f"{path.name}: no entries")
    return sections


def check():
    for p in fragments():
        if not re.match(r"^[0-9]+-[a-z0-9-]+\.md$", p.name):
            raise SystemExit(f"{p.name}: name must be <number>-<slug>.md")
        parse(p)
    print(f"changelog fragments ok: {len(fragments())}")


def assemble(version, date):
    merged = {h: [] for h in ORDER}
    frags = fragments()
    for p in frags:
        for h, lines in parse(p).items():
            merged[h].extend(lines)
    body = [f"## [{version}] - {date}", ""]
    for h in ORDER:
        if merged[h]:
            body += [f"### {h}", *merged[h], ""]
    cl = ROOT / "CHANGELOG.md"
    text = cl.read_text(encoding="utf-8")
    marker = "## [Unreleased]\n"
    if marker not in text:
        raise SystemExit("CHANGELOG.md has no '## [Unreleased]' heading")
    head, tail = text.split(marker, 1)
    # Entries still written directly under [Unreleased] (older PRs) stay first.
    nxt = re.search(r"^## \[", tail, flags=re.M)
    legacy = tail[: nxt.start()] if nxt else tail
    rest = tail[nxt.start():] if nxt else ""
    section = "\n".join(body).rstrip() + "\n"
    if legacy.strip():
        section = f"## [{version}] - {date}\n\n" + legacy.strip() + "\n\n" + "\n".join(body[2:]).rstrip() + "\n"
    cl.write_text(head + marker + "\n" + section + "\n" + rest, encoding="utf-8")
    for p in frags:
        p.unlink()
    print(f"assembled {len(frags)} fragment(s) into [{version}]")


if __name__ == "__main__":
    if len(sys.argv) >= 2 and sys.argv[1] == "check":
        check()
    elif len(sys.argv) == 4 and sys.argv[1] == "assemble":
        assemble(sys.argv[2], sys.argv[3])
    else:
        raise SystemExit("usage: changelog.py check | assemble VERSION DATE")
