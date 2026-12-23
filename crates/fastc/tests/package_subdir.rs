//! Packages in a subdirectory of a git repository (#65, #100): one
//! repository holding several packages, one per directory, as
//! `fastc-lang/fastc-core` does (`packages/<name>/`).
//!
//! `fastc add <url> --path <dir>` and `fastc add <url>#<dir>` add the
//! package in `<dir>`; `fastc.toml` records `subdir`, `fastc.lock` records
//! the repository commit, the subdirectory and the content hash of that
//! subtree only. `fastc build`, `fastc lock`, `fastc sbom` and `fastc caps`
//! use the package directory. The fixture is a local git repository
//! fetched over `file://` (Unix only, like the other `fastc add` tests).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn have(cmd: &str) -> bool {
    Command::new(cmd)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// `fastc add` of a `file://` URL needs git and a Unix path.
fn supported() -> bool {
    if !have("git") || cfg!(windows) {
        eprintln!("skipping: needs git on Unix");
        return false;
    }
    true
}

/// `fastc` with a private cache, run in `dir`.
fn fastc(home: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", home.join(".home"))
        .env("XDG_CACHE_HOME", home.join(".home/cache"))
        .env("SOURCE_DATE_EPOCH", "1798761599")
        .env_remove("FASTC_RUNTIME")
        .output()
        .expect("spawn fastc")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The stderr of `o` on one line: whitespace runs and the `│` of
/// wrapped diagnostics collapse to one space.
fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr)
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", stderr(&out));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository `mono/` with two packages, `packages/alpha` (takes
/// `CapRand`) and `packages/beta`, a README at the root and no root
/// `fastc.toml`; and an empty project `app/`. Returns the temp dir, the
/// repository and the project.
fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_package_subdir_")
        .tempdir()
        .unwrap();
    let mono = tmp.path().join("mono");
    write(&mono.join("README.md"), "# several packages\n");
    write(
        &mono.join("packages/alpha/fastc.toml"),
        "[package]\nname = \"fastc-core-alpha\"\nversion = \"0.2.0\"\ntype = \"library\"\n",
    );
    write(
        &mono.join("packages/alpha/src/lib.fc"),
        "pub fn answer() -> i32 {\n    return 40;\n}\n\npub fn roll(r: ref(CapRand)) -> i32 {\n    return 4;\n}\n",
    );
    write(
        &mono.join("packages/beta/fastc.toml"),
        "[package]\nname = \"fastc-core-beta\"\nversion = \"0.3.0\"\ntype = \"library\"\n",
    );
    write(
        &mono.join("packages/beta/src/lib.fc"),
        "pub fn two() -> i32 {\n    return 2;\n}\n",
    );
    git(&mono, &["init", "-q"]);
    git(&mono, &["add", "-A"]);
    git(&mono, &["commit", "-q", "-m", "two packages"]);

    let app = tmp.path().join("app");
    write(
        &app.join("fastc.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );
    write(
        &app.join("src/main.fc"),
        "fn main() -> i32 {\n    return 0;\n}\n",
    );
    (tmp, mono, app)
}

fn url(mono: &Path) -> String {
    format!("file://{}", mono.display())
}

/// The `[[package]]` table of `name` in `app/fastc.lock`.
fn locked(app: &Path, name: &str) -> toml::Table {
    let text = std::fs::read_to_string(app.join("fastc.lock")).unwrap();
    let lock: toml::Table = text.parse().unwrap();
    lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_table().unwrap().clone())
        .find(|p| p["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("no {name} in fastc.lock:\n{text}"))
}

fn add(tmp: &Path, app: &Path, args: &[&str]) -> Output {
    let mut all = vec!["add"];
    all.extend_from_slice(args);
    all.push("--yes");
    fastc(tmp, app, &all)
}

#[test]
fn add_with_path_records_the_subdir_commit_and_subtree_hash() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let head = git(&mono, &["rev-parse", "HEAD"]);
    let out = add(tmp.path(), &app, &[&url(&mono), "--path", "packages/alpha"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("subdir: packages/alpha"), "{err}");
    assert!(err.contains("package: fastc-core-alpha 0.2.0"), "{err}");
    assert!(err.contains("caps: CapRand"), "{err}");
    assert!(
        err.contains("Import it with `mod fastc_core_alpha;`"),
        "{err}"
    );

    // The hash is the package directory's alone.
    let want = fastc::deps::hash_tree(&mono.join("packages/alpha")).unwrap();
    assert_ne!(want, fastc::deps::hash_tree(&mono).unwrap());

    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    let line = format!(
        "fastc-core-alpha = {{ git = \"{}\", subdir = \"packages/alpha\", rev = \"{}\", sha256 = \"{}\" }}",
        url(&mono),
        head,
        want
    );
    assert!(manifest.contains(&line), "{manifest}");

    let lock = locked(&app, "fastc-core-alpha");
    assert_eq!(lock["subdir"].as_str(), Some("packages/alpha"));
    assert_eq!(lock["resolved"].as_str(), Some(head.as_str()));
    assert_eq!(lock["sha256"].as_str(), Some(want.as_str()));
    assert_eq!(lock["version"].as_str(), Some("0.2.0"));
    assert_eq!(
        lock["source"].as_str(),
        Some(format!("git+{}?rev={}", url(&mono), head).as_str())
    );
}

#[test]
fn two_packages_of_one_repository_build_together() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let out = add(tmp.path(), &app, &[&url(&mono), "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // The URL-fragment form, with --name.
    let beta = format!("{}#packages/beta", url(&mono));
    let out = add(tmp.path(), &app, &[&beta, "--name", "beta"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        locked(&app, "beta")["subdir"].as_str(),
        Some("packages/beta")
    );

    write(
        &app.join("src/main.fc"),
        "mod fastc_core_alpha;\nmod beta;\nuse fastc_core_alpha::answer;\nuse beta::two;\n\nfn main() -> i32 {\n    return (answer() + two());\n}\n",
    );
    let out = fastc(tmp.path(), &app, &["build"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let c = std::fs::read_to_string(app.join("build/main.c")).unwrap();
    assert!(c.contains("answer") && c.contains("two"), "{c}");

    if have("cc") {
        let out = fastc(tmp.path(), &app, &["run"]);
        assert_eq!(out.status.code(), Some(42), "{}", stderr(&out));
    }

    // Locking again verifies both subtrees and changes nothing.
    let before = std::fs::read_to_string(app.join("fastc.lock")).unwrap();
    let out = fastc(tmp.path(), &app, &["lock"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert_eq!(err.matches("unchanged:").count(), 2, "{err}");
    assert_eq!(
        before,
        std::fs::read_to_string(app.join("fastc.lock")).unwrap()
    );
}

#[test]
fn a_change_to_another_package_leaves_the_hash_alone() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let first = git(&mono, &["rev-parse", "HEAD"]);
    write(
        &mono.join("packages/beta/src/lib.fc"),
        "pub fn two() -> i32 {\n    return 3;\n}\n",
    );
    git(&mono, &["commit", "-q", "-am", "change beta"]);
    let second = git(&mono, &["rev-parse", "HEAD"]);

    let u = url(&mono);
    let a = add(
        tmp.path(),
        &app,
        &[
            &u,
            "--path",
            "packages/alpha",
            "--rev",
            &first,
            "--name",
            "a1",
        ],
    );
    assert!(a.status.success(), "{}", stderr(&a));
    let b = add(
        tmp.path(),
        &app,
        &[
            &u,
            "--path",
            "packages/alpha",
            "--rev",
            &second,
            "--name",
            "a2",
        ],
    );
    assert!(b.status.success(), "{}", stderr(&b));
    let (a1, a2) = (locked(&app, "a1"), locked(&app, "a2"));
    assert_eq!(a1["resolved"].as_str(), Some(first.as_str()));
    assert_eq!(a2["resolved"].as_str(), Some(second.as_str()));
    assert_eq!(a1["sha256"], a2["sha256"], "alpha did not change");

    let c = add(
        tmp.path(),
        &app,
        &[
            &u,
            "--path",
            "packages/beta",
            "--rev",
            &first,
            "--name",
            "b1",
        ],
    );
    let d = add(
        tmp.path(),
        &app,
        &[
            &u,
            "--path",
            "packages/beta",
            "--rev",
            &second,
            "--name",
            "b2",
        ],
    );
    assert!(c.status.success() && d.status.success());
    assert_ne!(
        locked(&app, "b1")["sha256"],
        locked(&app, "b2")["sha256"],
        "beta changed"
    );
}

#[test]
fn lock_detects_an_edit_to_the_fetched_package() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let out = add(tmp.path(), &app, &[&url(&mono), "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));

    // Tamper with the cached copy of the package.
    let cache = tmp.path().join(".home/cache/fastc/deps/fastc-core-alpha");
    let checkout = std::fs::read_dir(&cache)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let lib = checkout.join("packages/alpha/src/lib.fc");
    assert!(lib.exists(), "{}", lib.display());
    let text = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, text.replace("40", "41")).unwrap();

    let out = fastc(tmp.path(), &app, &["lock"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("no longer matches the recorded"), "{err}");

    // A change outside the package directory is not part of its hash.
    std::fs::write(&lib, text).unwrap();
    std::fs::write(checkout.join("README.md"), "edited\n").unwrap();
    let out = fastc(tmp.path(), &app, &["lock"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn sbom_and_caps_see_the_package_directory() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let head = git(&mono, &["rev-parse", "HEAD"]);
    let out = add(tmp.path(), &app, &[&url(&mono), "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));

    let cdx = stdout(&fastc(tmp.path(), &app, &["sbom"]));
    assert!(
        cdx.contains(&format!("@{}#packages/alpha\"", head)),
        "the purl has no subpath:\n{cdx}"
    );
    assert!(cdx.contains("\"fastc:subdir\""), "{cdx}");
    let spdx = stdout(&fastc(tmp.path(), &app, &["sbom", "--format", "spdx"]));
    assert!(
        spdx.contains(&format!(
            "\"downloadLocation\": \"git+{}@{}#packages/alpha\"",
            url(&mono),
            head
        )),
        "{spdx}"
    );

    let md = stdout(&fastc(
        tmp.path(),
        &app,
        &["caps", "--output-format", "markdown"],
    ));
    assert!(
        md.contains("- package fastc-core-alpha: CapRand (1 fn)"),
        "{md}"
    );
}

#[test]
fn bad_subdirectories_are_refused() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let u = url(&mono);
    let cases: &[(&[&str], &str)] = &[
        (&["--path", "../outside"], "`..` component"),
        (&["--path", "/etc"], "is absolute"),
        (&["--path", "packages\\alpha"], "contains '\\\\'"),
        (
            &["--path", "packages/missing"],
            "has no directory `packages/missing`",
        ),
        (&["--path", "packages"], "has no fastc.toml"),
    ];
    for (args, want) in cases {
        let mut all = vec![u.as_str()];
        all.extend_from_slice(args);
        let out = add(tmp.path(), &app, &all);
        let err = stderr(&out);
        assert!(!out.status.success(), "{args:?} was accepted");
        assert!(err.contains(want), "{args:?}: {err}");
    }
    // The fragment and --path must agree.
    let frag = format!("{u}#packages/alpha");
    let out = add(tmp.path(), &app, &[&frag, "--path", "packages/beta"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("give one"), "{}", stderr(&out));
    // The same directory twice is fine.
    let out = add(tmp.path(), &app, &[&frag, "--path", "packages/alpha/"]);
    assert!(out.status.success(), "{}", stderr(&out));

    // Nothing was written by the refused attempts.
    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    assert_eq!(manifest.matches(" = { git = ").count(), 1, "{manifest}");
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_lead_the_package_out_of_the_repository() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let outside = tmp.path().join("outside");
    write(
        &outside.join("fastc.toml"),
        "[package]\nname = \"evil\"\ntype = \"library\"\n",
    );
    write(
        &outside.join("src/lib.fc"),
        "pub fn k() -> i32 {\n    return 1;\n}\n",
    );
    std::os::unix::fs::symlink(&outside, mono.join("packages/evil")).unwrap();
    git(&mono, &["add", "-A"]);
    git(&mono, &["commit", "-q", "-m", "symlink"]);
    let out = add(tmp.path(), &app, &[&url(&mono), "--path", "packages/evil"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("is not a directory inside the repository"),
        "{err}"
    );
}

#[test]
fn manifest_rejects_git_with_path_and_an_escaping_subdir() {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_package_subdir_manifest_")
        .tempdir()
        .unwrap();
    let app = tmp.path().join("app");
    write(
        &app.join("src/main.fc"),
        "fn main() -> i32 {\n    return 0;\n}\n",
    );
    for (dep, want) in [
        (
            "x = { git = \"https://example.com/r\", path = \"packages/x\", rev = \"abc\" }",
            "write `subdir = \"...\"`",
        ),
        (
            "x = { git = \"https://example.com/r\", subdir = \"../x\", rev = \"abc\" }",
            "dependency 'x': `subdir = \"../x\"` has an empty, `.` or `..` component",
        ),
    ] {
        write(
            &app.join("fastc.toml"),
            &format!("[package]\nname = \"app\"\n\n[dependencies]\n{dep}\n"),
        );
        let out = fastc(tmp.path(), &app, &["lock"]);
        let err = stderr(&out);
        assert!(!out.status.success(), "{dep}: accepted");
        assert!(err.contains(want), "{dep}: {err}");
    }
}
