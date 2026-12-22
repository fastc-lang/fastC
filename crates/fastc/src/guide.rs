//! The fastC agent skill, embedded in the compiler (since 1.6).
//!
//! `skills/fastc/` at the repository root is the skill coding agents
//! load. `crates/fastc/skill/` is an exact copy that is compiled into the
//! binary, so that
//!
//! - `fastc guide [topic]` prints a section of the skill without the
//!   agent having to find or load it, and
//! - `fastc new` installs the skill into the new project, where Claude
//!   Code (`.claude/skills/fastc/`) and agents following the Agent Skills
//!   layout (`.agents/skills/fastc/`) discover it.
//!
//! A topic is the text between `<!-- guide:NAME -->` and `<!-- /guide -->`
//! in any skill file, with the HTML comment lines removed. Because the
//! guide is cut out of the skill rather than written beside it, the two
//! cannot drift; `scripts/check_skill.py` checks the binary's output
//! against the files, and a test below checks the copy against the
//! repository's skill.

use std::path::Path;

/// Every file of the skill, as (path inside the skill directory, text).
/// `SKILL.md` comes first: topics are listed in file order.
pub const SKILL_FILES: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../skill/SKILL.md")),
    (
        "references/contracts.md",
        include_str!("../skill/references/contracts.md"),
    ),
    (
        "references/workflow.md",
        include_str!("../skill/references/workflow.md"),
    ),
    (
        "references/errors.md",
        include_str!("../skill/references/errors.md"),
    ),
    (
        "references/syntax.md",
        include_str!("../skill/references/syntax.md"),
    ),
    (
        "references/proof-loop.md",
        include_str!("../skill/references/proof-loop.md"),
    ),
    (
        "references/obligations-json.md",
        include_str!("../skill/references/obligations-json.md"),
    ),
    (
        "references/parallel-agents.md",
        include_str!("../skill/references/parallel-agents.md"),
    ),
    (
        "references/outcomes.md",
        include_str!("../skill/references/outcomes.md"),
    ),
];

/// The topic `fastc guide` prints with no argument.
pub const DEFAULT_TOPIC: &str = "overview";

const OPEN: &str = "<!-- guide:";
const CLOSE: &str = "<!-- /guide -->";

/// One guide topic: its name, the skill file it comes from and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    pub name: String,
    pub file: &'static str,
    pub text: String,
}

/// Every topic, in the order the skill files and their markers give.
pub fn topics() -> Vec<Topic> {
    let mut out = Vec::new();
    for (file, text) in SKILL_FILES {
        out.extend(topics_in(file, text));
    }
    out
}

/// The topics marked in one file. Exposed for tests; `topics()` is the
/// real list.
pub fn topics_in(file: &'static str, text: &str) -> Vec<Topic> {
    let mut out = Vec::new();
    let mut current: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(OPEN)
            && let Some(name) = rest.strip_suffix("-->")
        {
            current = Some((name.trim().to_string(), Vec::new()));
            continue;
        }
        if trimmed == CLOSE {
            if let Some((name, lines)) = current.take() {
                out.push(Topic {
                    name,
                    file,
                    text: render(&lines),
                });
            }
            continue;
        }
        if let Some((_, lines)) = current.as_mut()
            && !(trimmed.starts_with("<!--") && trimmed.ends_with("-->"))
        {
            lines.push(line);
        }
    }
    out
}

/// Join a topic's lines, without leading or trailing blank lines.
fn render(lines: &[&str]) -> String {
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(start, |i| i + 1);
    let mut s = lines[start..end].join("\n");
    s.push('\n');
    s
}

/// The text of one topic, if it exists.
pub fn topic(name: &str) -> Option<String> {
    topics()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.text)
}

/// The names of every topic, in order.
pub fn topic_names() -> Vec<String> {
    topics().into_iter().map(|t| t.name).collect()
}

/// Write the skill into `dir` (created if missing), one file per entry of
/// [`SKILL_FILES`]. Existing files are overwritten.
pub fn install_skill(dir: &Path) -> std::io::Result<()> {
    for (rel, text) in SKILL_FILES {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)?;
    }
    Ok(())
}

/// The one-line pointer printed after the first compile error of a run,
/// and the `hint` field of agent-facing JSON error reports.
pub const ERROR_HINT: &str = "new to fastC? `fastc guide` prints the rules and the loop on one page \
     (`fastc guide syntax`, `fastc guide errors`)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_documented_topic_exists() {
        let names = topic_names();
        for t in [
            "overview",
            "syntax",
            "loop",
            "stdlib",
            "caps",
            "contracts",
            "tests",
            "specs",
            "errors",
        ] {
            assert!(
                names.contains(&t.to_string()),
                "missing topic {t}: {names:?}"
            );
        }
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "duplicate topic in {names:?}");
    }

    #[test]
    fn topics_drop_comment_lines_and_markers() {
        let text = "intro\n<!-- guide:a -->\n\n## A\n<!-- expect-prove: pass -->\n```fastc\nx\n```\n\n<!-- /guide -->\nafter\n";
        let t = topics_in("x.md", text);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, "a");
        assert_eq!(t[0].text, "## A\n```fastc\nx\n```\n");
    }

    #[test]
    fn overview_is_short_and_points_at_verify() {
        let o = topic(DEFAULT_TOPIC).expect("overview");
        assert!(o.contains("fastc verify"));
        // The page an agent reads first: keep it to about 1,500 tokens.
        assert!(o.len() < 6000, "overview is {} bytes", o.len());
    }

    #[test]
    fn install_writes_every_file() {
        let dir = tempfile::tempdir().unwrap();
        install_skill(dir.path()).unwrap();
        for (rel, text) in SKILL_FILES {
            assert_eq!(
                &std::fs::read_to_string(dir.path().join(rel)).unwrap(),
                text
            );
        }
    }

    /// `crates/fastc/skill/` must be an exact copy of `skills/fastc/`.
    /// After editing the skill: `cp -r skills/fastc/. crates/fastc/skill/`.
    #[test]
    fn embedded_skill_matches_repository_skill() {
        let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/fastc");
        // Not present when building from a published crate.
        if !top.join("SKILL.md").exists() {
            return;
        }
        let mut on_disk = Vec::new();
        for entry in walk(&top) {
            let rel = entry
                .strip_prefix(&top)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            on_disk.push(rel);
        }
        on_disk.sort();
        let mut embedded: Vec<String> = SKILL_FILES.iter().map(|(r, _)| r.to_string()).collect();
        embedded.sort();
        assert_eq!(
            on_disk, embedded,
            "skills/fastc has files the compiler does not embed (or the reverse): update SKILL_FILES"
        );
        for (rel, text) in SKILL_FILES {
            let disk = std::fs::read_to_string(top.join(rel)).unwrap();
            assert_eq!(
                disk.replace("\r\n", "\n"),
                text.replace("\r\n", "\n"),
                "skills/fastc/{rel} and crates/fastc/skill/{rel} differ; \
                 run `cp -r skills/fastc/. crates/fastc/skill/`"
            );
        }
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }
}
