//! Attributable spec approvals (#209, RFC 0009).
//!
//! `specs.lock` records which version of each spec item is approved
//! (#62), but its hashes are plain SHA-256: anything that can run
//! `fastc spec approve --yes`, or edit the file, can approve. When a
//! project lists its approvers in `fastc.toml`,
//!
//! ```toml
//! [specs]
//! approvers = [
//!     "alice@example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA...",
//! ]
//! ```
//!
//! every lock entry must also carry `approved_by` (an identity) and
//! `signature`, an SSH signature by that identity's key over the entry
//! ([`message`]), in the [`NAMESPACE`] namespace. Each approver line has
//! the format of an OpenSSH `allowed_signers` file (the one git uses for
//! SSH-signed commits): principal, optional options, key type, key.
//! Signing and verification use `ssh-keygen -Y sign` / `-Y verify`
//! (OpenSSH 8.2 or later), so no network and no new key infrastructure
//! is needed. Verification fails closed: an entry is attested only when
//! `ssh-keygen` reports a good signature by a listed principal.
//!
//! This makes an approval attributable to a key, not to a person: a key
//! the coding agent can use (an unlocked file, a loaded `ssh-agent`) is a
//! key the agent can approve with. A FIDO key (`ed25519-sk`), which needs
//! a touch for every signature, or a key held only by a CI workflow
//! gated on a maintainer label, keeps signing out of the agent's reach.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The SSH signature namespace of spec approvals. A signature made for
/// git commits or another tool (another namespace) does not verify.
pub const NAMESPACE: &str = "fastc-spec-approval";

/// What is signed for one lock entry: its name, kind, file and hash,
/// and the approver's identity. The source is covered by the hash.
pub fn message(name: &str, kind: &str, file: &str, hash: &str, approver: &str) -> String {
    format!(
        "fastc spec approval v1\nitem: {}\nkind: {}\nfile: {}\nhash: {}\napprover: {}\n",
        name, kind, file, hash, approver
    )
}

/// The `[specs] approvers` list: one OpenSSH `allowed_signers` line per
/// key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approvers {
    lines: Vec<String>,
}

/// Key types `ssh-keygen` signs with.
const KEY_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

impl Approvers {
    /// Check each line has a principal and a public key.
    pub fn new(lines: &[String]) -> Result<Approvers, String> {
        let mut out = Vec::new();
        for (i, raw) in lines.iter().enumerate() {
            let line = raw.trim();
            if line.contains('\n') || line.contains('\r') {
                return Err(format!("approvers[{}]: one key per line", i));
            }
            let words: Vec<&str> = line.split_whitespace().collect();
            let key_at = words.iter().position(|w| KEY_TYPES.contains(w));
            match key_at {
                Some(k) if k >= 1 && k + 1 < words.len() => out.push(line.to_string()),
                _ => {
                    return Err(format!(
                        "approvers[{}]: expected `<identity> <key type> <public key>` \
                         (an OpenSSH allowed_signers line), got `{}`",
                        i, line
                    ));
                }
            }
        }
        Ok(Approvers { lines: out })
    }

    /// No approvers: signatures are not required.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The principal (identity pattern) of each line, in order.
    pub fn principals(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|l| l.split_whitespace().next())
            .map(str::to_string)
            .collect()
    }

    /// The lines as an `allowed_signers` file.
    fn file_text(&self) -> String {
        let mut s = String::new();
        for l in &self.lines {
            s.push_str(l);
            s.push('\n');
        }
        s
    }
}

/// Whether one lock entry's approval is attributable to a listed
/// approver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attestation {
    /// `ssh-keygen` verified the signature for this listed identity.
    Valid { approver: String },
    /// No `approved_by` or no `signature`.
    Unsigned,
    /// The signature does not verify for `approver` with any listed key:
    /// the identity is not listed, the key is not that identity's, or
    /// the entry changed after it was signed.
    Rejected { approver: String, detail: String },
    /// Verification could not run (no `ssh-keygen`): fails closed.
    Unavailable { detail: String },
}

impl Attestation {
    /// `valid`, `unsigned`, `rejected`, `unavailable`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Attestation::Valid { .. } => "valid",
            Attestation::Unsigned => "unsigned",
            Attestation::Rejected { .. } => "rejected",
            Attestation::Unavailable { .. } => "unavailable",
        }
    }

    pub fn is_valid(&self) -> bool {
        matches!(self, Attestation::Valid { .. })
    }

    /// Why it is not valid, in one line.
    pub fn explanation(&self) -> String {
        match self {
            Attestation::Valid { approver } => format!("approved by {}", approver),
            Attestation::Unsigned => "approved without a signature; this project requires \
                 approvals signed by a key in `[specs] approvers`"
                .to_string(),
            Attestation::Rejected { approver, detail } => format!(
                "the approval by `{}` is not signed by a key listed for that identity in \
                 `[specs] approvers` ({})",
                approver, detail
            ),
            Attestation::Unavailable { detail } => format!(
                "the approval's signature could not be checked ({}); install OpenSSH 8.2 or \
                 later (`ssh-keygen`)",
                detail
            ),
        }
    }
}

/// The `ssh-keygen` to run: `FASTC_SSH_KEYGEN` or `ssh-keygen` on `PATH`.
fn ssh_keygen() -> PathBuf {
    std::env::var_os("FASTC_SSH_KEYGEN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ssh-keygen"))
}

/// A private temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "fastc-approval-{}-{}-{}",
            std::process::id(),
            nanos,
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir)
            .map_err(|e| format!("failed to create {}: {}", dir.display(), e))?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `ssh-keygen args` with `stdin`; (success, stdout, stderr).
fn run(args: &[&std::ffi::OsStr], stdin: &str) -> Result<(bool, String, String), String> {
    let mut child = Command::new(ssh_keygen())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run ssh-keygen: {}", e))?;
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(stdin.as_bytes())
            .map_err(|e| format!("failed to write to ssh-keygen: {}", e))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("ssh-keygen failed: {}", e))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

/// Sign `msg` with `key` (a private key file, or a public key whose
/// private half is in `ssh-agent`). Returns the armored signature.
pub fn sign(key: &Path, msg: &str) -> Result<String, String> {
    let (ok, out, err) = run(
        &[
            "-Y".as_ref(),
            "sign".as_ref(),
            "-n".as_ref(),
            NAMESPACE.as_ref(),
            "-f".as_ref(),
            key.as_os_str(),
        ],
        msg,
    )?;
    if !ok || !out.contains("BEGIN SSH SIGNATURE") {
        return Err(format!(
            "ssh-keygen could not sign with {}: {}",
            key.display(),
            if err.is_empty() { "no signature" } else { &err }
        ));
    }
    Ok(out)
}

/// Is `signature` a good signature of `msg` by `approver`, with a key
/// `approvers` lists for that identity?
pub fn verify(approvers: &Approvers, approver: &str, msg: &str, signature: &str) -> Attestation {
    let rejected = |detail: String| Attestation::Rejected {
        approver: approver.to_string(),
        detail,
    };
    if approver.is_empty() || approver.chars().any(char::is_whitespace) {
        return rejected("not a valid identity".to_string());
    }
    let dir = match TempDir::new() {
        Ok(d) => d,
        Err(detail) => return Attestation::Unavailable { detail },
    };
    let signers = dir.0.join("allowed_signers");
    let sig = dir.0.join("approval.sig");
    if let Err(e) = std::fs::write(&signers, approvers.file_text())
        .and_then(|_| std::fs::write(&sig, signature))
    {
        return Attestation::Unavailable {
            detail: e.to_string(),
        };
    }
    match run(
        &[
            "-Y".as_ref(),
            "verify".as_ref(),
            "-f".as_ref(),
            signers.as_os_str(),
            "-I".as_ref(),
            approver.as_ref(),
            "-n".as_ref(),
            NAMESPACE.as_ref(),
            "-s".as_ref(),
            sig.as_os_str(),
        ],
        msg,
    ) {
        Ok((true, out, _)) if out.contains("Good") => Attestation::Valid {
            approver: approver.to_string(),
        },
        Ok((_, out, err)) => {
            let detail = format!("{} {}", out.trim(), err);
            let detail = detail
                .trim()
                .replace(&dir.0.display().to_string(), "<tmp>")
                .lines()
                .next()
                .unwrap_or("signature rejected")
                .to_string();
            rejected(if detail.is_empty() {
                "signature rejected".to_string()
            } else {
                detail
            })
        }
        Err(detail) => Attestation::Unavailable { detail },
    }
}

/// `git config <key>` in `root`, if set.
pub fn git_config(root: &Path, key: &str) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["config", "--get", key])
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// The signing key git uses for SSH-signed commits (`gpg.format = ssh`
/// and `user.signingkey`), if any. A `key::` literal is not supported.
pub fn git_signing_key(root: &Path) -> Option<PathBuf> {
    if git_config(root, "gpg.format").as_deref() != Some("ssh") {
        return None;
    }
    let key = git_config(root, "user.signingkey")?;
    if key.starts_with("key::") {
        return None;
    }
    let path = match key.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => PathBuf::from(key),
    };
    Some(path)
}
