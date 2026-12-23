//! `fastc sbom`: a software bill of materials for a project (#86).
//!
//! The data comes from what fastC already pins: `fastc.toml` names the
//! dependencies, `fastc.lock` records each git dependency's resolved
//! commit and content hash (the SHA-256 of the fetched tree, see
//! [`crate::deps::hash_tree`]). Path (vendored) dependencies are hashed
//! the same way when the SBOM is generated. The compiler that builds the
//! project is recorded as the tool, and the C runtime header it embeds in
//! every build (`fastc_runtime.h`) as a component with its own hash.
//! When the project has approved specifications (`specs.lock`, #62), the
//! lock's SHA-256 is recorded too, so the SBOM pins which version of the
//! specs the build was checked against. Since 1.6 (RFC 0026) every data
//! file the program embeds (`[embed]` in `fastc.toml`) is a `data`
//! component (SPDX: a `FILE` package) with its SHA-256 and size, and
//! whether `fastc.lock` records that hash.
//!
//! Two formats:
//!
//! - CycloneDX 1.5 JSON ([`Bom::cyclonedx`]), validated against the official
//!   schema in `tests/sbom_caps.rs`;
//! - SPDX 2.3 JSON ([`Bom::spdx`]), validated against the SPDX 2.3 schema.
//!
//! The output is deterministic: no random serial number, and the
//! timestamp comes from `SOURCE_DATE_EPOCH` when it is set (as in
//! reproducible builds), else the current time.

use std::path::Path;

/// One dependency as it goes into the SBOM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub version: String,
    /// `git` or `path`.
    pub kind: &'static str,
    /// Git URL, or the path as written in `fastc.toml`.
    pub location: String,
    /// Resolved commit (git dependencies that have been fetched).
    pub commit: Option<String>,
    /// The package's directory inside the repository, for a git
    /// dependency with a `subdir`. Recorded as the purl's subpath and in
    /// the SPDX download location (`git+<url>@<commit>#<subdir>`).
    pub subdir: Option<String>,
    /// Content-tree SHA-256 (lowercase hex). `None` for a git dependency
    /// that `fastc lock` has not pinned yet.
    pub sha256: Option<String>,
}

/// Everything the SBOM describes.
#[derive(Debug, Clone)]
pub struct Bom {
    pub name: String,
    pub version: String,
    pub library: bool,
    pub components: Vec<Component>,
    /// Compiler version (`fastc --version`).
    pub compiler: String,
    /// SHA-256 of the embedded C runtime header.
    pub runtime_sha256: String,
    /// SHA-256 of `specs.lock` (line endings normalized to LF), when the
    /// project has one.
    pub specs_lock_sha256: Option<String>,
    /// Verified chain head from the default build directory, if present.
    pub provenance_sha256: Option<String>,
    /// Escape-hatch counts (#183) of the project and of each dependency
    /// whose source is present, by package name: see
    /// [`crate::caps_report::trust_counts`].
    pub assumptions: std::collections::BTreeMap<String, std::collections::BTreeMap<String, usize>>,
    /// Embedded data files (RFC 0026), with their current hashes, sorted
    /// by name, and whether `fastc.lock` records each hash.
    pub data: Vec<(crate::deps::LockedEmbed, bool)>,
    /// Seconds since the epoch.
    pub timestamp: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// `SOURCE_DATE_EPOCH` if set, else now.
fn timestamp() -> u64 {
    std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
}

/// RFC 3339 UTC time for `secs` since the epoch.
pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Collect the SBOM data for the project whose manifest is at
/// `root/fastc.toml`. Reads `fastc.lock` when present; hashes path
/// dependencies. Needs no network.
pub fn collect(root: &Path) -> Result<Bom, String> {
    let manifest =
        crate::deps::Manifest::load(&root.join("fastc.toml")).map_err(|e| e.to_string())?;
    let lock_path = root.join("fastc.lock");
    let lock = if lock_path.exists() {
        crate::deps::Lockfile::load(&lock_path).map_err(|e| e.to_string())?
    } else {
        crate::deps::Lockfile::new()
    };
    let mut names: Vec<&String> = manifest.dependencies.keys().collect();
    names.sort();
    let mut components = Vec::new();
    for name in names {
        let locked = lock.get_package(name);
        let c = match &manifest.dependencies[name] {
            crate::deps::Dependency::Git {
                git,
                sha256,
                subdir,
                ..
            } => Component {
                name: name.clone(),
                version: locked
                    .map(|p| p.version.clone())
                    .unwrap_or_else(|| "0.0.0".to_string()),
                kind: "git",
                location: git.clone(),
                commit: locked.and_then(|p| p.resolved.clone()),
                subdir: subdir
                    .as_deref()
                    .map(|s| s.trim_end_matches('/').to_string()),
                sha256: sha256
                    .clone()
                    .or_else(|| locked.and_then(|p| p.sha256.clone()))
                    .map(|s| s.trim().to_ascii_lowercase()),
            },
            crate::deps::Dependency::Path { path } => {
                let dir = root.join(path);
                let sha = crate::deps::hash_tree(&dir)
                    .map_err(|e| format!("dependency '{}' ({}): {}", name, path, e))?;
                let version = crate::deps::Manifest::load(&dir.join("fastc.toml"))
                    .map(|m| m.package.version)
                    .unwrap_or_else(|_| "0.0.0".to_string());
                Component {
                    name: name.clone(),
                    version,
                    kind: "path",
                    location: path.replace('\\', "/"),
                    commit: None,
                    subdir: None,
                    sha256: Some(sha),
                }
            }
        };
        components.push(c);
    }
    // #183: the escape hatches of every package whose source is here.
    let mut assumptions = std::collections::BTreeMap::new();
    assumptions.insert(
        manifest.package.name.clone(),
        crate::caps_report::trust_counts(root)?,
    );
    let fetched: Vec<(String, std::path::PathBuf)> = crate::BuildContext::new(root)
        .map(|c| c.dependency_dirs())
        .unwrap_or_default();
    for (name, dir) in fetched {
        if let Ok(c) = crate::caps_report::trust_counts(&dir) {
            assumptions.insert(name, c);
        }
    }
    let data = crate::embed::load_all(root, &manifest)?
        .into_iter()
        .map(|e| {
            let locked = lock
                .get_embed(&e.name)
                .is_some_and(|l| l.sha256.eq_ignore_ascii_case(&e.sha256));
            (e, locked)
        })
        .collect();
    Ok(Bom {
        assumptions,
        data,
        name: manifest.package.name.clone(),
        version: manifest.package.version.clone(),
        library: manifest.package.project_type == crate::deps::ProjectType::Library,
        components,
        compiler: crate::VERSION.to_string(),
        runtime_sha256: hex(&crate::db::sha256(crate::runtime::HEADER.as_bytes())),
        provenance_sha256: crate::provenance::head(
            &root.join("build").join(crate::provenance::FILE),
        )?,
        specs_lock_sha256: std::fs::read_to_string(root.join("specs.lock"))
            .ok()
            .map(|s| hex(&crate::db::sha256(s.replace("\r\n", "\n").as_bytes()))),
        timestamp: timestamp(),
    })
}

/// Percent-encode a purl qualifier value.
fn purl_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b".-_~:/@+".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Package URL for a component. Git dependencies point at their
/// repository and commit, plus the purl subpath (`#packages/json`) for a
/// package in a subdirectory; path dependencies have no upstream.
fn purl(c: &Component) -> String {
    let base = format!(
        "pkg:generic/{}@{}",
        purl_encode(&c.name),
        purl_encode(&c.version)
    );
    let url = match (c.kind, &c.commit) {
        ("git", Some(commit)) => format!(
            "{}?vcs_url={}",
            base,
            purl_encode(&format!("git+{}@{}", c.location, commit))
        ),
        ("git", None) => format!(
            "{}?vcs_url={}",
            base,
            purl_encode(&format!("git+{}", c.location))
        ),
        _ => return base,
    };
    match &c.subdir {
        Some(sub) => format!(
            "{}#{}",
            url,
            sub.split('/')
                .map(purl_encode)
                .collect::<Vec<_>>()
                .join("/")
        ),
        None => url,
    }
}

fn root_ref(b: &Bom) -> String {
    format!(
        "pkg:generic/{}@{}",
        purl_encode(&b.name),
        purl_encode(&b.version)
    )
}

const RUNTIME_REF: &str = "fastc-runtime";

/// The `bom-ref` of an embedded data file.
fn data_ref(name: &str) -> String {
    format!("fastc-embed-{}", name)
}

impl Bom {
    /// Git dependencies without a recorded sha256.
    pub fn unpinned(&self) -> Vec<&str> {
        self.components
            .iter()
            .filter(|c| c.sha256.is_none())
            .map(|c| c.name.as_str())
            .collect()
    }

    /// CycloneDX 1.5 JSON.
    pub fn cyclonedx(&self) -> String {
        let mut components: Vec<serde_json::Value> = self
            .components
            .iter()
            .map(|c| {
                let mut v = serde_json::json!({
                    "type": "library",
                    "bom-ref": purl(c),
                    "name": c.name,
                    "version": c.version,
                    "purl": purl(c),
                });
                if let Some(h) = &c.sha256 {
                    v["hashes"] = serde_json::json!([{"alg": "SHA-256", "content": h}]);
                }
                let mut props = vec![
                    serde_json::json!({"name": "fastc:source", "value": c.kind}),
                    serde_json::json!({"name": "fastc:pinned", "value": c.sha256.is_some().to_string()}),
                ];
                if c.sha256.is_some() {
                    props.push(serde_json::json!({
                        "name": "fastc:sha256-of",
                        "value": "content tree, excluding .git/ (as fastc lock records it)"
                    }));
                }
                for (k, n) in self.assumptions.get(&c.name).into_iter().flatten() {
                    props.push(serde_json::json!({
                        "name": format!("fastc:assumptions:{}", k),
                        "value": n.to_string(),
                    }));
                }
                if c.kind == "path" {
                    props.push(serde_json::json!({"name": "fastc:path", "value": c.location}));
                } else {
                    v["externalReferences"] =
                        serde_json::json!([{"type": "vcs", "url": c.location}]);
                    if let Some(commit) = &c.commit {
                        props.push(serde_json::json!({"name": "fastc:commit", "value": commit}));
                    }
                    if let Some(sub) = &c.subdir {
                        props.push(serde_json::json!({"name": "fastc:subdir", "value": sub}));
                    }
                }
                v["properties"] = serde_json::Value::Array(props);
                v
            })
            .collect();
        components.push(serde_json::json!({
            "type": "library",
            "bom-ref": RUNTIME_REF,
            "name": "fastc_runtime.h",
            "version": self.compiler,
            "description": "C runtime header embedded by the fastC compiler in every build",
            "hashes": [{"alg": "SHA-256", "content": self.runtime_sha256}],
        }));
        for (e, locked) in &self.data {
            components.push(serde_json::json!({
                "type": "data",
                "bom-ref": data_ref(&e.name),
                "name": e.path,
                "description": format!("embedded data `{}` (fastc.toml [embed])", e.name),
                "hashes": [{"alg": "SHA-256", "content": e.sha256}],
                "properties": [
                    {"name": "fastc:embed", "value": e.name},
                    {"name": "fastc:size", "value": e.size.to_string()},
                    {"name": "fastc:locked", "value": locked.to_string()},
                ],
            }));
        }
        let mut depends: Vec<String> = self.components.iter().map(purl).collect();
        depends.push(RUNTIME_REF.to_string());
        depends.extend(self.data.iter().map(|(e, _)| data_ref(&e.name)));
        let mut properties =
            vec![serde_json::json!({"name": "fastc:compiler-version", "value": self.compiler})];
        if let Some(h) = &self.provenance_sha256 {
            properties.push(serde_json::json!({"name": "fastc:provenance-sha256", "value": h}));
        }
        if let Some(h) = &self.specs_lock_sha256 {
            properties.push(serde_json::json!({"name": "fastc:specs-lock-sha256", "value": h}));
        }
        for (k, n) in self.assumptions.get(&self.name).into_iter().flatten() {
            properties.push(serde_json::json!({
                "name": format!("fastc:assumptions:{}", k),
                "value": n.to_string(),
            }));
        }
        let mut dependencies = vec![serde_json::json!({
            "ref": root_ref(self),
            "dependsOn": depends,
        })];
        for c in &self.components {
            dependencies.push(serde_json::json!({"ref": purl(c)}));
        }
        dependencies.push(serde_json::json!({"ref": RUNTIME_REF}));
        for (e, _) in &self.data {
            dependencies.push(serde_json::json!({"ref": data_ref(&e.name)}));
        }
        let doc = serde_json::json!({
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "version": 1,
            "metadata": {
                "timestamp": rfc3339(self.timestamp),
                "tools": {
                    "components": [{
                        "type": "application",
                        "author": "fastC",
                        "name": "fastc",
                        "version": self.compiler,
                        "externalReferences": [
                            {"type": "vcs", "url": "https://github.com/fastc-lang/fastC"}
                        ],
                    }]
                },
                "component": {
                    "type": if self.library { "library" } else { "application" },
                    "bom-ref": root_ref(self),
                    "name": self.name,
                    "version": self.version,
                },
                "properties": properties,
            },
            "components": components,
            "dependencies": dependencies,
        });
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        s.push('\n');
        s
    }

    /// SPDX 2.3 JSON.
    pub fn spdx(&self) -> String {
        let id = |name: &str| -> String {
            let clean: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                        c
                    } else {
                        '-'
                    }
                })
                .collect();
            format!("SPDXRef-Package-{}", clean)
        };
        let root_id = format!("{}-root", id(&self.name));
        let mut root = serde_json::json!({
            "name": self.name,
            "SPDXID": root_id,
            "versionInfo": self.version,
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": false,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": "NOASSERTION",
            "copyrightText": "NOASSERTION",
            "primaryPackagePurpose": if self.library { "LIBRARY" } else { "APPLICATION" },
        });
        let counts = |name: &str| -> Option<String> {
            let c = self.assumptions.get(name)?;
            Some(format!(
                "fastC assumptions (#183): {}.",
                c.iter()
                    .map(|(k, n)| format!("{} {}", n, k.replace('_', " ")))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        };
        let mut comment: Vec<String> = Vec::new();
        if let Some(h) = &self.provenance_sha256 {
            comment.push(format!("fastc:provenance-sha256={h}"));
        }
        if let Some(h) = &self.specs_lock_sha256 {
            comment.push(format!(
                "Approved specifications: specs.lock SHA-256 {} (LF line endings).",
                h
            ));
        }
        comment.extend(counts(&self.name));
        if !comment.is_empty() {
            root["comment"] = serde_json::json!(comment.join(" "));
        }
        let mut packages = vec![root];
        let mut relationships = vec![serde_json::json!({
            "spdxElementId": "SPDXRef-DOCUMENT",
            "relationshipType": "DESCRIBES",
            "relatedSpdxElement": root_id,
        })];
        for c in &self.components {
            let sub = c
                .subdir
                .as_ref()
                .map(|s| format!("#{}", s))
                .unwrap_or_default();
            let download = match (c.kind, &c.commit) {
                ("git", Some(commit)) => format!("git+{}@{}{}", c.location, commit, sub),
                ("git", None) => format!("git+{}{}", c.location, sub),
                _ => "NOASSERTION".to_string(),
            };
            let mut p = serde_json::json!({
                "name": c.name,
                "SPDXID": id(&c.name),
                "versionInfo": c.version,
                "downloadLocation": download,
                "filesAnalyzed": false,
                "licenseConcluded": "NOASSERTION",
                "licenseDeclared": "NOASSERTION",
                "copyrightText": "NOASSERTION",
                "primaryPackagePurpose": "LIBRARY",
                "externalRefs": [{
                    "referenceCategory": "PACKAGE-MANAGER",
                    "referenceType": "purl",
                    "referenceLocator": purl(c),
                }],
            });
            let pin = if let Some(h) = &c.sha256 {
                p["checksums"] = serde_json::json!([{"algorithm": "SHA256", "checksumValue": h}]);
                "SHA256 is the fastc content-tree hash recorded by `fastc lock` (excluding .git/)."
            } else {
                "Not pinned: no sha256 in fastc.lock."
            };
            p["comment"] = serde_json::json!(match counts(&c.name) {
                Some(a) => format!("{} {}", pin, a),
                None => pin.to_string(),
            });
            if c.kind == "path" {
                p["sourceInfo"] = serde_json::json!(format!("vendored at {}", c.location));
            }
            packages.push(p);
            relationships.push(serde_json::json!({
                "spdxElementId": root_id,
                "relationshipType": "DEPENDS_ON",
                "relatedSpdxElement": id(&c.name),
            }));
        }
        packages.push(serde_json::json!({
            "name": "fastc_runtime.h",
            "SPDXID": "SPDXRef-fastc-runtime",
            "versionInfo": self.compiler,
            "supplier": "Organization: fastC",
            "downloadLocation": "https://github.com/fastc-lang/fastC",
            "filesAnalyzed": false,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": "NOASSERTION",
            "copyrightText": "NOASSERTION",
            "checksums": [{"algorithm": "SHA256", "checksumValue": self.runtime_sha256}],
            "comment": "C runtime header embedded by the fastC compiler in every build.",
        }));
        relationships.push(serde_json::json!({
            "spdxElementId": root_id,
            "relationshipType": "DEPENDS_ON",
            "relatedSpdxElement": "SPDXRef-fastc-runtime",
        }));
        for (e, locked) in &self.data {
            let data_id = id(&format!("data-{}", e.name)).replace("Package", "Data");
            packages.push(serde_json::json!({
                "name": e.path,
                "SPDXID": data_id,
                "downloadLocation": "NOASSERTION",
                "filesAnalyzed": false,
                "licenseConcluded": "NOASSERTION",
                "licenseDeclared": "NOASSERTION",
                "copyrightText": "NOASSERTION",
                "primaryPackagePurpose": "FILE",
                "checksums": [{"algorithm": "SHA256", "checksumValue": e.sha256}],
                "comment": format!(
                    "Embedded data `{}` (fastc.toml [embed]), {} bytes, included in the build \
                     at compile time; {}.",
                    e.name,
                    e.size,
                    if *locked {
                        "fastc.lock records this hash"
                    } else {
                        "fastc.lock does not record this hash yet"
                    }
                ),
            }));
            relationships.push(serde_json::json!({
                "spdxElementId": root_id,
                "relationshipType": "CONTAINS",
                "relatedSpdxElement": data_id,
            }));
        }
        // A stable namespace: the same inputs give the same document.
        let body = serde_json::json!([packages, relationships]).to_string();
        let digest = hex(&crate::db::sha256(body.as_bytes()));
        let doc = serde_json::json!({
            "spdxVersion": "SPDX-2.3",
            "dataLicense": "CC0-1.0",
            "SPDXID": "SPDXRef-DOCUMENT",
            "name": format!("{}-{}", self.name, self.version),
            "documentNamespace": format!(
                "https://fastc-lang.com/spdx/{}-{}-{}",
                purl_encode(&self.name),
                purl_encode(&self.version),
                &digest[..16]
            ),
            "creationInfo": {
                "created": rfc3339(self.timestamp),
                "creators": [format!("Tool: fastc-{}", self.compiler)],
            },
            "packages": packages,
            "relationships": relationships,
        });
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        s.push('\n');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_known_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_761_599), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn purl_for_git_dependency_carries_the_commit() {
        let c = Component {
            name: "json".into(),
            version: "0.2.0".into(),
            kind: "git",
            location: "https://github.com/acme/json".into(),
            commit: Some("abc123".into()),
            subdir: None,
            sha256: None,
        };
        assert_eq!(
            purl(&c),
            "pkg:generic/json@0.2.0?vcs_url=git+https://github.com/acme/json@abc123"
        );
    }

    #[test]
    fn purl_for_a_package_in_a_subdirectory_carries_the_subpath() {
        let c = Component {
            name: "fastc-core-json".into(),
            version: "0.2.0".into(),
            kind: "git",
            location: "https://github.com/fastc-lang/fastc-core".into(),
            commit: Some("abc123".into()),
            subdir: Some("packages/json".into()),
            sha256: None,
        };
        assert_eq!(
            purl(&c),
            "pkg:generic/fastc-core-json@0.2.0?vcs_url=git+https://github.com/fastc-lang/fastc-core@abc123#packages/json"
        );
    }
}
