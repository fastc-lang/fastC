//! The spec-change approval gate (#62).
//!
//! Specs are owned by people. A coding agent may implement a spec, but if
//! it could also edit the spec, a proof would only show that the code
//! does what the agent decided it should do. So every spec item (`spec
//! fn` or `type` in `specs/*.fcs`) has an approved version recorded in
//! `specs.lock`, next to `fastc.toml`: its canonical source and a SHA-256
//! of it. The lock is written only by `fastc spec approve`, which a person
//! runs after reviewing the change.
//!
//! [`check`] compares the specs with the lock. Each item is
//!
//! - `approved`: unchanged since it was approved;
//! - `new`: not in the lock;
//! - `changed`: different from its approved version, but no weaker (Z3
//!   decides when it is on `PATH`, see [`crate::spec_diff`]);
//! - `weakened`: its contract got weaker (an `@ensures` dropped or
//!   loosened, a `@requires` tightened, a refinement widened);
//! - `removed`: approved, but no longer in `specs/` (its implementations
//!   lost their obligations);
//! - `unlocked`: there is no `specs.lock` at all, so nothing is approved.
//!
//! A lock entry whose hash does not match its recorded source is
//! `tampered`, which is always an error. `[specs]` in `fastc.toml` says
//! whether `weakened` / `removed` / `unlocked` items (`weakened = ...`) and
//! `new` / `changed` ones (`changed = ...`) fail the build (`"deny"`, the
//! default) or only warn (`"warn"`). `fastc build` and `fastc spec check`
//! apply the gate.
//!
//! Since 1.5 (#209, RFC 0009) a project can list its approvers
//! (`[specs] approvers`). Every approved entry must then be signed by a
//! listed key ([`crate::approvals`]); an entry that is not is
//! `unattested`, which is always an error.
//!
//! Since 1.5 (#213) `fastc build` and `fastc run` also fail when a spec
//! has no implementation (`[specs] unimplemented`, `deny` by default), as
//! `fastc spec check` does.
//!
//! Since 1.5 (#214) the gate's own settings are approved too: the
//! [`GatePolicy`] (`[specs]` modes and approvers, `[verification]`
//! levels, `allow_unknown`, `allow_runtime_checks` and, since 1.6, `solver`,
//! `require_termination`, `[lints]
//! misleading_contracts`) is
//! recorded in `specs.lock` (under its hash, signed like an item). A
//! policy that differs from the approved one (or, with no record, from
//! the defaults) is a pseudo-item `policy` (`fastc.toml`), `changed` or
//! `weakened`, and always an error until a person approves it.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::ast::{File, Item};
use crate::diag::CompileError;
use crate::spec_diff::{SpecFinding, Version, WeakeningKind};
use crate::specfile::{SpecFile, SpecSet};
use crate::verify::VerifyLevel;

/// The lock file, next to `fastc.toml`.
pub const LOCK_FILE: &str = "specs.lock";

/// What an unapproved spec change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateMode {
    /// Fail the build.
    #[default]
    Deny,
    /// Print a warning.
    Warn,
}

impl GateMode {
    /// `deny` / `warn`.
    pub fn as_str(self) -> &'static str {
        match self {
            GateMode::Deny => "deny",
            GateMode::Warn => "warn",
        }
    }
}

/// `[specs]` in `fastc.toml`.
///
/// ```toml
/// [specs]
/// weakened = "deny"   # weakened, removed, or no specs.lock
/// changed = "deny"    # new, or changed without getting weaker
/// unimplemented = "deny"   # since 1.5: a spec no function implements
/// approvers = ["alice@example.com ssh-ed25519 AAAA..."]   # since 1.5
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecsConfig {
    #[serde(default)]
    pub weakened: GateMode,
    #[serde(default)]
    pub changed: GateMode,
    /// Since 1.5 (#213): a spec item no function implements
    /// (`@implements`) fails `fastc build` / `fastc run` (`deny`), or
    /// only warns (`warn`, for spec-first work).
    #[serde(default)]
    pub unimplemented: GateMode,
    /// Since 1.5 (#209): who may approve, as OpenSSH `allowed_signers`
    /// lines. Non-empty, every lock entry must be signed by one of them.
    #[serde(default)]
    pub approvers: Vec<String>,
}

impl SpecsConfig {
    /// The approvers, checked; empty when none are listed.
    pub fn approvers(&self) -> Result<crate::approvals::Approvers, String> {
        crate::approvals::Approvers::new(&self.approvers)
            .map_err(|e| format!("fastc.toml [specs] {}", e))
    }
}

/// The name of the gate policy's pseudo-item in reports and in
/// `fastc spec approve --item` (#214). Spec items are always
/// `module::name`, so it cannot clash with one.
pub const POLICY: &str = "policy";

/// The file the gate policy is read from.
pub const POLICY_FILE: &str = "fastc.toml";

/// The `fastc.toml` settings the spec gate depends on (#214): how the
/// gate treats unapproved and unimplemented specs, who may approve, and
/// what a passing build proves (the `[verification]` levels,
/// `allow_unknown`, `allow_runtime_checks` and, since 1.6, `solver` and the
/// ceiling of adaptive effort `prove_rlimit_max`, `[lints]
/// misleading_contracts`). The base solver budget
/// (`prove_rlimit`, `prove_timeout_ms`) is not part of it: starving the
/// solver gives `unknown`, which keeps the runtime check and fails V3
/// unless `allow_unknown` is set.
///
/// Its approved version is recorded in `specs.lock` ([`Lock::policy`]);
/// with no record, the approved policy is the default one, so a project
/// that never relaxes anything needs no record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatePolicy {
    pub weakened: GateMode,
    pub changed: GateMode,
    pub unimplemented: GateMode,
    /// `[specs] approvers`, each line trimmed.
    pub approvers: Vec<String>,
    /// `[verification] default`.
    pub default_level: VerifyLevel,
    /// `[verification] release`.
    pub release_level: VerifyLevel,
    pub allow_unknown: bool,
    /// `[verification] require_termination` (#294): V3 also requires
    /// every function to be proven to terminate.
    pub require_termination: bool,
    /// `[verification] solver` (#90): which solver(s) a proof must
    /// convince. `FASTC_SOLVER` and `--solver` are not part of it: they
    /// are the caller's, not the project's.
    pub solver: crate::discharge::Solver,
    /// `[verification] allow_runtime_checks` (since 1.6, RFC 0014).
    pub allow_runtime_checks: bool,
    /// `[verification] prove_rlimit_max` (since 1.6), as written: `None`
    /// is the default ceiling.
    pub prove_rlimit_max: Option<u64>,
    /// `[lints] misleading_contracts`.
    pub misleading_contracts: GateMode,
}

impl Default for GatePolicy {
    fn default() -> Self {
        GatePolicy::from_parts(
            &SpecsConfig::default(),
            &crate::deps::VerificationConfig::default(),
            &crate::deps::LintsConfig::default(),
        )
    }
}

/// The tables of `fastc.toml` a [`GatePolicy`] is read from; every other
/// key is ignored.
#[derive(Deserialize)]
struct PolicyTables {
    #[serde(default)]
    specs: SpecsConfig,
    #[serde(default)]
    verification: crate::deps::VerificationConfig,
    #[serde(default)]
    lints: crate::deps::LintsConfig,
}

/// A recorded policy, as [`GatePolicy::render`] writes it. Keys a later
/// fastC adds are missing from older records and take their defaults.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    #[serde(default)]
    specs: RawPolicySpecs,
    #[serde(default)]
    verification: crate::deps::VerificationConfig,
    #[serde(default)]
    lints: crate::deps::LintsConfig,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawPolicySpecs {
    #[serde(default)]
    weakened: GateMode,
    #[serde(default)]
    changed: GateMode,
    #[serde(default)]
    unimplemented: GateMode,
    #[serde(default)]
    approvers: Vec<String>,
}

/// One way a policy differs from the approved one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyChange {
    /// For example `[specs] weakened: "deny" -> "warn"`.
    pub line: String,
    /// The setting is looser than the approved one.
    pub relaxed: bool,
}

impl GatePolicy {
    /// The policy of these `fastc.toml` tables.
    pub fn from_parts(
        specs: &SpecsConfig,
        verification: &crate::deps::VerificationConfig,
        lints: &crate::deps::LintsConfig,
    ) -> GatePolicy {
        GatePolicy {
            weakened: specs.weakened,
            changed: specs.changed,
            unimplemented: specs.unimplemented,
            approvers: specs
                .approvers
                .iter()
                .map(|a| a.trim().to_string())
                .collect(),
            default_level: verification.default,
            release_level: verification.release,
            allow_unknown: verification.allow_unknown,
            require_termination: verification.require_termination,
            solver: verification.solver.unwrap_or_default(),
            allow_runtime_checks: verification.allow_runtime_checks,
            prove_rlimit_max: verification.prove_rlimit_max,
            misleading_contracts: lints.misleading_contracts,
        }
    }

    /// The policy of a loaded manifest.
    pub fn of(manifest: &crate::deps::Manifest) -> GatePolicy {
        GatePolicy::from_parts(&manifest.specs, &manifest.verification, &manifest.lints)
    }

    /// The policy of the text of a `fastc.toml`.
    pub fn from_manifest_text(text: &str) -> Result<GatePolicy, String> {
        let t: PolicyTables = toml::from_str(text).map_err(|e| e.to_string())?;
        Ok(GatePolicy::from_parts(&t.specs, &t.verification, &t.lints))
    }

    /// The policy of `<root>/fastc.toml` (the default one without it).
    pub fn load(root: &Path) -> Result<GatePolicy, String> {
        match std::fs::read_to_string(root.join(POLICY_FILE)) {
            Ok(text) => GatePolicy::from_manifest_text(&text)
                .map_err(|e| format!("{} is not valid: {}", POLICY_FILE, e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(GatePolicy::default()),
            Err(e) => Err(format!("failed to read {}: {}", POLICY_FILE, e)),
        }
    }

    /// The canonical text recorded in `specs.lock` and hashed: every
    /// setting, in a fixed order, as TOML.
    pub fn render(&self) -> String {
        let mut s = String::from("[specs]\n");
        s.push_str(&format!("weakened = \"{}\"\n", self.weakened.as_str()));
        s.push_str(&format!("changed = \"{}\"\n", self.changed.as_str()));
        s.push_str(&format!(
            "unimplemented = \"{}\"\n",
            self.unimplemented.as_str()
        ));
        if self.approvers.is_empty() {
            s.push_str("approvers = []\n");
        } else {
            s.push_str("approvers = [\n");
            for a in &self.approvers {
                s.push_str(&format!("    {},\n", toml_str(a)));
            }
            s.push_str("]\n");
        }
        s.push_str("[verification]\n");
        s.push_str(&format!("default = \"{}\"\n", self.default_level));
        s.push_str(&format!("release = \"{}\"\n", self.release_level));
        s.push_str(&format!("allow_unknown = {}\n", self.allow_unknown));
        // Only when set, so a policy recorded before 1.6 keeps its text,
        // and so its hash.
        if self.require_termination {
            s.push_str("require_termination = true\n");
        }
        // Only outside the default, so a policy recorded before 1.6 keeps
        // its text, and so its hash.
        if self.solver != crate::discharge::Solver::Z3 {
            s.push_str(&format!("solver = \"{}\"\n", self.solver));
        }
        // Written only when set, so a policy recorded before 1.6 keeps
        // its hash.
        if self.allow_runtime_checks {
            s.push_str("allow_runtime_checks = true\n");
        }
        // Only when set, so a policy recorded before 1.6 renders the same.
        if let Some(max) = self.prove_rlimit_max {
            s.push_str(&format!("prove_rlimit_max = {}\n", max));
        }
        s.push_str("[lints]\n");
        s.push_str(&format!(
            "misleading_contracts = \"{}\"\n",
            self.misleading_contracts.as_str()
        ));
        s
    }

    /// Read back a [`GatePolicy::render`]ed policy.
    pub fn parse(text: &str) -> Result<GatePolicy, String> {
        let raw: RawPolicy = toml::from_str(text).map_err(|e| e.to_string())?;
        let specs = SpecsConfig {
            weakened: raw.specs.weakened,
            changed: raw.specs.changed,
            unimplemented: raw.specs.unimplemented,
            approvers: raw.specs.approvers,
        };
        Ok(GatePolicy::from_parts(
            &specs,
            &raw.verification,
            &raw.lints,
        ))
    }

    /// How this policy differs from `approved`, one entry per setting.
    pub fn changes_from(&self, approved: &GatePolicy) -> Vec<PolicyChange> {
        let mut out = Vec::new();
        let mut mode = |key: &str, old: GateMode, new: GateMode| {
            if old != new {
                out.push(PolicyChange {
                    line: format!("{}: \"{}\" -> \"{}\"", key, old.as_str(), new.as_str()),
                    relaxed: old == GateMode::Deny,
                });
            }
        };
        mode("[specs] weakened", approved.weakened, self.weakened);
        mode("[specs] changed", approved.changed, self.changed);
        mode(
            "[specs] unimplemented",
            approved.unimplemented,
            self.unimplemented,
        );
        mode(
            "[lints] misleading_contracts",
            approved.misleading_contracts,
            self.misleading_contracts,
        );
        if self.approvers != approved.approvers {
            let added: Vec<&String> = self
                .approvers
                .iter()
                .filter(|a| !approved.approvers.contains(a))
                .collect();
            let dropped = approved
                .approvers
                .iter()
                .filter(|a| !self.approvers.contains(a))
                .count();
            // A new key is someone else who can approve; an empty list
            // turns signing off. Dropping some keys of a list is stricter.
            let relaxed =
                !approved.approvers.is_empty() && (self.approvers.is_empty() || !added.is_empty());
            let principals = |v: &[&String]| -> String {
                v.iter()
                    .map(|a| a.split_whitespace().next().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            out.push(PolicyChange {
                line: if self.approvers.is_empty() {
                    "[specs] approvers: removed (approvals no longer need a signature)".to_string()
                } else if approved.approvers.is_empty() {
                    "[specs] approvers: added (approvals must now be signed)".to_string()
                } else {
                    format!(
                        "[specs] approvers: {} key(s) added{}, {} removed",
                        added.len(),
                        if added.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", principals(&added))
                        },
                        dropped
                    )
                },
                relaxed,
            });
        }
        let mut level = |key: &str, old: VerifyLevel, new: VerifyLevel| {
            if old != new {
                out.push(PolicyChange {
                    line: format!("{}: \"{}\" -> \"{}\"", key, old, new),
                    relaxed: new < old,
                });
            }
        };
        level(
            "[verification] default",
            approved.default_level,
            self.default_level,
        );
        level(
            "[verification] release",
            approved.release_level,
            self.release_level,
        );
        if approved.allow_unknown != self.allow_unknown {
            out.push(PolicyChange {
                line: format!(
                    "[verification] allow_unknown: {} -> {}",
                    approved.allow_unknown, self.allow_unknown
                ),
                relaxed: self.allow_unknown,
            });
        }
        // Dropping `require_termination` (#294) lets a V3 build pass with
        // functions not proven to terminate: looser.
        if approved.require_termination != self.require_termination {
            out.push(PolicyChange {
                line: format!(
                    "[verification] require_termination: {} -> {}",
                    approved.require_termination, self.require_termination
                ),
                relaxed: !self.require_termination,
            });
        }
        // Leaving `cross-check` (#90) lets one solver's `unsat` prove an
        // obligation on its own again: looser. Every other change of
        // solver is a change.
        if approved.solver != self.solver {
            out.push(PolicyChange {
                line: format!(
                    "[verification] solver: \"{}\" -> \"{}\"",
                    approved.solver, self.solver
                ),
                relaxed: approved.solver == crate::discharge::Solver::CrossCheck,
            });
        }
        if approved.allow_runtime_checks != self.allow_runtime_checks {
            out.push(PolicyChange {
                line: format!(
                    "[verification] allow_runtime_checks: {} -> {}",
                    approved.allow_runtime_checks, self.allow_runtime_checks
                ),
                relaxed: self.allow_runtime_checks,
            });
        }
        if approved.prove_rlimit_max != self.prove_rlimit_max {
            let show = |v: Option<u64>| v.map_or("default".to_string(), |n| n.to_string());
            // A ceiling changes what a build proves, never what a proof
            // means: a higher one proves more (and costs more time), a
            // lower one leaves more `unknown`. Neither is looser.
            out.push(PolicyChange {
                line: format!(
                    "[verification] prove_rlimit_max: {} -> {}",
                    show(approved.prove_rlimit_max),
                    show(self.prove_rlimit_max)
                ),
                relaxed: false,
            });
        }
        out
    }

    /// The settings looser than the defaults, for review: `[specs]
    /// weakened = "warn"`, `[verification] allow_unknown = true`, ...
    pub fn relaxed_settings(&self) -> Vec<String> {
        self.changes_from(&GatePolicy::default())
            .into_iter()
            .filter(|c| c.relaxed)
            .map(|c| c.line)
            .collect()
    }

    /// The lock entry recording this policy as approved, or `None` for
    /// the default policy (no record needed).
    pub fn entry(&self) -> Option<LockEntry> {
        if *self == GatePolicy::default() {
            return None;
        }
        let source = self.render();
        Some(LockEntry {
            name: POLICY.to_string(),
            kind: ItemKind::Policy,
            file: POLICY_FILE.to_string(),
            hash: hash(&source),
            source,
            approved_by: None,
            signature: None,
        })
    }
}

/// A spec item kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKind {
    /// `spec fn`.
    Fn,
    /// `type`.
    Type,
    /// Since 1.6 (RFC 0023): `const`.
    Const,
    /// Since 1.6 (RFC 0023): `pred name(args) = e;`.
    Pred,
    /// Since 1.5 (#214): the gate's own settings ([`GatePolicy`]), a
    /// pseudo-item named [`POLICY`].
    Policy,
}

impl ItemKind {
    /// `fn` / `type` / `policy`.
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::Fn => "fn",
            ItemKind::Type => "type",
            ItemKind::Const => "const",
            ItemKind::Pred => "pred",
            ItemKind::Policy => "policy",
        }
    }
}

/// One approved item in `specs.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockEntry {
    /// `module::name`.
    pub name: String,
    pub kind: ItemKind,
    /// `specs/module.fcs`.
    pub file: String,
    /// `sha256:<hex>` of `source`.
    pub hash: String,
    /// The approved canonical source ([`crate::specfile::canonical`]).
    pub source: String,
    /// Since 1.5: who approved it (with `signature`).
    pub approved_by: Option<String>,
    /// Since 1.5: an SSH signature by `approved_by` over
    /// [`LockEntry::message`].
    pub signature: Option<String>,
}

impl LockEntry {
    /// What `approver` signs to approve this entry.
    pub fn message(&self, approver: &str) -> String {
        crate::approvals::message(
            &self.name,
            self.kind.as_str(),
            &self.file,
            &self.hash,
            approver,
        )
    }

    /// Sign this entry as `approver` with `key`.
    pub fn sign(&mut self, key: &Path, approver: &str) -> Result<(), String> {
        let sig = crate::approvals::sign(key, &self.message(approver))?;
        self.approved_by = Some(approver.to_string());
        self.signature = Some(sig);
        Ok(())
    }

    /// Is this entry signed by a key `approvers` lists for its
    /// `approved_by`?
    pub fn attestation(
        &self,
        approvers: &crate::approvals::Approvers,
    ) -> crate::approvals::Attestation {
        match (&self.approved_by, &self.signature) {
            // One field per line in the signed message: a line break in a
            // field could make two entries sign the same text.
            (Some(who), Some(_))
                if [&self.name, &self.file, &self.hash, who]
                    .iter()
                    .any(|f| f.contains(['\n', '\r'])) =>
            {
                crate::approvals::Attestation::Rejected {
                    approver: who.replace(['\n', '\r'], " "),
                    detail: "a field contains a line break".to_string(),
                }
            }
            (Some(who), Some(sig)) => {
                crate::approvals::verify(approvers, who, &self.message(who), sig)
            }
            _ => crate::approvals::Attestation::Unsigned,
        }
    }
}

/// `specs.lock`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lock {
    /// Sorted by name.
    pub entries: Vec<LockEntry>,
    /// Since 1.5 (#214): the approved [`GatePolicy`] (kind
    /// [`ItemKind::Policy`], named [`POLICY`], file `fastc.toml`), signed
    /// like an item. `None`: the default policy is the approved one.
    pub policy: Option<LockEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLock {
    version: u32,
    #[serde(default)]
    policy: Option<RawPolicyEntry>,
    #[serde(default)]
    item: Vec<RawEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicyEntry {
    hash: String,
    source: String,
    #[serde(default)]
    approved_by: Option<String>,
    #[serde(default)]
    signature: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    name: String,
    kind: String,
    file: String,
    hash: String,
    source: String,
    #[serde(default)]
    approved_by: Option<String>,
    #[serde(default)]
    signature: Option<String>,
}

/// `sha256:<hex>` of `text`.
pub fn hash(text: &str) -> String {
    let digest = crate::db::sha256(text.as_bytes());
    let mut s = String::from("sha256:");
    for b in digest {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

impl Lock {
    /// Parse the text of a `specs.lock`.
    pub fn parse(text: &str) -> Result<Lock, String> {
        let raw: RawLock = toml::from_str(text).map_err(|e| e.to_string())?;
        // Version 2 (since 1.5) adds `approved_by` and `signature`.
        if raw.version != 1 && raw.version != 2 {
            return Err(format!(
                "unsupported version {} (this fastc reads versions 1 and 2)",
                raw.version
            ));
        }
        let mut entries = Vec::new();
        for e in raw.item {
            let kind = match e.kind.as_str() {
                "fn" => ItemKind::Fn,
                "type" => ItemKind::Type,
                "const" => ItemKind::Const,
                "pred" => ItemKind::Pred,
                other => return Err(format!("`{}`: unknown kind `{}`", e.name, other)),
            };
            entries.push(LockEntry {
                name: e.name,
                kind,
                file: e.file,
                hash: e.hash,
                source: e.source,
                approved_by: e.approved_by,
                signature: e.signature,
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let policy = raw.policy.map(|p| LockEntry {
            name: POLICY.to_string(),
            kind: ItemKind::Policy,
            file: POLICY_FILE.to_string(),
            hash: p.hash,
            source: p.source,
            approved_by: p.approved_by,
            signature: p.signature,
        });
        Ok(Lock { entries, policy })
    }

    /// Read `<root>/specs.lock`; `Ok(None)` when there is none.
    pub fn read(root: &Path) -> Result<Option<Lock>, String> {
        let path = root.join(LOCK_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => Lock::parse(&text)
                .map(Some)
                .map_err(|e| format!("{} is not a valid spec lock: {}", LOCK_FILE, e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("failed to read {}: {}", LOCK_FILE, e)),
        }
    }

    /// The lock recording every item of `specs` as approved.
    pub fn from_specs(specs: &SpecSet) -> Lock {
        let mut entries: Vec<LockEntry> = current_items(specs)
            .into_values()
            .map(Current::entry)
            .collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Lock {
            entries,
            policy: None,
        }
    }

    /// The entry for `name`.
    pub fn get(&self, name: &str) -> Option<&LockEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The file's text: deterministic, one `[[item]]` per entry.
    pub fn render(&self) -> String {
        let mut s = String::from(
            "# specs.lock: the approved version of every spec item in specs/.\n\
             # Written by `fastc spec approve`, which a person runs after reviewing the\n\
             # change (`fastc spec check` shows it). Coding agents must never run\n\
             # `fastc spec approve` or edit this file.\n",
        );
        // Version 1 unless an entry is signed or a policy is recorded,
        // so such a lock stays readable by fastC 1.4.
        let signed = self
            .entries
            .iter()
            .any(|e| e.approved_by.is_some() || e.signature.is_some());
        s.push_str(if signed || self.policy.is_some() {
            "version = 2\n"
        } else {
            "version = 1\n"
        });
        if let Some(p) = &self.policy {
            s.push_str(
                "\n# The approved settings of the spec gate in fastc.toml (since 1.5).\n\
                 [policy]\n",
            );
            s.push_str(&format!("hash = \"{}\"\n", p.hash));
            render_fields(&mut s, p);
        }
        for e in &self.entries {
            s.push_str("\n[[item]]\n");
            s.push_str(&format!("name = {}\n", toml_str(&e.name)));
            s.push_str(&format!("kind = \"{}\"\n", e.kind.as_str()));
            s.push_str(&format!("file = {}\n", toml_str(&e.file)));
            s.push_str(&format!("hash = \"{}\"\n", e.hash));
            render_fields(&mut s, e);
        }
        s
    }

    /// Write `<root>/specs.lock`.
    pub fn write(&self, root: &Path) -> Result<(), String> {
        std::fs::write(root.join(LOCK_FILE), self.render())
            .map_err(|e| format!("failed to write {}: {}", LOCK_FILE, e))
    }

    /// This lock with the items `report` lists approved as they are now:
    /// every unapproved item, or only those named in `only`. Removed items
    /// are dropped, tampered entries replaced. Fails on a name in `only`
    /// that is not a current or removed item. The gate policy (#214) is
    /// an item named [`POLICY`]: approving it records the current one
    /// (no record for the default policy).
    pub fn approve(
        &self,
        specs: &SpecSet,
        report: &GateReport,
        only: &[String],
    ) -> Result<Lock, String> {
        let current = current_items(specs);
        for name in only {
            if !report.items.iter().any(|i| &i.name == name)
                && !(name == POLICY && report.policy.is_some())
            {
                let known: Vec<&str> = report.items.iter().map(|i| i.name.as_str()).collect();
                return Err(format!(
                    "no spec item `{}` (items: {})",
                    name,
                    known.join(", ")
                ));
            }
        }
        let selected = |name: &str| only.is_empty() || only.iter().any(|n| n == name);
        let mut entries: BTreeMap<String, LockEntry> = self
            .entries
            .iter()
            .map(|e| (e.name.clone(), e.clone()))
            .collect();
        let mut policy = self.policy.clone();
        let policy_tampered = report.tampered.iter().any(|t| t == POLICY);
        for item in &report.items {
            // An approved item keeps its entry, and with it its
            // `approved_by` and `signature` (#209).
            if !selected(&item.name) || item.state == State::Approved {
                continue;
            }
            if item.kind == ItemKind::Policy {
                continue;
            }
            match current.get(&item.name) {
                Some(c) => {
                    entries.insert(item.name.clone(), c.clone().entry());
                }
                None => {
                    entries.remove(&item.name);
                }
            }
        }
        for t in &report.tampered {
            if selected(t) && !current.contains_key(t) {
                entries.remove(t);
            }
        }
        let policy_pending = report
            .items
            .iter()
            .any(|i| i.kind == ItemKind::Policy && i.state != State::Approved);
        if selected(POLICY)
            && (policy_pending || policy_tampered)
            && let Some(src) = &report.policy
        {
            policy = GatePolicy::parse(src)?.entry();
        }
        Ok(Lock {
            entries: entries.into_values().collect(),
            policy,
        })
    }
}

/// `source`, `approved_by` and `signature` of a lock entry.
fn render_fields(s: &mut String, e: &LockEntry) {
    if e.source.contains("'''") || e.source.contains('\r') {
        s.push_str(&format!("source = {}\n", toml_str(&e.source)));
    } else {
        s.push_str("source = '''\n");
        s.push_str(&e.source);
        s.push_str("'''\n");
    }
    if let Some(who) = &e.approved_by {
        s.push_str(&format!("approved_by = {}\n", toml_str(who)));
    }
    if let Some(sig) = &e.signature {
        if sig.contains("'''") || sig.contains('\r') {
            s.push_str(&format!("signature = {}\n", toml_str(sig)));
        } else {
            s.push_str("signature = '''\n");
            s.push_str(sig);
            if !sig.ends_with('\n') {
                s.push('\n');
            }
            s.push_str("'''\n");
        }
    }
}

/// A TOML basic string.
fn toml_str(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// One current spec item.
#[derive(Debug, Clone)]
struct Current {
    name: String,
    kind: ItemKind,
    file: String,
    source: String,
}

impl Current {
    fn entry(self) -> LockEntry {
        LockEntry {
            hash: hash(&self.source),
            name: self.name,
            kind: self.kind,
            file: self.file,
            source: self.source,
            approved_by: None,
            signature: None,
        }
    }
}

/// Every item of `specs`, by name.
fn current_items(specs: &SpecSet) -> BTreeMap<String, Current> {
    let mut out = BTreeMap::new();
    for sf in &specs.files {
        for item in &sf.file.items {
            let (name, kind) = match item {
                Item::Fn(f) if f.is_pred() => (&f.name, ItemKind::Pred),
                Item::Fn(f) => (&f.name, ItemKind::Fn),
                Item::TypeAlias(a) => (&a.name, ItemKind::Type),
                Item::Const(c) => (&c.name, ItemKind::Const),
                _ => continue,
            };
            let full = sf.qualify(name);
            out.insert(
                full.clone(),
                Current {
                    name: full,
                    kind,
                    file: sf.path.clone(),
                    source: crate::specfile::canonical(item),
                },
            );
        }
    }
    out
}

/// Where an item stands against the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Approved,
    New,
    Changed,
    Weakened,
    Removed,
    Unlocked,
    /// Since 1.5: unchanged, but its approval is not signed by a listed
    /// approver (`[specs] approvers`). Always an error.
    Unattested,
}

impl State {
    /// `approved`, `new`, `changed`, `weakened`, `removed`, `unlocked`,
    /// `unattested`.
    pub fn as_str(self) -> &'static str {
        match self {
            State::Approved => "approved",
            State::New => "new",
            State::Changed => "changed",
            State::Weakened => "weakened",
            State::Removed => "removed",
            State::Unlocked => "unlocked",
            State::Unattested => "unattested",
        }
    }

    /// Does `[specs] weakened` (rather than `changed`) govern it?
    pub fn is_weakening(self) -> bool {
        matches!(self, State::Weakened | State::Removed | State::Unlocked)
    }
}

/// One spec item in the gate report.
#[derive(Debug, Clone)]
pub struct GateItem {
    pub name: String,
    pub kind: ItemKind,
    pub file: String,
    pub state: State,
    /// For `weakened`: the clauses that got weaker.
    pub findings: Vec<SpecFinding>,
    /// Since 1.5: for the gate policy (#214), each setting that differs
    /// from the approved one.
    pub notes: Vec<String>,
    /// The approved source, when it differs from the current one.
    pub approved: Option<String>,
    /// The current source (none for `removed`).
    pub current: Option<String>,
    /// Since 1.5: the lock entry's `approved_by`, when it has one.
    pub approved_by: Option<String>,
    /// Since 1.5: with `[specs] approvers`, whether the approval of an
    /// unchanged item is signed by a listed approver.
    pub attestation: Option<crate::approvals::Attestation>,
}

impl GateItem {
    /// What the state means for this item.
    pub fn explanation(&self) -> String {
        if self.kind == ItemKind::Policy {
            return match self.state {
                State::Approved => "approved".to_string(),
                State::Weakened => {
                    "the spec gate's settings in fastc.toml were relaxed and the change is not \
                     approved"
                        .to_string()
                }
                State::Unattested => self
                    .attestation
                    .as_ref()
                    .map(crate::approvals::Attestation::explanation)
                    .unwrap_or_else(|| "approval not attributable".to_string()),
                _ => "the spec gate's settings in fastc.toml changed and the change is not \
                      approved"
                    .to_string(),
            };
        }
        match self.state {
            State::Approved => "approved".to_string(),
            State::New => "new spec, not approved yet".to_string(),
            State::Changed => "changed since it was approved (not weaker)".to_string(),
            State::Weakened => "weakened since it was approved".to_string(),
            State::Removed => {
                "approved but removed: its implementations no longer have to meet it".to_string()
            }
            State::Unlocked => format!("not approved (no {})", LOCK_FILE),
            State::Unattested => self
                .attestation
                .as_ref()
                .map(crate::approvals::Attestation::explanation)
                .unwrap_or_else(|| "approval not attributable".to_string()),
        }
    }

    /// One line for diagnostics.
    pub fn summary(&self) -> String {
        let mut s = if self.kind == ItemKind::Policy {
            format!(
                "gate settings `{}` ({}): {}",
                self.name,
                self.file,
                self.explanation()
            )
        } else {
            format!(
                "spec `{}` ({}): {}",
                self.name,
                self.file,
                self.explanation()
            )
        };
        for f in &self.findings {
            s.push_str(&format!(
                "; {} `{}` ({})",
                f.kind.as_str(),
                f.clause,
                f.detail
            ));
        }
        // One setting per line: these end up in a wrapped diagnostic.
        for n in &self.notes {
            s.push_str(&format!("\n    - {}", n));
        }
        s
    }
}

/// The gate's verdict on a project's specs.
#[derive(Debug, Clone, Default)]
pub struct GateReport {
    /// A `specs.lock` exists.
    pub lock_found: bool,
    /// Lock entries whose hash does not match their source.
    pub tampered: Vec<String>,
    /// Every current and approved item, sorted by name.
    pub items: Vec<GateItem>,
    /// Z3 decided whether changes are weakenings.
    pub smt: bool,
    /// Since 1.5: the principals of `[specs] approvers`, when the project
    /// lists any (approvals must then be signed).
    pub approvers: Option<Vec<String>>,
    /// Since 1.5 (#214): the current gate policy ([`GatePolicy::render`]),
    /// when it was checked ([`check_config`]).
    pub policy: Option<String>,
}

impl GateReport {
    /// Items that are not `approved`.
    pub fn unapproved(&self) -> impl Iterator<Item = &GateItem> {
        self.items.iter().filter(|i| i.state != State::Approved)
    }

    /// The severity of `item` under `cfg`.
    pub fn mode(item: &GateItem, cfg: &SpecsConfig) -> GateMode {
        if item.state == State::Unattested || item.kind == ItemKind::Policy {
            // A forged or unsigned approval is never only a warning, and
            // neither is an unapproved change to the gate's own settings
            // (#214): `[specs] weakened = "warn"` must not excuse itself.
            GateMode::Deny
        } else if item.state.is_weakening() {
            cfg.weakened
        } else {
            cfg.changed
        }
    }

    /// (errors, warnings) under `cfg`, one line each.
    pub fn verdict(&self, cfg: &SpecsConfig) -> (Vec<String>, Vec<String>) {
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        for t in &self.tampered {
            errors.push(format!(
                "{}: the {} does not match its hash: the lock was edited by hand",
                LOCK_FILE,
                if t == POLICY {
                    "[policy] entry".to_string()
                } else {
                    format!("entry for `{}`", t)
                }
            ));
        }
        for item in self.unapproved() {
            let line = item.summary();
            match Self::mode(item, cfg) {
                GateMode::Deny => errors.push(line),
                GateMode::Warn => warnings.push(line),
            }
        }
        (errors, warnings)
    }

    /// True when nothing fails under `cfg`.
    pub fn passes(&self, cfg: &SpecsConfig) -> bool {
        self.verdict(cfg).0.is_empty()
    }

    /// JSON for `fastc spec check --json` and the MCP `spec_check` tool.
    pub fn to_json(&self, cfg: &SpecsConfig) -> serde_json::Value {
        let items: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|i| {
                let mut v = serde_json::json!({
                    "name": i.name,
                    "kind": i.kind.as_str(),
                    "file": i.file,
                    "state": i.state.as_str(),
                });
                if i.state != State::Approved {
                    v["severity"] = serde_json::json!(match Self::mode(i, cfg) {
                        GateMode::Deny => "error",
                        GateMode::Warn => "warning",
                    });
                    v["approved"] = serde_json::json!(i.approved);
                    v["current"] = serde_json::json!(i.current);
                }
                if let Some(who) = &i.approved_by {
                    v["approved_by"] = serde_json::json!(who);
                }
                if let Some(a) = &i.attestation {
                    v["attestation"] = serde_json::json!(a.as_str());
                    if !a.is_valid() {
                        v["attestation_detail"] = serde_json::json!(a.explanation());
                    }
                }
                if !i.findings.is_empty() {
                    v["findings"] = serde_json::Value::Array(
                        i.findings.iter().map(SpecFinding::to_json).collect(),
                    );
                }
                if !i.notes.is_empty() {
                    v["notes"] = serde_json::json!(i.notes);
                }
                v
            })
            .collect();
        serde_json::json!({
            "lock": if self.lock_found { serde_json::json!(LOCK_FILE) } else { serde_json::Value::Null },
            "method": if self.smt { "smt" } else { "syntactic" },
            "weakened": cfg.weakened.as_str(),
            "changed": cfg.changed.as_str(),
            "unimplemented": cfg.unimplemented.as_str(),
            "passes": self.passes(cfg),
            "tampered": self.tampered,
            "approvers": self.approvers,
            "items": items,
        })
    }

    /// Markdown section.
    pub fn to_markdown(&self, cfg: &SpecsConfig) -> String {
        let mut s = String::new();
        if !self.lock_found {
            s.push_str(&format!(
                "No `{}`: no spec is approved yet. A person reviews the specs and runs \
                 `fastc spec approve`.\n\n",
                LOCK_FILE
            ));
        }
        for t in &self.tampered {
            s.push_str(&format!(
                "- **tampered** `{}`: its {} entry does not match its hash (edited by hand)\n",
                t, LOCK_FILE
            ));
        }
        let mut any = false;
        for i in self.unapproved() {
            any = true;
            let sev = match Self::mode(i, cfg) {
                GateMode::Deny => "error",
                GateMode::Warn => "warning",
            };
            s.push_str(&format!(
                "- **{}** `{}` ({}, {}): {}\n",
                i.state.as_str(),
                i.name,
                i.file,
                sev,
                i.explanation()
            ));
            for f in &i.findings {
                s.push_str(&format!("  {}\n", f.to_markdown().replace('\n', "\n  ")));
            }
            for n in &i.notes {
                s.push_str(&format!("  - {}\n", n));
            }
            if let Some(old) = &i.approved {
                s.push_str("  - approved:\n\n");
                s.push_str(&indent_code(old));
            }
            if let Some(new) = &i.current
                && i.state != State::New
                && i.state != State::Unlocked
            {
                s.push_str("  - now:\n\n");
                s.push_str(&indent_code(new));
            }
        }
        if !any && self.tampered.is_empty() {
            s.push_str(&format!(
                "Every spec item is approved in `{}`.\n",
                LOCK_FILE
            ));
        }
        if let Some(p) = self
            .policy
            .as_deref()
            .and_then(|p| GatePolicy::parse(p).ok())
        {
            let relaxed = p.relaxed_settings();
            if !relaxed.is_empty() {
                s.push_str(&format!(
                    "\nRelaxed gate settings (fastc.toml, compared with the defaults): {}.\n",
                    relaxed.join("; ")
                ));
            }
        }
        if let Some(who) = &self.approvers {
            let mut by: Vec<&str> = self
                .items
                .iter()
                .filter(|i| i.attestation.as_ref().is_some_and(|a| a.is_valid()))
                .filter_map(|i| i.approved_by.as_deref())
                .collect();
            by.sort();
            by.dedup();
            s.push_str(&format!(
                "\nApprovals must be signed by a listed approver ({}). Signed by: {}.\n",
                who.join(", "),
                if by.is_empty() {
                    "nobody".to_string()
                } else {
                    by.join(", ")
                }
            ));
        }
        s
    }
}

fn indent_code(src: &str) -> String {
    let mut s = String::from("    ```\n");
    for line in src.lines() {
        s.push_str("    ");
        s.push_str(line);
        s.push('\n');
    }
    s.push_str("    ```\n\n");
    s
}

/// Compare `specs` (the project at `root`) with `specs.lock`. `smt` lets
/// Z3 decide whether a change is a weakening (when it is on `PATH`).
pub fn check(root: &Path, specs: &SpecSet, smt: bool) -> Result<GateReport, String> {
    let lock = Lock::read(root)?;
    Ok(compare(lock.as_ref(), specs, smt))
}

/// [`check`] and the gate policy ([`compare_policy`], #214, with the
/// policy of `<root>/fastc.toml`), then, when `cfg` lists approvers,
/// [`attest`].
pub fn check_config(
    root: &Path,
    specs: &SpecSet,
    smt: bool,
    cfg: &SpecsConfig,
) -> Result<GateReport, String> {
    let lock = Lock::read(root)?;
    gate_report(root, lock.as_ref(), specs, smt, cfg)
}

/// [`check_config`] against an already-read lock.
pub fn gate_report(
    root: &Path,
    lock: Option<&Lock>,
    specs: &SpecSet,
    smt: bool,
    cfg: &SpecsConfig,
) -> Result<GateReport, String> {
    let approvers = cfg.approvers()?;
    let mut report = compare(lock, specs, smt);
    compare_policy(&mut report, lock, &GatePolicy::load(root)?);
    if !approvers.is_empty() {
        attest(&mut report, lock, &approvers);
    }
    Ok(report)
}

/// Compare the gate policy `current` with the one `lock` approves (the
/// default one when it records none), and add the pseudo-item
/// [`POLICY`] to `report` unless both are the default: `approved`,
/// `changed` (different, nothing looser) or `weakened` (a setting
/// looser than approved). A `[policy]` entry whose hash does not match
/// is `tampered`, and the default policy counts as approved.
pub fn compare_policy(report: &mut GateReport, lock: Option<&Lock>, current: &GatePolicy) {
    let current_src = current.render();
    report.policy = Some(current_src.clone());
    let recorded = lock.and_then(|l| l.policy.as_ref());
    let valid = recorded.filter(|e| hash(&e.source) == e.hash);
    if recorded.is_some() && valid.is_none() {
        report.tampered.push(POLICY.to_string());
    }
    let approved = match valid {
        Some(e) => GatePolicy::parse(&e.source).ok(),
        None => Some(GatePolicy::default()),
    };
    let (state, notes) = match &approved {
        Some(a) if a == current => (State::Approved, Vec::new()),
        Some(a) => {
            let changes = current.changes_from(a);
            let state = if changes.iter().any(|c| c.relaxed) {
                State::Weakened
            } else {
                State::Changed
            };
            let notes = changes
                .into_iter()
                .map(|c| {
                    if c.relaxed {
                        format!("{} (relaxed)", c.line)
                    } else {
                        c.line
                    }
                })
                .collect();
            (state, notes)
        }
        None => (
            State::Weakened,
            vec![format!(
                "the approved settings in {} could not be read back",
                LOCK_FILE
            )],
        ),
    };
    if state == State::Approved && valid.is_none() {
        // The default policy, approved without a record.
        return;
    }
    report.items.insert(
        0,
        GateItem {
            name: POLICY.to_string(),
            kind: ItemKind::Policy,
            file: POLICY_FILE.to_string(),
            state,
            findings: Vec::new(),
            notes,
            approved: (state != State::Approved).then(|| match valid {
                Some(e) => e.source.clone(),
                None => GatePolicy::default().render(),
            }),
            current: Some(current_src),
            approved_by: valid.and_then(|e| e.approved_by.clone()),
            attestation: None,
        },
    );
}

/// Check that every approved item's lock entry is signed by one of
/// `approvers` (#209). An item whose approval is not becomes
/// `unattested`.
pub fn attest(
    report: &mut GateReport,
    lock: Option<&Lock>,
    approvers: &crate::approvals::Approvers,
) {
    report.approvers = Some(approvers.principals());
    let Some(lock) = lock else {
        return;
    };
    for item in &mut report.items {
        if item.state != State::Approved {
            continue;
        }
        let entry = if item.kind == ItemKind::Policy {
            lock.policy.as_ref()
        } else {
            lock.get(&item.name)
        };
        let Some(entry) = entry else {
            continue;
        };
        let a = entry.attestation(approvers);
        if !a.is_valid() {
            item.state = State::Unattested;
        }
        item.attestation = Some(a);
    }
}

/// [`check`] against an already-read lock (`None`: no lock file).
pub fn compare(lock: Option<&Lock>, specs: &SpecSet, smt: bool) -> GateReport {
    let smt = smt && crate::discharge::SmtBackend::detect().is_available();
    let current = current_items(specs);
    let mut report = GateReport {
        lock_found: lock.is_some(),
        smt,
        ..GateReport::default()
    };
    let empty = Lock::default();
    let lock_or_empty = lock.unwrap_or(&empty);
    let mut approved: BTreeMap<String, &LockEntry> = BTreeMap::new();
    for e in &lock_or_empty.entries {
        if hash(&e.source) == e.hash {
            approved.insert(e.name.clone(), e);
        } else {
            report.tampered.push(e.name.clone());
        }
    }
    for c in current.values() {
        let (state, findings, old) = match approved.get(&c.name) {
            None if lock.is_none() => (State::Unlocked, Vec::new(), None),
            None => (State::New, Vec::new(), None),
            Some(e) if e.source == c.source => (State::Approved, Vec::new(), None),
            Some(e) => {
                let findings = weakenings(lock_or_empty, e, specs, smt);
                let state = if findings.is_empty() {
                    State::Changed
                } else {
                    State::Weakened
                };
                (state, findings, Some(e.source.clone()))
            }
        };
        report.items.push(GateItem {
            name: c.name.clone(),
            kind: c.kind,
            file: c.file.clone(),
            state,
            findings,
            notes: Vec::new(),
            approved: old,
            current: Some(c.source.clone()),
            approved_by: approved.get(&c.name).and_then(|e| e.approved_by.clone()),
            attestation: None,
        });
    }
    for (name, e) in &approved {
        if !current.contains_key(name) {
            report.items.push(GateItem {
                name: name.clone(),
                kind: e.kind,
                file: e.file.clone(),
                state: State::Removed,
                findings: Vec::new(),
                notes: Vec::new(),
                approved: Some(e.source.clone()),
                current: None,
                approved_by: e.approved_by.clone(),
                attestation: None,
            });
        }
    }
    report.items.sort_by(|a, b| a.name.cmp(&b.name));
    report
}

/// The approved items of `file`, parsed back into a spec file.
fn approved_file(lock: &Lock, file: &str, module: &[String]) -> Option<SpecFile> {
    let mut text = String::new();
    for e in lock.entries.iter().filter(|e| e.file == file) {
        if hash(&e.source) != e.hash {
            continue;
        }
        text.push_str(&e.source);
        text.push('\n');
    }
    let ast = crate::specfile::parse(&text, file).ok()?;
    Some(SpecFile {
        path: file.to_string(),
        module: module.to_vec(),
        file: ast,
        text,
    })
}

/// How the changed item `e` got weaker: the `spec_diff` findings for it,
/// comparing the approved and current spec files with their aliases
/// expanded into contract clauses.
fn weakenings(lock: &Lock, e: &LockEntry, specs: &SpecSet, smt: bool) -> Vec<SpecFinding> {
    let Some(new_sf) = specs.files.iter().find(|f| f.path == e.file) else {
        return Vec::new();
    };
    let bare = e.name.rsplit("::").next().unwrap_or(&e.name).to_string();
    let Some(old_sf) = approved_file(lock, &e.file, &new_sf.module) else {
        // The approved source no longer parses: treat it as a weakening.
        return vec![SpecFinding {
            function: bare,
            kind: WeakeningKind::EnsuresWeakened,
            method: crate::spec_diff::Method::Syntactic,
            clause: String::new(),
            old: Vec::new(),
            new: Vec::new(),
            counterexample: None,
            detail: format!(
                "the approved version in {} could not be read back",
                LOCK_FILE
            ),
        }];
    };
    let (old, old_types) = typed(&comparable(&old_sf), smt);
    let (new, new_types) = typed(&comparable(new_sf), smt);
    crate::spec_diff::spec_weakenings(
        Version {
            file: &old,
            types: old_types.as_ref(),
        },
        Version {
            file: &new,
            types: new_types.as_ref(),
        },
        smt,
    )
    .into_iter()
    // A constant or a predicate (RFC 0023) is expanded into the specs
    // that use it: a change to it weakens each spec it weakens.
    .filter(|f| matches!(e.kind, ItemKind::Const | ItemKind::Pred) || f.function == bare)
    .filter(|f| match e.kind {
        ItemKind::Fn => f.kind != WeakeningKind::RefinementWeakened,
        ItemKind::Type => f.kind == WeakeningKind::RefinementWeakened,
        ItemKind::Const | ItemKind::Pred => !crate::fault::active("spec-pred-change-unweighed"),
        ItemKind::Policy => false,
    })
    .collect()
}

/// `file` (spec fns with empty bodies) as fastC source, re-parsed, with
/// the typechecker's types when it checks and `smt` is set: what the Z3
/// comparison in `spec_diff` needs. Without types `spec_diff` falls back
/// to its syntactic rules.
pub(crate) fn typed(file: &File, smt: bool) -> (File, Option<crate::typecheck::TypeTable>) {
    let mut f = crate::fmt::Formatter::new();
    f.format_file(file);
    let src = f.finish();
    let name = "<spec>.fc";
    match crate::parse(&src, name) {
        Ok(parsed) => {
            let types = smt.then(|| crate::type_table(&src, name).ok()).flatten();
            (parsed, types)
        }
        Err(_) => (file.clone(), None),
    }
}

/// [`comparable`], re-parsed as fastC source with its types: both
/// sides of a Z3 spec comparison.
pub fn typed_comparable(sf: &SpecFile) -> (File, Option<crate::typecheck::TypeTable>) {
    typed(&comparable(sf), true)
}

/// A spec file as `spec_diff` compares it: aliases as written, and each
/// `spec fn` with its aliases expanded (base types, refinements as
/// clauses), so Z3 can model it.
pub fn comparable(sf: &SpecFile) -> File {
    let mut items = Vec::new();
    for item in &sf.file.items {
        match item {
            Item::TypeAlias(_) => items.push(item.clone()),
            // Expanded into the spec fns that use them (RFC 0023).
            Item::Fn(f) if f.is_pred() => {}
            Item::Fn(f) => {
                let mut f = f.clone();
                if let Ok(exp) = crate::specfile::expand(sf, &f) {
                    f.params = exp.params;
                    f.return_type = exp.return_type;
                    f.requires = exp.requires;
                    f.ensures = exp.ensures;
                }
                items.push(Item::Fn(f));
            }
            _ => {}
        }
    }
    File { items }
}

/// The project's entry file: `src/main.fc`, else `src/lib.fc`.
pub fn entry_file(root: &Path) -> Option<std::path::PathBuf> {
    ["src/main.fc", "src/lib.fc"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.exists())
}

/// The `spec fn`s of `specs` that no function of the project at `root`
/// implements (#213), as `(name, file)`. Implementations are found from
/// the entry file and the modules it loads, as `fastc spec check` finds
/// them. When the entry file does not parse, none are reported: the
/// build fails on it anyway.
pub fn unimplemented_specs(root: &Path, specs: &SpecSet) -> Vec<(String, String)> {
    let bindings = match entry_file(root) {
        Some(entry) => {
            let filename = entry.display().to_string();
            let Ok(source) = std::fs::read_to_string(&entry) else {
                return Vec::new();
            };
            match crate::spec_bindings(&source, &filename) {
                Ok(b) => b,
                Err(_) => return Vec::new(),
            }
        }
        None => Vec::new(),
    };
    specs
        .specs()
        .into_iter()
        .filter(|(name, _, _)| !bindings.iter().any(|b| &b.spec == name))
        .map(|(name, sf, _)| (name, sf.path.clone()))
        .collect()
}

/// One line for an unimplemented spec.
fn unimplemented_line(name: &str, file: &str) -> String {
    format!(
        "spec `{}` ({}): unimplemented: no function has `@implements({})`, so nothing has \
         to meet it",
        name, file, name
    )
}

/// Apply the gate for `fastc build` and `fastc run`: load the project's
/// specs, compare them (and the gate policy, #214) with the lock, check
/// that every spec is implemented (#213), print warnings to stderr, and
/// return the errors as one message. Nothing to do without spec files or
/// a lock. It runs before the build cache is consulted, so a cached
/// build never replays an earlier verdict.
pub fn enforce(root: &Path, cfg: &SpecsConfig) -> Result<(), String> {
    if crate::specfile::spec_paths(root).is_empty() && !root.join(LOCK_FILE).exists() {
        return Ok(());
    }
    let specs = SpecSet::load_detached(root).map_err(|e| render_error(&e))?;
    let report = check_config(root, &specs, true, cfg)?;
    let (errors, mut warnings) = report.verdict(cfg);
    // An unapproved policy (#214) does not get to relax this check.
    let policy_pending = report
        .items
        .iter()
        .any(|i| i.kind == ItemKind::Policy && i.state != State::Approved);
    let unimplemented_mode = if policy_pending {
        GateMode::Deny
    } else {
        cfg.unimplemented
    };
    let mut unimplemented = Vec::new();
    for (name, file) in unimplemented_specs(root, &specs) {
        let line = unimplemented_line(&name, &file);
        match unimplemented_mode {
            GateMode::Deny => unimplemented.push(line),
            GateMode::Warn => warnings.push(line),
        }
    }
    warnings.extend(specs.prelude_shadow_warnings());
    for w in &warnings {
        eprintln!("warning: {}", w);
    }
    let mut msg = Vec::new();
    if !errors.is_empty() {
        msg.push(format!(
            "spec changes need approval:\n  {}\n\
             A person reviews them (`fastc spec check` shows each change) and runs \
             `fastc spec approve`. Coding agents must not approve spec changes.{}{}",
            errors.join("\n  "),
            if policy_pending {
                " The gate's settings in fastc.toml ([specs], the [verification] levels, \
                 allow_unknown, solver and the ceiling of adaptive effort, [lints] \
                 misleading_contracts) are approved with the specs: \
                 changing them, relaxing in particular, needs approval too."
            } else {
                ""
            },
            if cfg.approvers.is_empty() {
                ""
            } else {
                " This project requires each approval to be signed by a listed approver's \
                 key (`[specs] approvers`)."
            }
        ));
    }
    if !unimplemented.is_empty() {
        msg.push(format!(
            "specs without an implementation:\n  {}\n\
             Add `@implements(module::name)` to the function that implements each spec. \
             (For spec-first work, the project owner can make this a warning with \
             `[specs] unimplemented = \"warn\"`, a gate setting a person approves.)",
            unimplemented.join("\n  ")
        ));
    }
    if msg.is_empty() {
        Ok(())
    } else {
        Err(msg.join("\n"))
    }
}

/// One line per diagnostic, with the file and line it belongs to.
pub fn render_error(e: &CompileError) -> String {
    match e {
        CompileError::Multiple { errors } => errors
            .iter()
            .map(render_error)
            .collect::<Vec<_>>()
            .join("\n"),
        other => render_one(other, other.file().unwrap_or("<input>")),
    }
}

/// [`render_error`] for a compilation of the entry file `entry`: a
/// diagnostic in that file (one not relocated to a module file) is named
/// by it, and each file is named relative to `base` when it is under it.
/// Each diagnostic's help follows it on a `  help:` line.
pub fn render_error_in(e: &CompileError, entry: &str, base: &Path) -> String {
    let shown = |file: &str| -> String {
        Path::new(file)
            .strip_prefix(base)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| file.to_string())
    };
    match e {
        CompileError::Multiple { errors } => errors
            .iter()
            .map(|e| render_error_in(e, entry, base))
            .collect::<Vec<_>>()
            .join("\n"),
        other => {
            let mut line = render_one(other, &shown(other.file().unwrap_or(entry)));
            if let Some(help) = miette::Diagnostic::help(other) {
                line.push_str(&format!("\n  help: {}", help));
            }
            line
        }
    }
}

/// One diagnostic as `file:line: message`.
fn render_one(other: &CompileError, file: &str) -> String {
    match other {
        other if other.file().is_none() && other.source_text().is_none_or(str::is_empty) => {
            other.to_string()
        }
        other => {
            let line = match (other.source_text(), span_start(other)) {
                (Some(src), Some(start)) if !src.is_empty() => {
                    let start = start.min(src.len());
                    src[..start].matches('\n').count() + 1
                }
                _ => 0,
            };
            if line > 0 {
                format!("{}:{}: {}", file, line, other)
            } else {
                format!("{}: {}", file, other)
            }
        }
    }
}

fn span_start(e: &CompileError) -> Option<usize> {
    match e {
        CompileError::Parse { span, .. }
        | CompileError::Resolve { span, .. }
        | CompileError::Type { span, .. }
        | CompileError::Safety { span, .. }
        | CompileError::P10 { span, .. }
        | CompileError::Verification { span, .. }
        | CompileError::Backend { span, .. } => Some(span.start),
        CompileError::Multiple { .. } => None,
    }
}

/// One implementation of a spec, as `fastc spec check` sees it.
#[derive(Debug, Clone)]
pub struct ImplCheck {
    /// `f` or `m::f`.
    pub function: String,
    /// The level its obligations are checked at.
    pub level: VerifyLevel,
    /// `proven` (every `@ensures` proven), `runtime` (some checked at
    /// runtime, which the level allows), `stub` (marked `@stub`, #268:
    /// accepted below V3) or `failing`.
    pub status: &'static str,
    /// The `@ensures` obligations that fail it: `(id, goal, status)`.
    pub blocking: Vec<(String, String, String)>,
}

/// One spec and its implementations.
#[derive(Debug, Clone)]
pub struct SpecCheck {
    /// `module::name`.
    pub name: String,
    pub file: String,
    /// Canonical source.
    pub source: String,
    pub impls: Vec<ImplCheck>,
    /// Its `@example`s, checked against the spec's contract (#180).
    pub examples: Vec<crate::examples::ExampleResult>,
}

/// The result of `fastc spec check`.
#[derive(Debug, Clone)]
pub struct ProjectCheck {
    /// The package's level.
    pub level: VerifyLevel,
    /// The entry file the implementations were found from, relative to
    /// the project root.
    pub entry: Option<String>,
    pub gate: GateReport,
    pub config: SpecsConfig,
    pub specs: Vec<SpecCheck>,
}

impl ProjectCheck {
    /// Specs nothing implements.
    pub fn unimplemented(&self) -> impl Iterator<Item = &SpecCheck> {
        self.specs.iter().filter(|s| s.impls.is_empty())
    }

    /// Every spec implemented (unless `[specs] unimplemented = "warn"`),
    /// every implementation meets its spec at its level, every example is
    /// entailed (or undecided), and the gate passes.
    pub fn passes(&self) -> bool {
        self.gate.passes(&self.config)
            && self.specs.iter().all(|s| {
                (!s.impls.is_empty() || self.config.unimplemented == GateMode::Warn)
                    && s.impls.iter().all(|i| i.status != "failing")
                    && s.examples.iter().all(|e| !e.status.is_error())
            })
    }

    /// JSON, schema `fastc.spec_check.v1`.
    pub fn to_json(&self) -> serde_json::Value {
        let specs: Vec<serde_json::Value> = self
            .specs
            .iter()
            .map(|s| {
                serde_json::json!({
                    "name": s.name,
                    "file": s.file,
                    "source": s.source,
                    "implemented": !s.impls.is_empty(),
                    "examples": s.examples.iter().map(|e| e.to_json()).collect::<Vec<_>>(),
                    "implementations": s.impls.iter().map(|i| serde_json::json!({
                        "function": i.function,
                        "level": i.level.to_string(),
                        "status": i.status,
                        "blocking": i.blocking.iter().map(|(id, goal, status)| serde_json::json!({
                            "id": id, "goal": goal, "status": status,
                        })).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::json!({
            "schema": "fastc.spec_check.v1",
            "passes": self.passes(),
            "level": self.level.to_string(),
            "entry": self.entry,
            "specs": specs,
            "gate": self.gate.to_json(&self.config),
        })
    }

    /// Markdown report.
    pub fn to_markdown(&self) -> String {
        let mut s = String::from("# Spec check\n\n");
        s.push_str(&format!(
            "{} spec{}, package level {}{}. Result: **{}**.\n\n",
            self.specs.len(),
            if self.specs.len() == 1 { "" } else { "s" },
            self.level,
            match &self.entry {
                Some(e) => format!(", implementations found from `{}`", e),
                None => ", no src/main.fc or src/lib.fc".to_string(),
            },
            if self.passes() { "pass" } else { "fail" }
        ));
        s.push_str("## Specs\n\n");
        for spec in &self.specs {
            s.push_str(&format!("### `{}` ({})\n\n", spec.name, spec.file));
            s.push_str("```\n");
            s.push_str(&spec.source);
            s.push_str("```\n\n");
            for e in &spec.examples {
                s.push_str(&format!("- {}\n", e.describe()));
            }
            if spec.impls.is_empty() {
                s.push_str("- **unimplemented**: no function has `@implements(");
                s.push_str(&spec.name);
                s.push_str(")`");
                if self.config.unimplemented == GateMode::Warn {
                    s.push_str(" (a warning: `[specs] unimplemented = \"warn\"`)");
                }
                s.push('\n');
            }
            for i in &spec.impls {
                s.push_str(&format!(
                    "- `{}` at {}: **{}**\n",
                    i.function, i.level, i.status
                ));
                for (id, goal, status) in &i.blocking {
                    s.push_str(&format!("  - {} `{}`: {}\n", id, goal, status));
                }
            }
            s.push('\n');
        }
        s.push_str("## Approval (specs.lock)\n\n");
        s.push_str(&self.gate.to_markdown(&self.config));
        s
    }
}

/// How the implementation `function` (`f` or `m::f`, as in a
/// [`crate::specfile::Binding`]) fares in `report`, proven at `level`
/// (the package's; a function's own `@verify` raises it) with
/// `allow_unknown`: `proven` when every `@ensures` is proven, `failing`
/// when one is disproved (or, at V3, not proven), else `runtime`.
pub fn impl_check(
    report: &crate::discharge::DischargeReport,
    function: &str,
    level: VerifyLevel,
    allow_unknown: bool,
) -> ImplCheck {
    let mangled = function.replace("::", "__");
    let mine: Vec<&crate::discharge::ContractObligation> = report
        .obligations
        .iter()
        .filter(|o| crate::verify::owner(o) == mangled)
        .collect();
    let level = mine.iter().map(|o| o.level).fold(level, VerifyLevel::max);
    let ensures: Vec<&&crate::discharge::ContractObligation> = mine
        .iter()
        .filter(|o| o.kind == crate::discharge::ObligationKind::Ensures)
        .collect();
    let blocks = |o: &crate::discharge::ContractObligation| match &o.status {
        crate::discharge::Status::Proven { .. } => false,
        crate::discharge::Status::Disproved { .. } => true,
        // Disproved but for a `@requires` the query left out (#386): not a
        // failure below V3, and never accepted by `allow_unknown` at V3.
        crate::discharge::Status::Unknown { .. } if o.status.is_unencoded_assumption() => {
            level == VerifyLevel::V3
        }
        crate::discharge::Status::Unknown { .. } => level == VerifyLevel::V3 && !allow_unknown,
        crate::discharge::Status::Runtime { .. } => level == VerifyLevel::V3,
    };
    // A `@stub` (#268) is unfinished: below V3 its `@ensures` are not
    // held against it (they stay runtime checks); at V3 it fails anyway.
    let stub = report.stubs.contains_key(&mangled);
    let mut blocking: Vec<(String, String, String)> = ensures
        .iter()
        .filter(|_| !stub)
        .filter(|o| blocks(o))
        .map(|o| {
            (
                o.id.clone(),
                crate::fmt::expr_to_source(&o.expr),
                crate::verify::status_word(&o.status).to_string(),
            )
        })
        .collect();
    // An unproven `@panics(never)` (#179, inherited from the spec or its
    // own) and a failing `@example` (#180) fail it at any level.
    for v in report
        .panics
        .iter()
        .filter(|v| v.function == mangled && !v.proven && !v.deferred())
    {
        for b in &v.blocking {
            blocking.push((
                b.id.clone().unwrap_or_else(|| b.kind.to_string()),
                format!("@panics(never): {} `{}`", b.kind, b.goal),
                b.status.to_string(),
            ));
        }
    }
    for e in crate::verify::failing_examples(report, allow_unknown)
        .into_iter()
        .filter(|e| e.function == mangled)
    {
        blocking.push((
            "example".to_string(),
            format!("@example({})", e.text),
            e.status.as_str().to_string(),
        ));
    }
    // A `@stub` is accepted below V3, and fails at V3.
    if stub && level == VerifyLevel::V3 {
        blocking.push(("stub".to_string(), "@stub".to_string(), "stub".to_string()));
    }
    let status = if !blocking.is_empty() {
        "failing"
    } else if stub {
        "stub"
    } else if ensures
        .iter()
        .all(|o| matches!(o.status, crate::discharge::Status::Proven { .. }))
    {
        "proven"
    } else {
        "runtime"
    };
    ImplCheck {
        function: function.to_string(),
        level,
        status,
        blocking,
    }
}

/// `fastc spec check` for the project at `root`: load and check the spec
/// files, compare them with `specs.lock`, then prove the project's entry
/// file (`req`, as `fastc prove` would) and check that every spec has an
/// implementation and every implementation meets its spec at its level:
/// no `@ensures` disproved, and at V3 every one proven.
pub fn check_project(
    root: &Path,
    req: &crate::prove::ProveRequest,
    config: SpecsConfig,
) -> Result<ProjectCheck, CompileError> {
    let specs = SpecSet::load_detached(root)?;
    let gate = check_config(root, &specs, req.smt, &config)
        .map_err(|e| CompileError::parse(e, 0..0, ""))?;
    let entry = entry_file(root);
    let mut out = ProjectCheck {
        level: VerifyLevel::V2,
        entry: entry.as_ref().map(|p| crate::specfile::relative(root, p)),
        gate,
        config,
        specs: specs
            .specs()
            .into_iter()
            .map(|(name, sf, f)| SpecCheck {
                name,
                file: sf.path.clone(),
                source: crate::specfile::canonical(&Item::Fn(f.clone())),
                impls: Vec::new(),
                examples: Vec::new(),
            })
            .collect(),
    };
    // Examples (#180): does each spec's contract entail them?
    let smt = crate::discharge::SmtBackend::detect_for(req.budget.solver())
        .with_rlimit(req.budget.rlimit());
    for sf in &specs.files {
        for e in
            crate::examples::check_spec_file(sf, req.smt.then_some(&smt), req.budget.timeout_ms())
        {
            if let Some(spec) = out.specs.iter_mut().find(|s| s.name == e.function) {
                spec.examples.push(e);
            }
        }
    }
    let Some(entry) = entry else {
        return Ok(out);
    };
    let filename = entry.display().to_string();
    let source = std::fs::read_to_string(&entry).map_err(|e| {
        CompileError::parse(format!("failed to read {}: {}", filename, e), 0..0, "")
    })?;
    let bindings = crate::spec_bindings(&source, &filename)?;
    let policy = crate::prove::policy_for(&filename, req.level);
    out.level = policy.level;
    if bindings.is_empty() {
        return Ok(out);
    }
    let report = crate::prove::prove_source(&source, &filename, req)?;
    for b in &bindings {
        let check = impl_check(&report, &b.function, policy.level, policy.allow_unknown);
        if let Some(spec) = out.specs.iter_mut().find(|s| s.name == b.spec) {
            spec.impls.push(check);
        }
    }
    Ok(out)
}

/// The text of `rel` (a path under `root`) at git revision `reference`:
/// `Ok(None)` when it did not exist there.
pub fn file_at(root: &Path, rel: &str, reference: &str) -> Result<Option<String>, String> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .map_err(|e| format!("failed to run git: {}", e))
    };
    let commit = format!("{}^{{commit}}", reference);
    if !git(&["rev-parse", "--verify", "--quiet", &commit])?
        .status
        .success()
    {
        return Err(format!(
            "`{}` is not a commit in the repository containing {}",
            reference,
            root.display()
        ));
    }
    let out = git(&["show", &format!("{}:./{}", reference, rel)])?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// The spec files (paths relative to `root`) at git revision `reference`.
pub fn spec_files_at(root: &Path, reference: &str) -> Result<Vec<String>, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "ls-tree",
            "-r",
            "--name-only",
            "--full-name",
            reference,
            "--",
        ])
        .arg(crate::specfile::SPEC_DIR)
        .output()
        .map_err(|e| format!("failed to run git: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-tree {} failed: {}",
            reference,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // `--full-name` paths are relative to the repository top; map them
    // back to `root`.
    let prefix = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-prefix"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix(prefix.as_str()).map(str::to_string))
        .filter(|l| l.ends_with(&format!(".{}", crate::specfile::SPEC_EXT)))
        .collect();
    files.sort();
    Ok(files)
}

/// One entry of `specs.lock` added, changed or dropped since a git ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockChange {
    /// `module::name`.
    pub name: String,
    /// One line for the report.
    pub line: String,
    /// The entry was dropped (its spec removed or un-approved).
    pub removed: bool,
    /// The newly approved version is weaker than the one approved at the
    /// ref (an `@ensures` no longer implied, a `@requires` tightened, a
    /// refinement widened).
    pub weakened: bool,
    /// Since 1.5 (#214): the approved gate policy changed.
    pub policy: bool,
}

impl LockChange {
    /// Under signed approvals (#209) a signed addition or a change that
    /// is not a weakening is attributable and needs no other sign-off; a
    /// removal (there is nothing to sign) or a weakening still does, and
    /// so does any change to the gate policy (#214), which decides what
    /// the gate and the signatures are worth.
    pub fn needs_signoff(&self, signed_approvals: bool) -> bool {
        !signed_approvals || self.removed || self.weakened || self.policy
    }
}

/// What `specs.lock` approves now that it did not at `reference`: one
/// line per added, changed or dropped entry. Empty when the lock is
/// unchanged. For `fastc spec check --since`, so CI can require a human
/// sign-off on a change that approves spec changes.
pub fn approvals_since(root: &Path, reference: &str) -> Result<Vec<String>, String> {
    Ok(lock_changes_since(root, reference, None, false)?
        .into_iter()
        .map(|c| c.line)
        .collect())
}

/// [`approvals_since`], with each change classified. With `specs` (the
/// current spec files), a changed entry is compared with the version
/// approved at `reference` and flagged when it is weaker (Z3 decides
/// when `smt` is set and it is on `PATH`).
pub fn lock_changes_since(
    root: &Path,
    reference: &str,
    specs: Option<&SpecSet>,
    smt: bool,
) -> Result<Vec<LockChange>, String> {
    let old = match file_at(root, LOCK_FILE, reference)? {
        Some(text) => Lock::parse(&text)
            .map_err(|e| format!("{} at {} is not valid: {}", LOCK_FILE, reference, e))?,
        None => Lock::default(),
    };
    let new = Lock::read(root)?.unwrap_or_default();
    let smt = smt && crate::discharge::SmtBackend::detect().is_available();
    let mut out = Vec::new();
    for e in &new.entries {
        match old.get(&e.name) {
            None => out.push(LockChange {
                name: e.name.clone(),
                line: format!("`{}` approved ({})", e.name, e.file),
                removed: false,
                weakened: false,
                policy: false,
            }),
            Some(o) if o.hash != e.hash || o.source != e.source => {
                let weakened = match specs {
                    // The current item is compared with the version
                    // approved at the ref; the gate has already checked
                    // that the current item is the one approved now.
                    Some(specs) => !weakenings(&old, o, specs, smt).is_empty(),
                    None => false,
                };
                out.push(LockChange {
                    name: e.name.clone(),
                    line: format!(
                        "`{}` re-approved with a new version{} ({})",
                        e.name,
                        if weakened { " that is weaker" } else { "" },
                        e.file
                    ),
                    removed: false,
                    weakened,
                    policy: false,
                })
            }
            Some(_) => {}
        }
    }
    for o in &old.entries {
        if new.get(&o.name).is_none() {
            out.push(LockChange {
                name: o.name.clone(),
                line: format!("`{}` removed from {} ({})", o.name, LOCK_FILE, o.file),
                removed: true,
                weakened: false,
                policy: false,
            });
        }
    }
    // #214: the approved gate policy.
    let source = |l: &Lock| {
        l.policy
            .as_ref()
            .map(|p| (p.hash.clone(), p.source.clone()))
    };
    if source(&old) != source(&new) {
        let read = |l: &Lock| {
            l.policy
                .as_ref()
                .map_or(Ok(GatePolicy::default()), |p| GatePolicy::parse(&p.source))
        };
        let changes = match (read(&old), read(&new)) {
            (Ok(o), Ok(n)) => n.changes_from(&o),
            _ => Vec::new(),
        };
        let weakened = changes.iter().any(|c| c.relaxed);
        let what: Vec<String> = changes.into_iter().map(|c| c.line).collect();
        out.push(LockChange {
            name: POLICY.to_string(),
            line: format!(
                "the gate's settings (`[policy]`, {}) re-approved{}{}",
                POLICY_FILE,
                if weakened { ", relaxed" } else { "" },
                if what.is_empty() {
                    String::new()
                } else {
                    format!(": {}", what.join("; "))
                }
            ),
            removed: false,
            weakened,
            policy: true,
        });
    }
    Ok(out)
}

/// The gate policy of `fastc.toml` at git revision `reference` (the
/// default one when it had no fastc.toml).
pub fn policy_at(root: &Path, reference: &str) -> Result<GatePolicy, String> {
    match file_at(root, POLICY_FILE, reference)? {
        Some(text) => GatePolicy::from_manifest_text(&text)
            .map_err(|e| format!("{} at {} is not valid: {}", POLICY_FILE, reference, e)),
        None => Ok(GatePolicy::default()),
    }
}

/// For `fastc spec check --since` (#214): how the gate settings in
/// `fastc.toml` changed since `reference`, one line per setting; empty
/// when they did not.
pub fn policy_changes_since(root: &Path, reference: &str) -> Result<Vec<PolicyChange>, String> {
    let old = policy_at(root, reference)?;
    let new = GatePolicy::load(root)?;
    Ok(new.changes_from(&old))
}

/// The `[specs] approvers` of `fastc.toml` at git revision `reference`
/// (empty when it lists none, or had no fastc.toml).
pub fn approvers_at(root: &Path, reference: &str) -> Result<Vec<String>, String> {
    let Some(text) = file_at(root, "fastc.toml", reference)? else {
        return Ok(Vec::new());
    };
    let value: toml::Value = toml::from_str(&text)
        .map_err(|e| format!("fastc.toml at {} is not valid: {}", reference, e))?;
    let Some(list) = value.get("specs").and_then(|s| s.get("approvers")) else {
        return Ok(Vec::new());
    };
    let arr = list.as_array().ok_or_else(|| {
        format!(
            "fastc.toml at {}: [specs] approvers is not a list",
            reference
        )
    })?;
    arr.iter()
        .map(|v| {
            v.as_str().map(str::to_string).ok_or_else(|| {
                format!(
                    "fastc.toml at {}: [specs] approvers has a non-string entry",
                    reference
                )
            })
        })
        .collect()
}

/// A spec file prepared for `fastc diff` (#62): its `spec fn`s with
/// their aliases expanded into contract clauses, as an ordinary file of
/// functions, and the types Z3 needs (when it typechecks).
pub fn diff_input(
    source: &str,
    filename: &str,
) -> Result<(File, Option<crate::typecheck::TypeTable>), CompileError> {
    let file = crate::specfile::parse(source, filename)?;
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spec")
        .to_string();
    let sf = SpecFile {
        path: filename.to_string(),
        module: vec![stem],
        file,
        text: source.to_string(),
    };
    Ok(typed(&comparable(&sf), true))
}
