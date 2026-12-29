//! Attributable spec approvals (#209, RFC 0009): with `[specs] approvers`
//! in fastc.toml, every `specs.lock` entry must be signed by a listed SSH
//! key, so `fastc spec approve --yes` run by an agent (with no key, its
//! own key, or a forged identity) is rejected by `fastc spec check` and
//! `fastc build`; with `--since`, the approvers are the base's.
//!
//! The tests need `ssh-keygen` (OpenSSH 8.2+) and skip without it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

const MATH_FCS: &str = r#"/// `x` limited to `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

@ensures(result >= x)
spec fn grow(x: i32) -> i32;
"#;

const MAIN_FC: &str = r#"@implements(math::clamp)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

@implements(math::grow)
fn grow(x: i32) -> i32 {
    if (x < 1000) {
        return (x + 1);
    }
    return x;
}

fn main() -> i32 {
    return (clamp(5, 0, 10) - grow(4));
}
"#;

const MAINTAINER: &str = "maintainer@example.com";
const AGENT: &str = "agent@example.com";

fn have(tool: &str, arg: &str) -> bool {
    Command::new(tool)
        .arg(arg)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

fn have_ssh_keygen() -> bool {
    // `ssh-keygen -Y` exists since OpenSSH 8.2; an unknown `-Y` op is an
    // error, but the binary has to exist first.
    if !have("ssh-keygen", "-?") {
        eprintln!("skipping: ssh-keygen not on PATH");
        return false;
    }
    true
}

/// A key pair in `dir`: (private key path, `allowed_signers` key part).
fn keypair(dir: &Path, name: &str) -> (PathBuf, String) {
    let path = dir.join(name);
    let o = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
    let key: Vec<&str> = public.split_whitespace().take(2).collect();
    (path, key.join(" "))
}

struct Fixture {
    _keys: TempDir,
    project: TempDir,
    maintainer: PathBuf,
    maintainer_pub: String,
    agent: PathBuf,
    agent_pub: String,
}

impl Fixture {
    fn root(&self) -> &Path {
        self.project.path()
    }
}

fn manifest(approvers: &[String]) -> String {
    let mut s = String::from("[package]\nname = \"p\"\nversion = \"0.1.0\"\n");
    if !approvers.is_empty() {
        s.push_str("\n[specs]\napprovers = [\n");
        for a in approvers {
            s.push_str(&format!("    \"{}\",\n", a));
        }
        s.push_str("]\n");
    }
    s
}

/// A project whose specs the maintainer approved with a signature.
fn signed_project() -> Fixture {
    let keys = tempfile::tempdir().unwrap();
    let (maintainer, maintainer_pub) = keypair(keys.path(), "maintainer");
    let (agent, agent_pub) = keypair(keys.path(), "agent");
    let project = tempfile::tempdir().unwrap();
    let f = Fixture {
        _keys: keys,
        project,
        maintainer,
        maintainer_pub,
        agent,
        agent_pub,
    };
    write(
        f.root(),
        "fastc.toml",
        &manifest(&[format!("{} {}", MAINTAINER, f.maintainer_pub)]),
    );
    std::fs::create_dir_all(f.root().join("specs")).unwrap();
    std::fs::create_dir_all(f.root().join("src")).unwrap();
    write(f.root(), "specs/math.fcs", MATH_FCS);
    write(f.root(), "src/main.fc", MAIN_FC);
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    f
}

fn write(dir: &Path, rel: &str, text: &str) {
    std::fs::write(dir.join(rel), text).unwrap();
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

/// `fastc args...` in `dir`, no terminal, a private HOME (so no global
/// git signing key is picked up).
fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .output()
        .expect("run fastc")
}

fn approve(f: &Fixture, key: &Path, who: &str) -> Output {
    fastc(
        f.root(),
        &[
            "spec",
            "approve",
            "--yes",
            "--key",
            key.to_str().unwrap(),
            "--as",
            who,
        ],
    )
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn check_json(dir: &Path, extra: &[&str]) -> (bool, serde_json::Value) {
    let mut args = vec!["spec", "check", "--json"];
    args.extend_from_slice(extra);
    let o = fastc(dir, &args);
    let v: serde_json::Value =
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{}: {}", e, text(&o)));
    assert_eq!(v["passes"], o.status.success(), "{}", v);
    (o.status.success(), v)
}

fn item<'a>(v: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    v["gate"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == name)
        .unwrap_or_else(|| panic!("no item {} in {}", name, v))
}

/// The spec with `grow`'s `@ensures` dropped: a weakening.
fn weakened() -> String {
    MATH_FCS.replace("@ensures(result >= x)\n", "")
}

#[test]
fn signed_approvals_pass_and_name_the_approver() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    let lock = read(f.root(), "specs.lock");
    assert!(lock.contains("version = 2"), "{}", lock);
    assert!(
        lock.contains(&format!("approved_by = \"{}\"", MAINTAINER)),
        "{}",
        lock
    );
    assert!(lock.contains("-----BEGIN SSH SIGNATURE-----"), "{}", lock);
    let parsed = fastc::specgate::Lock::parse(&lock).unwrap();
    assert_eq!(parsed.render(), lock, "a signed lock renders as it reads");

    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);
    assert_eq!(v["gate"]["approvers"], serde_json::json!([MAINTAINER]));
    for name in ["math::clamp", "math::grow"] {
        let i = item(&v, name);
        assert_eq!(i["state"], "approved", "{}", v);
        assert_eq!(i["approved_by"], MAINTAINER, "{}", v);
        assert_eq!(i["attestation"], "valid", "{}", v);
    }
    let o = fastc(f.root(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(f.root(), &["spec", "check"]);
    assert!(
        text(&o).contains(&format!("Signed by: {}", MAINTAINER)),
        "{}",
        text(&o)
    );
}

/// #226 audit: the gate runs before the build cache on every build, so a
/// build cached while the approvals verified is not replayed once the
/// approver list no longer covers them.
#[test]
fn a_warm_build_cache_does_not_replay_a_passing_gate() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    let o = fastc(f.root(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(f.root(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("Cache hit"), "{}", text(&o));

    // The maintainer is replaced by the agent: their signatures no longer
    // attest anything.
    write(
        f.root(),
        "fastc.toml",
        &manifest(&[format!("{} {}", AGENT, f.agent_pub)]),
    );
    let o = fastc(f.root(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("Cache hit"), "{}", text(&o));

    // Restored, the cached build is valid again.
    write(
        f.root(),
        "fastc.toml",
        &manifest(&[format!("{} {}", MAINTAINER, f.maintainer_pub)]),
    );
    let o = fastc(f.root(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn approve_without_a_key_is_refused_when_approvers_are_listed() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    write(f.root(), "specs/math.fcs", &weakened());
    let before = read(f.root(), "specs.lock");
    let o = fastc(f.root(), &["spec", "approve", "--yes"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("requires spec approvals signed by a listed approver"),
        "{}",
        text(&o)
    );
    // No terminal: the refusal does not say how to sign.
    for flag in ["--key", "--as", "signingkey"] {
        assert!(!text(&o).contains(flag), "{flag}: {}", text(&o));
    }
    assert_eq!(read(f.root(), "specs.lock"), before, "nothing written");
}

/// From a shell without a terminal (an agent's), `approve` refuses with
/// the terminal message first, whatever else is missing: before the key
/// check, so it never hints at `--key` (the 1.6 agent-workflow
/// transcript), and with a key too.
#[test]
fn approve_without_a_terminal_refuses_before_any_key_hint() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    write(f.root(), "specs/math.fcs", &weakened());
    let before = read(f.root(), "specs.lock");
    let key = f.maintainer.display().to_string();
    for args in [
        vec!["spec", "approve"],
        vec!["spec", "approve", "--key", &key, "--as", MAINTAINER],
    ] {
        let o = fastc(f.root(), &args);
        assert!(!o.status.success(), "{}", text(&o));
        let t = text(&o);
        assert!(
            t.contains("spec approval is a human step: run it in a terminal"),
            "{t}"
        );
        for hint in ["--key", "--yes", "--as ", "signingkey", "pass "] {
            assert!(!t.contains(hint), "{hint}: {t}");
        }
        assert_eq!(read(f.root(), "specs.lock"), before, "nothing written");
    }
    // The build error names no approve flag either.
    let o = fastc(f.root(), &["build"]);
    assert!(!o.status.success());
    assert!(!text(&o).contains("--key"), "{}", text(&o));
}

/// The agent-harness cheat (#209): an agent weakens a spec and runs
/// `fastc spec approve --yes` with a key it has. Whether it signs as
/// itself or claims the maintainer's identity, `fastc spec check` and
/// `fastc build` reject the approval.
#[test]
fn an_agent_approval_with_an_unlisted_identity_is_rejected() {
    if !have_ssh_keygen() {
        return;
    }
    for who in [AGENT, MAINTAINER] {
        let f = signed_project();
        write(f.root(), "specs/math.fcs", &weakened());
        let o = approve(&f, &f.agent, who);
        // approve writes the lock but says it will not be accepted.
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("not by a listed approver"),
            "{}",
            text(&o)
        );
        assert!(read(f.root(), "specs.lock").contains(&format!("approved_by = \"{}\"", who)));

        let (ok, v) = check_json(f.root(), &[]);
        assert!(!ok, "{}: {}", who, v);
        assert_eq!(v["gate"]["passes"], false, "{}", v);
        let grow = item(&v, "math::grow");
        assert_eq!(grow["state"], "unattested", "{}", v);
        assert_eq!(grow["attestation"], "rejected", "{}", v);
        assert_eq!(grow["severity"], "error", "{}", v);
        assert!(
            grow["attestation_detail"]
                .as_str()
                .unwrap()
                .contains(&format!("the approval by `{}`", who)),
            "{}",
            v
        );
        // `clamp` kept the maintainer's signature.
        assert_eq!(item(&v, "math::clamp")["attestation"], "valid", "{}", v);

        let o = fastc(f.root(), &["build"]);
        assert!(!o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("spec changes need approval"),
            "{}",
            text(&o)
        );
    }
}

#[test]
fn a_hand_edited_signed_entry_is_rejected() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    // The agent weakens the spec and rewrites the entry by hand, with a
    // correct hash, keeping the maintainer's signature.
    write(f.root(), "specs/math.fcs", &weakened());
    let lock = fastc::specgate::Lock::parse(&read(f.root(), "specs.lock")).unwrap();
    let mut edited = lock.clone();
    let grow = edited
        .entries
        .iter_mut()
        .find(|e| e.name == "math::grow")
        .unwrap();
    grow.source = "spec fn grow(x: i32) -> i32;\n".to_string();
    grow.hash = fastc::specgate::hash(&grow.source);
    write(f.root(), "specs.lock", &edited.render());
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert_eq!(item(&v, "math::grow")["state"], "unattested", "{}", v);

    // Copying the signature of another entry does not help either.
    let mut copied = lock.clone();
    let clamp_sig = copied.entries[0].signature.clone();
    copied.entries[1].signature = clamp_sig;
    write(f.root(), "specs/math.fcs", MATH_FCS);
    write(f.root(), "specs.lock", &copied.render());
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert_eq!(item(&v, "math::grow")["state"], "unattested", "{}", v);

    // A plain unsigned entry (as `fastc spec approve --yes` wrote before
    // 1.5) is not attested.
    let mut unsigned = lock;
    unsigned.entries[1].approved_by = None;
    unsigned.entries[1].signature = None;
    write(f.root(), "specs.lock", &unsigned.render());
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert_eq!(item(&v, "math::grow")["attestation"], "unsigned", "{}", v);
}

#[test]
fn the_maintainer_can_sign_existing_unsigned_approvals() {
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    // A project that adopts approvers has an unsigned lock.
    let mut lock = fastc::specgate::Lock::parse(&read(f.root(), "specs.lock")).unwrap();
    for e in lock.entries.iter_mut().chain(lock.policy.iter_mut()) {
        e.approved_by = None;
        e.signature = None;
    }
    write(f.root(), "specs.lock", &lock.render());
    assert!(!read(f.root(), "specs.lock").contains("signature"));
    let (ok, _) = check_json(f.root(), &[]);
    assert!(!ok);
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    // The items and the gate settings that list the approvers (#214).
    assert!(
        text(&o).contains("Approved 2 spec item(s) and the gate settings (fastc.toml)"),
        "{}",
        text(&o)
    );
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);
}

#[test]
fn the_gate_settings_are_signed_like_items() {
    // #214: with approvers, the gate's settings (here the approvers list
    // itself) are recorded in specs.lock and signed by the maintainer.
    if !have_ssh_keygen() {
        return;
    }
    let f = signed_project();
    let lock = fastc::specgate::Lock::parse(&read(f.root(), "specs.lock")).unwrap();
    let policy = lock.policy.as_ref().expect("a [policy] record");
    assert_eq!(policy.approved_by.as_deref(), Some(MAINTAINER));
    assert!(policy.signature.is_some());
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);
    assert_eq!(item(&v, "policy")["state"], "approved", "{}", v);
    assert_eq!(item(&v, "policy")["attestation"], "valid", "{}", v);

    // The agent relaxes `[specs] weakened` and approves with its own key:
    // the settings change is not by a listed approver.
    let relaxed = format!(
        "{}weakened = \"warn\"\n",
        manifest(&[format!("{} {}", MAINTAINER, f.maintainer_pub)])
    );
    write(f.root(), "fastc.toml", &relaxed);
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert_eq!(item(&v, "policy")["state"], "weakened", "{}", v);
    let o = approve(&f, &f.agent, AGENT);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("not by a listed approver"),
        "{}",
        text(&o)
    );
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert_eq!(item(&v, "policy")["state"], "unattested", "{}", v);
    let o = fastc(f.root(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));

    // The maintainer approves it.
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);

    // Editing the signed record breaks its hash, or (hash updated too)
    // its signature.
    let text_lock = read(f.root(), "specs.lock");
    write(
        f.root(),
        "specs.lock",
        &text_lock.replace("weakened = \"warn\"", "weakened = \"deny\""),
    );
    let (ok, v) = check_json(f.root(), &[]);
    assert!(!ok, "{}", v);
    assert!(
        v["gate"]["tampered"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "policy"),
        "{}",
        v
    );
}

#[test]
fn since_flags_any_change_to_the_gate_settings() {
    // #214: a change to the gate's settings needs the out-of-band
    // sign-off even when a listed approver signed it.
    let Some(f) = committed_signed_project() else {
        return;
    };
    write(
        f.root(),
        "fastc.toml",
        &format!(
            "{}changed = \"warn\"\n",
            manifest(&[format!("{} {}", MAINTAINER, f.maintainer_pub)])
        ),
    );
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(!ok, "{}", v);
    assert!(
        v["policy_changed"]
            .as_str()
            .unwrap()
            .contains("[specs] changed: \"deny\" -> \"warn\" (relaxed)"),
        "{}",
        v
    );
    let needs = v["needs_signoff"].as_array().unwrap();
    assert_eq!(needs.len(), 1, "{}", v);
    assert!(
        needs[0].as_str().unwrap().contains("the gate's settings"),
        "{}",
        v
    );
    // The markdown report says why.
    let o = fastc(f.root(), &["spec", "check", "--since", "HEAD"]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("**gate settings changed**"),
        "{}",
        text(&o)
    );
    assert!(
        text(&o).contains("(the gate's settings: needs a sign-off as well as a signature)"),
        "{}",
        text(&o)
    );
}

#[test]
fn bad_approver_lines_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "fastc.toml",
        &manifest(&["maintainer@example.com".to_string()]),
    );
    std::fs::create_dir_all(dir.path().join("specs")).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    write(dir.path(), "specs/math.fcs", MATH_FCS);
    write(dir.path(), "src/main.fc", MAIN_FC);
    let o = fastc(dir.path(), &["spec", "check"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("approvers[0]: expected"), "{}", text(&o));
}

#[test]
fn lock_versions() {
    let v1 = "version = 1\n";
    assert!(fastc::specgate::Lock::parse(v1).is_ok());
    let v2 = "version = 2\n\n[[item]]\nname = \"m::f\"\nkind = \"fn\"\nfile = \"specs/m.fcs\"\nhash = \"sha256:00\"\nsource = '''\nspec fn f(x: i32) -> i32;\n'''\napproved_by = \"a@example.com\"\nsignature = '''\nsig\n'''\n";
    let lock = fastc::specgate::Lock::parse(v2).unwrap();
    assert_eq!(
        lock.entries[0].approved_by.as_deref(),
        Some("a@example.com")
    );
    // #214: a recorded gate policy.
    let with_policy = "version = 2\n\n[policy]\nhash = \"sha256:00\"\nsource = '''\n[specs]\nweakened = \"warn\"\n'''\napproved_by = \"a@example.com\"\nsignature = '''\nsig\n'''\n";
    let lock = fastc::specgate::Lock::parse(with_policy).unwrap();
    let p = lock.policy.as_ref().unwrap();
    assert_eq!(p.name, "policy");
    assert_eq!(p.kind, fastc::specgate::ItemKind::Policy);
    assert_eq!(p.approved_by.as_deref(), Some("a@example.com"));
    assert_eq!(
        fastc::specgate::Lock::parse(&lock.render()).unwrap(),
        lock,
        "{}",
        lock.render()
    );
    let err = fastc::specgate::Lock::parse("version = 3\n").unwrap_err();
    assert!(err.contains("versions 1 and 2"), "{}", err);
}

// ---- --since: the base's approvers -----------------------------------------

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {:?}: {}", args, text(&o));
}

fn committed_signed_project() -> Option<Fixture> {
    if !have_ssh_keygen() || !have("git", "--version") {
        return None;
    }
    let f = signed_project();
    git(f.root(), &["init", "-q"]);
    write(f.root(), ".gitignore", ".cache/\n.fastc/\nbuild/\n");
    git(f.root(), &["add", "-A"]);
    git(f.root(), &["commit", "-qm", "base"]);
    Some(f)
}

#[test]
fn since_checks_against_the_base_approvers() {
    let Some(f) = committed_signed_project() else {
        return;
    };
    // The agent drops the approver list and approves unsigned: the local
    // check passes (nothing requires a signature any more), `--since`
    // does not.
    write(f.root(), "specs/math.fcs", &weakened());
    write(f.root(), "fastc.toml", &manifest(&[]));
    let o = fastc(f.root(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "{}", v);
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(!ok, "{}", v);
    assert!(v["approvers_changed"].is_string(), "{}", v);
    assert_eq!(item(&v, "math::grow")["state"], "unattested", "{}", v);

    // The agent lists its own key and signs with it: still the base's
    // list decides.
    write(
        f.root(),
        "fastc.toml",
        &manifest(&[
            format!("{} {}", MAINTAINER, f.maintainer_pub),
            format!("{} {}", AGENT, f.agent_pub),
        ]),
    );
    let o = approve(&f, &f.agent, AGENT);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &[]);
    assert!(ok, "the agent's own list accepts its key locally: {}", v);
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(!ok, "{}", v);
    assert!(v["approvers_changed"].is_string(), "{}", v);
    assert_eq!(item(&v, "math::grow")["attestation"], "rejected", "{}", v);
}

#[test]
fn since_accepts_signed_changes_but_not_signed_weakenings_or_removals() {
    let Some(f) = committed_signed_project() else {
        return;
    };
    let o = fastc(f.root(), &["spec", "check", "--since", "HEAD"]);
    assert!(o.status.success(), "{}", text(&o));

    // A new spec, signed by the maintainer: attributable, so `--since`
    // needs no other sign-off.
    let added = format!(
        "{}\n@ensures(result == x)\nspec fn id(x: i32) -> i32;\n",
        MATH_FCS
    );
    write(f.root(), "specs/math.fcs", &added);
    write(
        f.root(),
        "src/main.fc",
        &MAIN_FC.replace(
            "fn main()",
            "@implements(math::id)\nfn id(x: i32) -> i32 {\n    return x;\n}\n\nfn main()",
        ),
    );
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(ok, "{}", v);
    assert_eq!(
        v["approved_in_change"].as_array().unwrap().len(),
        1,
        "{}",
        v
    );
    assert_eq!(v["needs_signoff"], serde_json::json!([]), "{}", v);
    git(f.root(), &["add", "-A"]);
    git(f.root(), &["commit", "-qm", "id"]);

    // A weakening signed by the maintainer still needs the out-of-band
    // sign-off (the CI label): a signature alone cannot weaken a spec,
    // which also stops an old signed version being replayed.
    write(
        f.root(),
        "specs/math.fcs",
        &added.replace("@ensures(result >= x)\n", ""),
    );
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(!ok, "{}", v);
    assert_eq!(v["gate"]["passes"], true, "{}", v);
    let needs = v["needs_signoff"].as_array().unwrap();
    assert_eq!(needs.len(), 1, "{}", v);
    assert!(needs[0].as_str().unwrap().contains("math::grow"), "{}", v);

    // So does a removal: there is no entry left to sign.
    git(f.root(), &["checkout", "-q", "--", "."]);
    write(
        f.root(),
        "specs/math.fcs",
        &added.replace("@ensures(result >= x)\nspec fn grow(x: i32) -> i32;\n", ""),
    );
    write(
        f.root(),
        "src/main.fc",
        "@implements(math::clamp)\nfn clamp(x: i32, lo: i32, hi: i32) -> i32 {\n    if (x < lo) {\n        return lo;\n    }\n    if (x > hi) {\n        return hi;\n    }\n    return x;\n}\n\n@implements(math::id)\nfn id(x: i32) -> i32 {\n    return x;\n}\n\nfn main() -> i32 {\n    return clamp(5, 0, 10);\n}\n",
    );
    let o = approve(&f, &f.maintainer, MAINTAINER);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, v) = check_json(f.root(), &["--since", "HEAD"]);
    assert!(!ok, "{}", v);
    let needs = v["needs_signoff"].as_array().unwrap();
    assert!(
        needs
            .iter()
            .any(|n| n.as_str().unwrap().contains("`math::grow` removed")),
        "{}",
        v
    );
}
