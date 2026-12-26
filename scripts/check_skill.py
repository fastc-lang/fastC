#!/usr/bin/env python3
"""Validate the fastC Agent Skill in skills/fastc/.

Checks, in order:

1. Frontmatter. SKILL.md starts with a YAML block holding `name` and
   `description`. `name` is lowercase letters, digits and hyphens (max 64
   chars) and matches the directory name; `description` is non-empty, at
   most 1024 chars and contains no XML tags.
2. Links. Every relative markdown link in the skill points at a file
   that exists.
3. Commands. Every `fastc <subcommand> [--flag ...]` written in a code
   span or code block names a real subcommand, and every flag appears in
   `fastc <subcommand> --help`.
4. Code. Every ```fastc block compiles with `fastc compile` and the C
   compiler (blocks containing a ❌ marker are deliberate mistakes and are
   skipped). A block preceded by `<!-- expect-prove: pass -->` or
   `<!-- expect-prove: disproved -->` must give that `fastc prove` result;
   this needs `z3` on PATH and is skipped with a notice otherwise.
5. Shell. Every ```bash / ```sh / ```shell block parses (`bash -n`). When
   `avfs` (agentvfs) or `grite` is on PATH, every `avfs [global flags]
   <subcommand> [<subcommand>] [--flag ...]` (and the same for `grite`,
   since 2.0) names real subcommands and flags, as for `fastc` (flags after
   `--` belong to the proxied command and are not checked); otherwise this
   is skipped with a notice.
6. Guide (since 1.6 (unreleased)). Every `<!-- guide:NAME -->` ... `<!-- /guide -->`
   section is printed verbatim (minus HTML comment lines) by `fastc guide
   NAME`, so the guide can't drift from the skill; every `fastc guide X`
   the skill mentions is a real topic; the copy compiled into the
   compiler (crates/fastc/skill) matches the skill; and SKILL.md stays
   within its size budget (it is re-read on every agent turn once loaded).

Usage:
    python3 scripts/check_skill.py [--fastc PATH] [--skill DIR] [--verbose]
"""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DEFAULT_SKILL = REPO / "skills" / "fastc"
DEFAULT_FASTC = REPO / "target" / "release" / "fastc"
RUNTIME = REPO / "runtime"
EMBEDDED_SKILL = REPO / "crates" / "fastc" / "skill"
# SKILL.md is loaded into the agent's context and re-read on every turn
# (benchmarks/agent-guidance/ANALYSIS.md). Keep it near 10 KB.
SKILL_MD_BUDGET = 12_000

FRONTMATTER_RE = re.compile(r"\A---\n(.*?)\n---\n", re.DOTALL)
NAME_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
LINK_RE = re.compile(r"\[[^\]]*\]\(([^)\s]+)\)")
FENCE_RE = re.compile(r"^```([A-Za-z0-9_+-]*)\n(.*?)^```", re.DOTALL | re.MULTILINE)
INLINE_CODE_RE = re.compile(r"`([^`\n]+)`")
EXPECT_RE = re.compile(r"<!--\s*expect-prove:\s*(pass|disproved)\s*-->\s*\n*\Z")
COMMAND_RE = re.compile(r"(?<![\w/.-])fastc\s+([a-z][a-z0-9-]*)([^\n#`|;&]*)")
SHELL_LANGS = ("bash", "sh", "shell")
# Other tools whose commands the skill shows: the regex finding a command,
# and the flags that take a value before the subcommand.
TOOLS = {
    "avfs": (re.compile(r"(?<![\w/.-])avfs\s+([^\n#`|;&)]*)"), ("--vault",)),
    "grite": (re.compile(r"(?<![\w/.-])grite\s+([^\n#`|;&)]*)"), ("--actor", "--data-dir")),
}


def parse_frontmatter(text: str) -> tuple[dict[str, str], list[str]]:
    """Parse a flat `key: value` YAML block. The skill only needs scalar
    keys, so this avoids a PyYAML dependency; folded or quoted values
    are accepted."""
    errors: list[str] = []
    m = FRONTMATTER_RE.match(text)
    if not m:
        return {}, ["SKILL.md must start with a `---` YAML frontmatter block"]
    fields: dict[str, str] = {}
    key = None
    for line in m.group(1).splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if line[0] in " \t" and key is not None:
            fields[key] = (fields[key] + " " + line.strip()).strip()
            continue
        if ":" not in line:
            errors.append(f"frontmatter: cannot parse line {line!r}")
            continue
        key, _, value = line.partition(":")
        key = key.strip()
        value = value.strip()
        if value in (">", "|", ">-", "|-"):
            value = ""
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        fields[key] = value
    return fields, errors


def check_frontmatter(skill_dir: Path, text: str) -> list[str]:
    fields, errors = parse_frontmatter(text)
    if not fields:
        return errors
    name = fields.get("name", "")
    desc = fields.get("description", "")
    if not name:
        errors.append("frontmatter: `name` is missing")
    elif not NAME_RE.match(name) or len(name) > 64:
        errors.append(f"frontmatter: name {name!r} must be lowercase "
                      "letters, digits and hyphens, at most 64 chars")
    elif name != skill_dir.name:
        errors.append(f"frontmatter: name {name!r} does not match the "
                      f"directory name {skill_dir.name!r}")
    if not desc:
        errors.append("frontmatter: `description` is missing")
    elif len(desc) > 1024:
        errors.append(f"frontmatter: description is {len(desc)} chars (max 1024)")
    elif re.search(r"<[A-Za-z/][^>]*>", desc):
        errors.append("frontmatter: description must not contain XML tags")
    return errors


def check_links(md: Path, text: str) -> list[str]:
    errors = []
    for target in LINK_RE.findall(text):
        if re.match(r"^[a-z]+:", target) or target.startswith("#"):
            continue
        path = (md.parent / target.split("#", 1)[0]).resolve()
        if not path.exists():
            errors.append(f"{md.name}: broken link {target}")
    return errors


def code_segments(text: str) -> list[str]:
    """Code blocks (non-fastc) and inline code spans: where commands live."""
    segs = [body for lang, body in FENCE_RE.findall(text) if lang not in ("fastc", "fc")]
    prose = FENCE_RE.sub("", text)
    segs.extend(INLINE_CODE_RE.findall(prose))
    return segs


def help_text(fastc: Path, words: tuple[str, ...], cache: dict) -> str | None:
    if words not in cache:
        r = subprocess.run([str(fastc), *words, "--help"], capture_output=True, text=True)
        cache[words] = r.stdout if r.returncode == 0 else None
    return cache[words]


def check_commands(fastc: Path, md: Path, text: str, verbose: bool) -> list[str]:
    errors = []
    cache: dict[str, str | None] = {}
    seen = set()
    for seg in code_segments(text):
        for m in COMMAND_RE.finditer(seg):
            sub, rest = m.group(1), m.group(2)
            flags = [t.split("=", 1)[0] for t in rest.split() if t.startswith("-") and t != "-"]
            words: tuple[str, ...] = (sub,)
            help_out = help_text(fastc, words, cache)
            first = rest.split()[:1]
            # A nested subcommand (`fastc spec check`): its own help has the flags.
            if help_out is not None and first and first[0] in subcommands(help_out):
                words = (sub, first[0])
                help_out = help_text(fastc, words, cache)
            sub = " ".join(words)
            key = (words, tuple(flags))
            if key in seen:
                continue
            seen.add(key)
            if help_out is None:
                errors.append(f"{md.name}: `fastc {sub}` is not a fastc subcommand")
                continue
            for flag in flags:
                if not re.search(rf"(?<![\w-]){re.escape(flag)}(?![\w-])", help_out):
                    errors.append(f"{md.name}: `fastc {sub}` has no flag {flag}")
            if verbose:
                print(f"  ok  fastc {sub} {' '.join(flags)}".rstrip())
    return errors


def check_shell(md: Path, text: str, verbose: bool) -> list[str]:
    """Every shell block parses with `bash -n`."""
    errors = []
    bash = shutil.which("bash")
    if bash is None:
        return errors
    for m in FENCE_RE.finditer(text):
        if m.group(1) not in SHELL_LANGS:
            continue
        line = text.count("\n", 0, m.start()) + 1
        r = subprocess.run([bash, "-n"], input=m.group(2), capture_output=True, text=True)
        if r.returncode != 0:
            errors.append(f"{md.name}:{line}: shell block does not parse: {r.stderr.strip()}")
        elif verbose:
            print(f"  ok  {md.name}:{line} (bash -n)")
    return errors


def tool_help(exe: str, words: tuple[str, ...], cache: dict) -> str | None:
    if words not in cache:
        r = subprocess.run([exe, *words, "--help"], capture_output=True, text=True)
        cache[words] = r.stdout if r.returncode == 0 else None
    return cache[words]


def subcommands(help_out: str) -> set[str]:
    """The subcommand names in the `Commands:` section of a clap help."""
    names: set[str] = set()
    section = help_out.split("Commands:", 1)
    if len(section) < 2:
        return names
    for ln in section[1].splitlines():
        if not ln.startswith("  "):
            if ln.strip():
                break
            continue
        names.add(ln.split()[0])
    return names


def check_tool(name: str, exe: str, md: Path, text: str, verbose: bool) -> list[str]:
    """`avfs` or `grite` commands in code name real subcommands and flags."""
    errors = []
    cache: dict = {}
    seen = set()
    regex, value_flags = TOOLS[name]
    for seg in code_segments(text):
        for m in regex.finditer(seg):
            tokens = m.group(1).split()
            if "--" in tokens:
                tokens = tokens[: tokens.index("--")]
            flags, words = [], []
            i = 0
            while i < len(tokens):
                t = tokens[i]
                if t.startswith("-"):
                    flags.append(t.split("=", 1)[0])
                    if t in value_flags and not words:
                        i += 1
                elif not words or (len(words) == 1 and t in subcommands(
                        tool_help(exe, (words[0],), cache) or "")):
                    if re.fullmatch(r"[a-z][a-z-]*", t) and len(words) < 2:
                        words.append(t)
                i += 1
            key = (tuple(words), tuple(flags))
            if not words or key in seen:
                continue
            seen.add(key)
            help_out = tool_help(exe, tuple(words), cache)
            if help_out is None:
                errors.append(f"{md.name}: `{name} {' '.join(words)}` is not a {name} command")
                continue
            for flag in flags:
                if not re.search(rf"(?<![\w-]){re.escape(flag)}(?![\w-])", help_out):
                    errors.append(f"{md.name}: `{name} {' '.join(words)}` has no flag {flag}")
            if verbose:
                print(f"  ok  {name} {' '.join(words)} {' '.join(flags)}".rstrip())
    return errors


GUIDE_OPEN_RE = re.compile(r"^<!--\s*guide:([\w-]+)\s*-->$")
GUIDE_MENTION_RE = re.compile(r"(?<![\w/.-])fastc guide ([a-z][\w-]*)")


def guide_topics(text: str) -> dict[str, str]:
    """The guide sections of one file, as `fastc guide` prints them."""
    topics: dict[str, str] = {}
    name, lines = None, []
    for line in text.splitlines():
        t = line.strip()
        m = GUIDE_OPEN_RE.match(t)
        if m:
            name, lines = m.group(1), []
            continue
        if t == "<!-- /guide -->":
            if name is not None:
                while lines and not lines[0].strip():
                    lines.pop(0)
                while lines and not lines[-1].strip():
                    lines.pop()
                topics[name] = "\n".join(lines) + "\n"
            name = None
            continue
        if name is not None and not (t.startswith("<!--") and t.endswith("-->")):
            lines.append(line)
    return topics


def check_guide(fastc: Path, skill: Path, docs: list[Path]) -> list[str]:
    errors = []
    topics: dict[str, str] = {}
    for md in docs:
        for name, text in guide_topics(md.read_text()).items():
            if name in topics:
                errors.append(f"{md.name}: guide topic {name!r} defined twice")
            topics[name] = text
    r = subprocess.run([str(fastc), "guide", "--list"], capture_output=True, text=True)
    listed = r.stdout.split() if r.returncode == 0 else []
    if sorted(listed) != sorted(topics):
        errors.append(f"`fastc guide --list` gives {listed}, the skill marks {sorted(topics)} "
                      "(rebuild fastc, or copy skills/fastc to crates/fastc/skill)")
    for name, text in topics.items():
        r = subprocess.run([str(fastc), "guide", name], capture_output=True, text=True)
        if r.stdout != text:
            errors.append(f"`fastc guide {name}` differs from the skill's section "
                          "(rebuild fastc, or copy skills/fastc to crates/fastc/skill)")
    for md in docs:
        for m in GUIDE_MENTION_RE.finditer(md.read_text()):
            if m.group(1) not in topics and not m.group(1).startswith("-"):
                errors.append(f"{md.name}: `fastc guide {m.group(1)}` is not a guide topic")
    if "overview" not in topics:
        errors.append("SKILL.md: no `<!-- guide:overview -->` section (what `fastc guide` prints)")
    if skill.resolve() == DEFAULT_SKILL.resolve() and EMBEDDED_SKILL.exists():
        for md in docs:
            rel = md.relative_to(skill)
            copy = EMBEDDED_SKILL / rel
            if not copy.exists() or copy.read_text() != md.read_text():
                errors.append(f"crates/fastc/skill/{rel} differs from skills/fastc/{rel}: "
                              "run `cp -r skills/fastc/. crates/fastc/skill/`")
    size = (skill / "SKILL.md").stat().st_size
    if size > SKILL_MD_BUDGET:
        errors.append(f"SKILL.md is {size} bytes, over its {SKILL_MD_BUDGET}-byte budget: "
                      "move detail to references/")
    return errors


def run(cmd: list[str], cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=120)


def check_code(fastc: Path, md: Path, text: str, have_z3: bool,
               verbose: bool) -> tuple[list[str], int]:
    errors = []
    checked = 0
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    for m in FENCE_RE.finditer(text):
        lang, body = m.group(1), m.group(2)
        if lang not in ("fastc", "fc") or "❌" in body:
            continue
        line = text.count("\n", 0, m.start()) + 1
        where = f"{md.name}:{line}"
        expect = EXPECT_RE.search(text[: m.start()])
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            (work / "snippet.fc").write_text(body)
            r = run([str(fastc), "compile", "snippet.fc", "-o", "snippet.c"], work)
            if r.returncode != 0:
                errors.append(f"{where}: fastc compile failed:\n{r.stderr.strip()[:800]}")
                continue
            if cc:
                r = run([cc, f"-I{RUNTIME}", "snippet.c", "-o", "snippet"], work)
                if r.returncode != 0:
                    errors.append(f"{where}: C compile failed:\n{r.stderr.strip()[:800]}")
                    continue
            checked += 1
            if expect and have_z3:
                r = run([str(fastc), "prove", "snippet.fc"], work)
                got = "pass" if r.returncode == 0 else "disproved"
                if got != expect.group(1):
                    errors.append(f"{where}: expected `fastc prove` to {expect.group(1)}, "
                                  f"got {got}:\n{r.stdout.strip()}")
            if verbose:
                tag = f" (prove: {expect.group(1)})" if expect and have_z3 else ""
                print(f"  ok  {where}{tag}")
    return errors, checked


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--fastc", type=Path, default=DEFAULT_FASTC)
    ap.add_argument("--skill", type=Path, default=DEFAULT_SKILL)
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()

    skill_md = args.skill / "SKILL.md"
    if not skill_md.exists():
        print(f"error: {skill_md} not found", file=sys.stderr)
        return 1
    if not args.fastc.exists():
        print(f"error: {args.fastc} not found; run cargo build --release -p fastc",
              file=sys.stderr)
        return 1
    have_z3 = shutil.which("z3") is not None
    if not have_z3:
        print("note: z3 not on PATH; skipping expect-prove checks")
    tools = {name: shutil.which(name) for name in TOOLS}
    for name, exe in tools.items():
        if exe is None:
            print(f"note: {name} not on PATH; skipping {name} command checks")

    docs = [skill_md] + sorted((args.skill / "references").glob("*.md"))
    errors = check_frontmatter(args.skill, skill_md.read_text())
    blocks = 0
    for md in docs:
        text = md.read_text()
        errors += check_links(md, text)
        errors += check_commands(args.fastc, md, text, args.verbose)
        errors += check_shell(md, text, args.verbose)
        for name, exe in tools.items():
            if exe is not None:
                errors += check_tool(name, exe, md, text, args.verbose)
        errs, n = check_code(args.fastc, md, text, have_z3, args.verbose)
        errors += errs
        blocks += n
    errors += check_guide(args.fastc, args.skill, docs)

    if errors:
        print(f"{len(errors)} problem(s) in {args.skill}:")
        for e in errors:
            print(f"- {e}")
        return 1
    size = skill_md.stat().st_size
    print(f"skill ok: {len(docs)} file(s), {blocks} fastC block(s) compiled, "
          f"SKILL.md {size} bytes (budget {SKILL_MD_BUDGET})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
