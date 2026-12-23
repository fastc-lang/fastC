//! Discovery only. Builds and lock resolution never read this snapshot.
use miette::{IntoDiagnostic, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    schema: u32,
    sequence: u64,
    package: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    name: String,
    package: String,
    version: String,
    pub url: String,
    pub subdir: Option<String>,
    pub rev: String,
    sha256: String,
    fastc: String,
    tier: String,
    status: String,
    summary: String,
    caps: Vec<String>,
    extern_count: usize,
    unsafe_sites: usize,
    audit: Option<Audit>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Audit {
    date: String,
    record: String,
}

fn digest(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Index {
    pub fn load(source: Option<&str>) -> Result<Self> {
        let local;
        let text = if let Some(source) = source {
            let url = url::Url::parse(source).into_diagnostic()?;
            let Ok(path) = url.to_file_path() else {
                bail!("--index requires an absolute file:/// URL");
            };
            local = std::fs::read_to_string(path).into_diagnostic()?;
            &local
        } else {
            include_str!("../index/packages.toml")
        };
        let mut index: Self = toml::from_str(text).into_diagnostic()?;
        if index.schema != 1 || index.sequence == 0 || index.package.is_empty() {
            bail!("invalid or unsupported package index");
        }
        index.package.sort_by(|a, b| a.name.cmp(&b.name));
        let mut previous = "";
        for p in &index.package {
            let url = url::Url::parse(&p.url).into_diagnostic()?;
            if p.name == previous
                || !p
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
                || p.name.starts_with('-')
                || p.package.trim().is_empty()
                || p.summary.trim().is_empty()
                || !digest(&p.rev, 40)
                || !digest(&p.sha256, 64)
                || !(url.scheme() == "https" && url.has_host()
                    || (source.is_some() && url.scheme() == "file" && url.to_file_path().is_ok()))
                || p.url.contains(['#', '"', '\\'])
                || p.url.chars().any(char::is_control)
                || !matches!(p.tier.as_str(), "core" | "incubator" | "community")
                || !matches!(p.status.as_str(), "preview" | "active" | "inactive")
                || p.audit
                    .as_ref()
                    .is_some_and(|a| a.date.is_empty() || a.record.is_empty())
                || p.caps.windows(2).any(|w| w[0] >= w[1])
                || p.caps.iter().any(|c| !c.starts_with("Cap") || c.len() == 3)
            {
                bail!("invalid or duplicate index entry '{}'", p.name);
            }
            semver::Version::parse(&p.version).into_diagnostic()?;
            semver::VersionReq::parse(&p.fastc).into_diagnostic()?;
            if let Some(dir) = &p.subdir {
                fastc::deps::validate_subdir(dir).map_err(|e| miette::miette!("{e}"))?;
            }
            previous = &p.name;
        }
        Ok(index)
    }

    pub fn resolve(mut self, name: &str) -> Result<Entry> {
        if let Some(i) = self.package.iter().position(|p| p.name == name) {
            let p = self.package.swap_remove(i);
            if p.status == "inactive" {
                bail!("package '{name}' is inactive");
            }
            return Ok(p);
        }
        self.package
            .sort_by_cached_key(|p| strsim::levenshtein(name, &p.name));
        let suggestions = self
            .package
            .iter()
            .take(3)
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        bail!(
            "unknown package '{name}'. Did you mean {}?",
            suggestions.join(", ")
        );
    }

    pub fn search(mut self, query: &str, caps: Option<&str>, json: bool) -> Result<()> {
        let query = query.to_lowercase();
        self.package.retain(|p| {
            (p.name.contains(&query) || p.summary.to_lowercase().contains(&query))
                && match caps {
                    None => true,
                    Some("none") => p.caps.is_empty(),
                    Some(cap) => p.caps.iter().any(|c| c == cap),
                }
        });
        if json {
            println!("{}", serde_json::to_string(&self).into_diagnostic()?);
        } else {
            for p in self.package {
                println!(
                    "{} {} [{}] {}\n  caps: {}  rev: {}",
                    p.name,
                    p.version,
                    p.review(),
                    p.summary,
                    super::format_capabilities(&p.caps),
                    p.rev
                );
            }
        }
        Ok(())
    }
}

impl Entry {
    fn review(&self) -> String {
        let audit = self.audit.as_ref().map_or("unaudited", |a| a.date.as_str());
        format!(
            "{}, {}, audit: {}, externs: {}, unsafe sites: {}",
            self.tier, self.status, audit, self.extern_count, self.unsafe_sites
        )
    }

    pub fn verify(
        &self,
        root: &std::path::Path,
        manifest: &fastc::deps::Manifest,
        sha: &str,
        caps: &[String],
    ) -> Result<()> {
        let pkg = &manifest.package;
        if pkg.name != self.package
            || pkg.version != self.version
            || pkg.fastc.as_deref().unwrap_or("*") != self.fastc
        {
            bail!("package metadata differs from index for {}", self.name);
        }
        if sha != self.sha256 {
            bail!("sha256 mismatch for indexed package {}", self.name);
        }
        // The URL scan covers examples and tests too. Caps is the bundle
        // minted by main, not a separate capability.
        let scanned = caps.iter().filter(|c| *c != "Caps");
        let source = std::fs::read_to_string(root.join("src/lib.fc")).into_diagnostic()?;
        let mut api = fastc::parse(&source, "src/lib.fc")?;
        let trust = fastc::trust_surface::TrustSurface::from_file(&api);
        let unsafe_sites: usize = trust
            .functions
            .values()
            .map(|f| f.unsafe_blocks + usize::from(f.is_unsafe))
            .sum();
        if trust.externs.len() != self.extern_count || unsafe_sites != self.unsafe_sites {
            bail!(
                "trust surface mismatch for {}: found {} externs and {unsafe_sites} unsafe sites",
                self.name,
                trust.externs.len()
            );
        }
        api.items
            .retain(|item| matches!(item, fastc::ast::Item::Fn(f) if f.is_pub));
        let public = fastc::caps_summary::CapsSummary::from_file(&api).capabilities_seen();
        if public != self.caps || !scanned.eq(&self.caps) {
            bail!(
                "capability mismatch for {}: index {:?}, public {public:?}, scan {:?}",
                self.name,
                self.caps,
                caps
            );
        }
        eprintln!("  index:   {} ({})", self.name, self.review());
        Ok(())
    }
}
