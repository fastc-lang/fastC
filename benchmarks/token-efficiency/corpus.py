"""The static-study corpus: every examples/**/*.fc file plus the prelude."""

from __future__ import annotations

import re
from pathlib import Path

BASE = Path(__file__).resolve().parent
REPO = BASE.parent.parent
PRELUDE_RS = REPO / "crates" / "fastc" / "src" / "prelude.rs"


def prelude_source() -> str:
    """The fastC text of PRELUDE_SRC in prelude.rs."""
    text = PRELUDE_RS.read_text()
    m = re.search(r'pub const PRELUDE_SRC: &str = r#"(.*?)"#;', text, re.DOTALL)
    if not m:
        raise RuntimeError("PRELUDE_SRC not found in prelude.rs")
    return m.group(1)


def example_files() -> list[Path]:
    return sorted((REPO / "examples").rglob("*.fc"))


def corpus() -> list[tuple[str, str]]:
    """(name, source) for the prelude and every example."""
    items = [("<prelude>", prelude_source())]
    items += [(str(p.relative_to(REPO)), p.read_text()) for p in example_files()]
    return items
