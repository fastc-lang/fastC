//! `fastc caps`: a per-package capability report and a baseline check
//! for CI (#86).
//!
//! `caps.json` ([`crate::caps_summary`]) answers "what can this program
//! do?" for one compilation unit. A project audit needs the same answer
//! per package, so a reviewer can see that the JSON parser it depends on
//! takes no capabilities while the HTTP client takes `CapNetConnect`, and
//! CI can fail when a change grants a package something it did not have.
//!
//! Every `.fc` file of the project's `src/` and of each dependency is
//! parsed (not type-checked), and every function, module function and
//! impl method that takes a capability parameter is listed, together
//! with the package's `extern` (FFI) functions: FFI code runs outside the
//! capability system, so a new extern declaration is reported like a new
//! capability, under the pseudo-capability [`FFI`].
//!
//! ## Report
//!
//! ```json
//! {
//!   "schema": "fastc.caps.report.v1",
//!   "packages": [
//!     {
//!       "name": "app",
//!       "root": true,
//!       "capabilities": {"CapNetConnect": 1},
//!       "functions": [{"name": "main", "public": false, "caps": ["CapNetConnect"]}],
//!       "ffi": []
//!     }
//!   ]
//! }
//! ```
//!
//! Packages are sorted root first, then by name; functions by name. The
//! report holds no paths or timestamps, so it diffs cleanly and can be
//! committed as a baseline.
//!
//! ## Baseline check
//!
//! [`compare`] lists the grants in a new report that a baseline lacks: a
//! capability (or [`FFI`]) that a package did not use before, and (since
//! 1.4, #178) every extern function that is new, even in a package that
//! already declared others: each foreign function is its own grant of
//! authority. With `per_function`, a capability reaching a function that
//! did not take it before also counts. Removed grants are reported, but
//! never fail.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::ast::{FnDecl, Item};
use crate::caps_summary::cap_name_in;

/// Schema tag of the report.
pub const SCHEMA: &str = "fastc.caps.report.v1";

/// Pseudo-capability for `extern` (FFI) functions declared by a package.
pub const FFI: &str = "FFI";

/// Pseudo-capability for a function that uses `peer::assume_valid`
/// (RFC 0025).
pub const ASSUME_VALID: &str = "assume_valid";

/// One function that takes capabilities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FnCaps {
    pub name: String,
    pub public: bool,
    pub caps: Vec<String>,
}

/// One package's capability surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageCaps {
    pub name: String,
    pub root: bool,
    /// Functions that take at least one capability, sorted by name.
    pub functions: Vec<FnCaps>,
    /// `extern` function names, sorted.
    pub ffi: Vec<String>,
    /// Its untrusted-data surface (RFC 0025).
    pub untrusted: UntrustedSurface,
}

/// Where peer data enters a package and what checks it (RFC 0025), so a
/// reviewer sees the whole surface at once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UntrustedSurface {
    /// Every `@validator`, as `name(params) -> ret`, sorted.
    pub validators: Vec<String>,
    /// `(function, source)`, sorted: a parameter of untrusted type
    /// (`param m: untrusted(u32)`), a prelude reader
    /// (`net::recv_untrusted`) or an extern function returning
    /// untrusted data that the function calls.
    pub inputs: Vec<(String, String)>,
    /// `(function, calls)`: uses of the escape hatch `peer::assume_valid`.
    pub assumed_valid: Vec<(String, usize)>,
}

impl UntrustedSurface {
    fn is_empty(&self) -> bool {
        self.validators.is_empty() && self.inputs.is_empty() && self.assumed_valid.is_empty()
    }

    /// Add what the parsed `items` (a file whose module prefix is
    /// `prefix`) hold.
    fn collect(&mut self, file: &crate::ast::File, prefix: &str) {
        let q = |name: &str| {
            if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{}::{}", prefix, name)
            }
        };
        for v in crate::untrusted::validators(&file.items, usize::MAX) {
            let mut v = v;
            v.name = q(&v.name);
            self.validators.push(v.signature());
        }
        fn params(items: &[Item], path: &mut Vec<String>, out: &mut Vec<(String, String)>) {
            for item in items {
                match item {
                    Item::Fn(f) => {
                        let name = if path.is_empty() {
                            f.name.clone()
                        } else {
                            format!("{}::{}", path.join("::"), f.name)
                        };
                        for p in &f.params {
                            if crate::untrusted::contains(&p.ty)
                                && !crate::untrusted::is_validator(f)
                            {
                                out.push((name.clone(), format!("param {}: {}", p.name, p.ty)));
                            }
                        }
                    }
                    Item::Mod(m) => {
                        if let Some(body) = &m.body {
                            path.push(m.name.clone());
                            params(body, path, out);
                            path.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        params(&file.items, &mut Vec::new(), &mut found);
        self.inputs
            .extend(found.into_iter().map(|(f, s)| (q(&f), s)));
        let trust = crate::trust_surface::TrustSurface::from_file(file);
        for (name, t) in &trust.functions {
            for s in &t.untrusted_sources {
                self.inputs.push((q(name), format!("calls {}", s)));
            }
            if t.assumed_valid > 0 {
                self.assumed_valid.push((q(name), t.assumed_valid));
            }
        }
    }

    fn finish(&mut self) {
        self.validators.sort();
        self.validators.dedup();
        self.inputs.sort();
        self.inputs.dedup();
        self.assumed_valid.sort();
        self.assumed_valid.dedup();
    }
}

impl PackageCaps {
    /// Capability name to the number of functions taking it.
    pub fn capabilities(&self) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for f in &self.functions {
            for c in &f.caps {
                *m.entry(c.clone()).or_insert(0) += 1;
            }
        }
        m
    }

    /// The capabilities of the package, plus [`FFI`] if it declares
    /// extern functions.
    fn grants(&self) -> BTreeSet<String> {
        let mut s: BTreeSet<String> = self.capabilities().into_keys().collect();
        if !self.ffi.is_empty() {
            s.insert(FFI.to_string());
        }
        s
    }
}

/// The whole report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapsReport {
    pub packages: Vec<PackageCaps>,
}

fn collect_fc(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let path = e?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(name, "build" | ".fastc" | "target" | ".git") {
                continue;
            }
            collect_fc(&path, out)?;
        } else if name.ends_with(".fc") {
            out.push(path);
        }
    }
    Ok(())
}

fn walk(items: &[Item], prefix: &str, pkg: &mut PackageCaps) {
    let q = |name: &str| {
        if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}::{}", prefix, name)
        }
    };
    let add = |f: &FnDecl, name: String, public: bool, pkg: &mut PackageCaps| {
        let mut caps: Vec<String> = Vec::new();
        for p in &f.params {
            if let Some(c) = cap_name_in(&p.ty)
                && !caps.contains(&c)
            {
                caps.push(c);
            }
        }
        if !caps.is_empty() {
            caps.sort();
            pkg.functions.push(FnCaps { name, public, caps });
        }
    };
    for item in items {
        match item {
            Item::Fn(f) => add(f, q(&f.name), f.is_pub, pkg),
            Item::Impl(b) => {
                for m in &b.methods {
                    add(m, q(&format!("{}::{}", b.target, m.name)), m.is_pub, pkg);
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    walk(body, &q(&m.name), pkg);
                }
            }
            Item::Extern(e) => {
                for it in &e.items {
                    if let crate::ast::ExternItem::Fn(p) = it {
                        pkg.ffi.push(q(&p.name));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Module prefix for a source file: its path below `src/` without the
/// extension, `::`-separated; `main.fc` and `lib.fc` at the top are the
/// package root.
fn module_prefix(src: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(src).unwrap_or(file).with_extension("");
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.len() == 1 && (parts[0] == "main" || parts[0] == "lib") {
        String::new()
    } else {
        parts.join("::")
    }
}

/// Scan one package directory (its `src/`, or the directory itself when
/// there is no `src/`).
pub fn scan_package(name: &str, root: bool, dir: &Path) -> Result<PackageCaps, String> {
    let src = if dir.join("src").is_dir() {
        dir.join("src")
    } else {
        dir.to_path_buf()
    };
    let mut files = Vec::new();
    collect_fc(&src, &mut files).map_err(|e| format!("reading {}: {}", src.display(), e))?;
    files.sort();
    let mut pkg = PackageCaps {
        name: name.to_string(),
        root,
        ..Default::default()
    };
    for f in &files {
        let source =
            std::fs::read_to_string(f).map_err(|e| format!("reading {}: {}", f.display(), e))?;
        let filename = f.display().to_string();
        let ast = crate::parse(&source, &filename).map_err(|e| format!("{}: {}", filename, e))?;
        let prefix = module_prefix(&src, f);
        walk(&ast.items, &prefix, &mut pkg);
        pkg.untrusted.collect(&ast, &prefix);
    }
    pkg.untrusted.finish();
    pkg.functions.sort();
    pkg.functions.dedup();
    pkg.ffi.sort();
    pkg.ffi.dedup();
    Ok(pkg)
}

/// The escape-hatch counts of one package directory (its `src/`, or the
/// directory itself), from the source alone (#183): `extern_functions`
/// declared, `unsafe_blocks` and `unsafe_fns`. `fastc sbom` records
/// them; the full ledger, which needs the proofs, is `fastc assumptions`.
pub fn trust_counts(dir: &Path) -> Result<BTreeMap<String, usize>, String> {
    let src = if dir.join("src").is_dir() {
        dir.join("src")
    } else {
        dir.to_path_buf()
    };
    let mut files = Vec::new();
    collect_fc(&src, &mut files).map_err(|e| format!("reading {}: {}", src.display(), e))?;
    files.sort();
    let (mut externs, mut blocks, mut fns) = (0, 0, 0);
    for f in &files {
        let source =
            std::fs::read_to_string(f).map_err(|e| format!("reading {}: {}", f.display(), e))?;
        let filename = f.display().to_string();
        let ast = crate::parse(&source, &filename).map_err(|e| format!("{}: {}", filename, e))?;
        let t = crate::trust_surface::TrustSurface::from_file(&ast);
        externs += t.externs.len();
        for ft in t.functions.values() {
            blocks += ft.unsafe_blocks;
            fns += usize::from(ft.is_unsafe);
        }
    }
    Ok([
        ("extern_functions".to_string(), externs),
        ("unsafe_blocks".to_string(), blocks),
        ("unsafe_fns".to_string(), fns),
    ]
    .into_iter()
    .collect())
}

/// Report for a single source file (outside a project).
pub fn for_file(path: &Path) -> Result<CapsReport, String> {
    let source =
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {}", path.display(), e))?;
    let filename = path.display().to_string();
    let ast = crate::parse(&source, &filename).map_err(|e| format!("{}: {}", filename, e))?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "main".to_string());
    let mut pkg = PackageCaps {
        name,
        root: true,
        ..Default::default()
    };
    walk(&ast.items, "", &mut pkg);
    pkg.untrusted.collect(&ast, "");
    pkg.untrusted.finish();
    pkg.functions.sort();
    pkg.ffi.sort();
    Ok(CapsReport {
        packages: vec![pkg],
    })
}

/// Report for the project of `ctx` and every fetched dependency. A
/// dependency that has not been fetched is an error (run `fastc fetch`).
pub fn for_project(ctx: &crate::BuildContext) -> Result<CapsReport, String> {
    let mut packages = vec![scan_package(ctx.name(), true, ctx.root())?];
    let dirs = ctx.dependency_dirs();
    let manifest =
        crate::deps::Manifest::load(&ctx.root().join("fastc.toml")).map_err(|e| e.to_string())?;
    let mut names: Vec<&String> = manifest.dependencies.keys().collect();
    names.sort();
    for name in names {
        let Some((_, dir)) = dirs.iter().find(|(n, _)| n == name) else {
            return Err(format!(
                "dependency '{}' is not fetched; run `fastc fetch` first",
                name
            ));
        };
        packages.push(scan_package(name, false, dir)?);
    }
    Ok(CapsReport { packages })
}

impl CapsReport {
    /// The report as JSON (schema [`SCHEMA`]), sorted and stable.
    pub fn to_json(&self) -> String {
        let packages: Vec<serde_json::Value> = self
            .packages
            .iter()
            .map(|p| {
                let mut v = serde_json::json!({
                    "name": p.name,
                    "root": p.root,
                    "capabilities": p.capabilities(),
                    "functions": p.functions.iter().map(|f| serde_json::json!({
                        "name": f.name,
                        "public": f.public,
                        "caps": f.caps,
                    })).collect::<Vec<_>>(),
                    "ffi": p.ffi,
                });
                // Only a package with untrusted data has these (RFC 0025),
                // so other reports are unchanged.
                let u = &p.untrusted;
                if !u.is_empty() {
                    v["validators"] = serde_json::json!(u.validators);
                    v["untrusted_inputs"] = u
                        .inputs
                        .iter()
                        .map(|(f, s)| serde_json::json!({"function": f, "source": s}))
                        .collect::<Vec<_>>()
                        .into();
                    v["assumed_valid"] = u
                        .assumed_valid
                        .iter()
                        .map(|(f, n)| serde_json::json!({"function": f, "calls": n}))
                        .collect::<Vec<_>>()
                        .into();
                }
                v
            })
            .collect();
        let doc = serde_json::json!({"schema": SCHEMA, "packages": packages});
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        s.push('\n');
        s
    }

    /// Parse a report written by [`CapsReport::to_json`].
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not JSON: {}", e))?;
        if v["schema"].as_str() != Some(SCHEMA) {
            return Err(format!(
                "not a `fastc caps` report (expected \"schema\": \"{}\"); \
                 write one with `fastc caps -o caps.baseline.json`",
                SCHEMA
            ));
        }
        let strs = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut packages = Vec::new();
        for p in v["packages"].as_array().ok_or("missing \"packages\"")? {
            let functions = p["functions"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|f| FnCaps {
                            name: f["name"].as_str().unwrap_or("").to_string(),
                            public: f["public"].as_bool().unwrap_or(false),
                            caps: strs(&f["caps"]),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let pairs = |key: &str, field: &str| -> Vec<(String, serde_json::Value)> {
                p[key]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| {
                                (
                                    x["function"].as_str().unwrap_or("").to_string(),
                                    x[field].clone(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let untrusted = UntrustedSurface {
                validators: strs(&p["validators"]),
                inputs: pairs("untrusted_inputs", "source")
                    .into_iter()
                    .map(|(f, s)| (f, s.as_str().unwrap_or("").to_string()))
                    .collect(),
                assumed_valid: pairs("assumed_valid", "calls")
                    .into_iter()
                    .map(|(f, n)| (f, n.as_u64().unwrap_or(0) as usize))
                    .collect(),
            };
            packages.push(PackageCaps {
                name: p["name"]
                    .as_str()
                    .ok_or("package without a name")?
                    .to_string(),
                root: p["root"].as_bool().unwrap_or(false),
                functions,
                ffi: strs(&p["ffi"]),
                untrusted,
            });
        }
        Ok(CapsReport { packages })
    }

    /// One line per package: `package http: CapNetConnect (3 fns)`.
    pub fn summary_lines(&self) -> Vec<String> {
        self.packages
            .iter()
            .map(|p| {
                let mut parts: Vec<String> = p
                    .capabilities()
                    .iter()
                    .map(|(c, n)| format!("{} ({} fn{})", c, n, if *n == 1 { "" } else { "s" }))
                    .collect();
                if !p.ffi.is_empty() {
                    parts.push(format!("{} ({} extern)", FFI, p.ffi.len()));
                }
                format!(
                    "package {}{}: {}",
                    p.name,
                    if p.root { " (root)" } else { "" },
                    if parts.is_empty() {
                        "none".to_string()
                    } else {
                        parts.join(", ")
                    }
                )
            })
            .collect()
    }

    /// The report as Markdown, for a PR comment or a job summary.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from("# Capability report\n\n");
        for l in self.summary_lines() {
            out.push_str(&format!("- {}\n", l));
        }
        for p in &self.packages {
            out.push_str(&format!("\n## {}\n\n", p.name));
            if p.functions.is_empty() && p.ffi.is_empty() && p.untrusted.is_empty() {
                out.push_str("No capabilities and no extern functions.\n");
                continue;
            }
            if !p.functions.is_empty() {
                out.push_str("| Function | Public | Capabilities |\n|---|---|---|\n");
                for f in &p.functions {
                    out.push_str(&format!(
                        "| `{}` | {} | {} |\n",
                        f.name,
                        if f.public { "yes" } else { "no" },
                        f.caps.join(", ")
                    ));
                }
            }
            let u = &p.untrusted;
            if !u.is_empty() {
                out.push_str("\nUntrusted data (RFC 0025):\n\n");
                for (f, s) in &u.inputs {
                    out.push_str(&format!("- enters `{}`: {}\n", f, s));
                }
                for v in &u.validators {
                    out.push_str(&format!("- validator `{}`\n", v));
                }
                for (f, n) in &u.assumed_valid {
                    out.push_str(&format!(
                        "- `{}` uses `peer::assume_valid` {} time{} (no validator)\n",
                        f,
                        n,
                        if *n == 1 { "" } else { "s" }
                    ));
                }
            }
            if !p.ffi.is_empty() {
                out.push_str(&format!(
                    "\nExtern (FFI) functions: {}\n",
                    p.ffi
                        .iter()
                        .map(|f| format!("`{}`", f))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        out
    }
}

/// A difference between a baseline and a new report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub package: String,
    /// `None` for a package-level grant.
    pub function: Option<String>,
    pub capability: String,
}

impl std::fmt::Display for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.function {
            Some(func) => write!(
                f,
                "package {}: fn {} +{}",
                self.package, func, self.capability
            ),
            None => write!(f, "package {}: +{}", self.package, self.capability),
        }
    }
}

/// Result of [`compare`].
#[derive(Debug, Clone, Default)]
pub struct Comparison {
    /// New grants: these fail the check.
    pub added: Vec<Grant>,
    /// Package-level grants that disappeared (informational).
    pub removed: Vec<Grant>,
}

/// Grants in `new` that `baseline` lacks. A package missing from the
/// baseline has no grants there.
pub fn compare(baseline: &CapsReport, new: &CapsReport, per_function: bool) -> Comparison {
    let find = |r: &'_ CapsReport, name: &str| -> Option<PackageCaps> {
        r.packages.iter().find(|p| p.name == name).cloned()
    };
    let mut cmp = Comparison::default();
    for p in &new.packages {
        let old = find(baseline, &p.name);
        let old_grants = old.as_ref().map(|o| o.grants()).unwrap_or_default();
        for g in p.grants().difference(&old_grants) {
            cmp.added.push(Grant {
                package: p.name.clone(),
                function: None,
                capability: g.clone(),
            });
        }
        if !per_function {
            // Each new extern function is a grant of its own (#178).
            let old_ffi: BTreeSet<&String> = old.iter().flat_map(|o| o.ffi.iter()).collect();
            for f in p.ffi.iter().filter(|f| !old_ffi.contains(f)) {
                cmp.added.push(Grant {
                    package: p.name.clone(),
                    function: Some(f.clone()),
                    capability: FFI.to_string(),
                });
            }
        } else {
            let old_fns: BTreeSet<(String, String)> = old
                .iter()
                .flat_map(|o| {
                    o.functions
                        .iter()
                        .flat_map(|f| f.caps.iter().map(move |c| (f.name.clone(), c.clone())))
                })
                .chain(
                    old.iter()
                        .flat_map(|o| o.ffi.iter().map(|f| (f.clone(), FFI.to_string()))),
                )
                .collect();
            let new_fns = p
                .functions
                .iter()
                .flat_map(|f| f.caps.iter().map(move |c| (f.name.clone(), c.clone())))
                .chain(p.ffi.iter().map(|f| (f.clone(), FFI.to_string())));
            for (func, cap) in new_fns {
                if !old_fns.contains(&(func.clone(), cap.clone())) {
                    cmp.added.push(Grant {
                        package: p.name.clone(),
                        function: Some(func),
                        capability: cap,
                    });
                }
            }
        }
    }
    // A function that starts skipping validation is a grant too (RFC 0025).
    for p in &new.packages {
        let old = find(baseline, &p.name);
        let before: BTreeSet<&String> = old
            .iter()
            .flat_map(|o| o.untrusted.assumed_valid.iter().map(|(f, _)| f))
            .collect();
        for (f, _) in &p.untrusted.assumed_valid {
            if !before.contains(f) {
                cmp.added.push(Grant {
                    package: p.name.clone(),
                    function: Some(f.clone()),
                    capability: ASSUME_VALID.to_string(),
                });
            }
        }
    }
    for o in &baseline.packages {
        let now = find(new, &o.name).map(|p| p.grants()).unwrap_or_default();
        for g in o.grants().difference(&now) {
            cmp.removed.push(Grant {
                package: o.name.clone(),
                function: None,
                capability: g.clone(),
            });
        }
    }
    cmp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(src: &str, name: &str) -> PackageCaps {
        let ast = crate::parse(src, "t.fc").unwrap();
        let mut p = PackageCaps {
            name: name.to_string(),
            root: false,
            ..Default::default()
        };
        walk(&ast.items, "", &mut p);
        p.untrusted.collect(&ast, "");
        p.untrusted.finish();
        p.functions.sort();
        p
    }

    #[test]
    fn lists_validators_untrusted_inputs_and_the_escape_hatch() {
        let p = pkg(
            r#"
            @validator
            @ensures(result < 10)
            fn small(x: untrusted(u32)) -> u32 { return 1; }
            extern "C" { fn peer_read() -> untrusted(i32); }
            fn take(c: ref(TcpConn), m: untrusted(u32)) -> u32 {
                let r: res(untrusted(Str), NetError) = net::recv_untrusted(c, 16);
                unsafe { discard(peer_read()); }
                return peer::assume_valid(m);
            }
            "#,
            "a",
        );
        assert_eq!(p.untrusted.validators, vec!["small(untrusted(u32)) -> u32"]);
        assert_eq!(
            p.untrusted.inputs,
            vec![
                ("take".to_string(), "calls net::recv_untrusted".to_string()),
                ("take".to_string(), "calls peer_read".to_string()),
                ("take".to_string(), "param m: untrusted(u32)".to_string()),
            ]
        );
        assert_eq!(p.untrusted.assumed_valid, vec![("take".to_string(), 1)]);
        let report = CapsReport {
            packages: vec![p.clone()],
        };
        let back = CapsReport::from_json(&report.to_json()).unwrap();
        assert_eq!(back.packages[0].untrusted, p.untrusted);
        assert!(
            report
                .to_markdown()
                .contains("uses `peer::assume_valid` 1 time")
        );
        // Starting to skip validation is a grant.
        let before = CapsReport {
            packages: vec![pkg("fn take(m: u32) -> u32 { return m; }", "a")],
        };
        let c = compare(&before, &report, false);
        assert!(
            c.added
                .iter()
                .any(|g| g.to_string() == "package a: fn take +assume_valid"),
            "{:?}",
            c.added
        );
    }

    #[test]
    fn collects_functions_methods_modules_and_externs() {
        let p = pkg(
            r#"
            struct Conn { fd: i32 }
            impl Conn {
                fn open(c: ref(CapNetConnect)) -> i32 { return 0; }
            }
            mod util { pub fn now(t: ref(CapTimeRead), r: ref(CapRand)) -> i32 { return 0; } }
            fn pure_fn(x: i32) -> i32 { return x; }
            extern "C" { fn getpid() -> i32; }
            "#,
            "p",
        );
        let names: Vec<&str> = p.functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Conn::open", "util::now"]);
        assert_eq!(p.functions[1].caps, ["CapRand", "CapTimeRead"]);
        assert!(p.functions[1].public);
        assert_eq!(p.ffi, ["getpid"]);
    }

    #[test]
    fn json_round_trips() {
        let r = CapsReport {
            packages: vec![pkg("fn f(c: ref(CapFsRead)) -> i32 { return 0; }", "a")],
        };
        assert_eq!(CapsReport::from_json(&r.to_json()).unwrap(), r);
        assert!(CapsReport::from_json("{\"schema\": \"fastc.caps.v1\"}").is_err());
    }

    #[test]
    fn new_capability_in_a_package_is_a_grant() {
        let base = CapsReport {
            packages: vec![pkg("fn f(x: i32) -> i32 { return x; }", "dep")],
        };
        let new = CapsReport {
            packages: vec![pkg(
                "fn f(x: i32, c: ref(CapNetConnect)) -> i32 { return x; }",
                "dep",
            )],
        };
        let c = compare(&base, &new, false);
        assert_eq!(c.added.len(), 1);
        assert_eq!(c.added[0].to_string(), "package dep: +CapNetConnect");
        let c = compare(&new, &base, false);
        assert!(c.added.is_empty());
        assert_eq!(c.removed.len(), 1);
    }

    #[test]
    fn per_function_mode_catches_spread_within_a_package() {
        let base = CapsReport {
            packages: vec![pkg("fn f(c: ref(CapFsRead)) -> i32 { return 0; }", "d")],
        };
        let new = CapsReport {
            packages: vec![pkg(
                "fn f(c: ref(CapFsRead)) -> i32 { return 0; }\nfn g(c: ref(CapFsRead)) -> i32 { return 0; }",
                "d",
            )],
        };
        assert!(compare(&base, &new, false).added.is_empty());
        let c = compare(&base, &new, true);
        assert_eq!(c.added.len(), 1);
        assert_eq!(c.added[0].to_string(), "package d: fn g +CapFsRead");
    }

    #[test]
    fn a_new_extern_is_a_grant_even_when_the_package_has_ffi() {
        // #178: one grant per foreign function, without --per-function.
        let base = CapsReport {
            packages: vec![pkg("extern \"C\" { fn getpid() -> i32; }", "d")],
        };
        let new = CapsReport {
            packages: vec![pkg(
                "extern \"C\" { fn getpid() -> i32; unsafe fn remove(path: rawm(u8)) -> i32; }",
                "d",
            )],
        };
        let c = compare(&base, &new, false);
        assert_eq!(c.added.len(), 1);
        assert_eq!(c.added[0].to_string(), "package d: fn remove +FFI");
        assert!(compare(&new, &new, false).added.is_empty());
    }

    #[test]
    fn module_prefix_from_path() {
        let src = Path::new("/p/src");
        assert_eq!(module_prefix(src, Path::new("/p/src/main.fc")), "");
        assert_eq!(
            module_prefix(src, Path::new("/p/src/net/http.fc")),
            "net::http"
        );
    }
}
