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

/// Point XDG_CACHE_HOME at the same private cache macOS derives from HOME.
fn cache_home(home: &Path) -> PathBuf {
    home.join(".home/Library/Caches")
}

/// `fastc` with a private cache, run in `dir`.
fn fastc(home: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", home.join(".home"))
        .env("XDG_CACHE_HOME", cache_home(home))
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
    let cache = cache_home(tmp.path()).join("fastc/deps/fastc-core-alpha");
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

#[test]
fn indexed_add_checks_evidence_and_writes_identical_pins() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let home = tmp.path();
    let repo = url(&mono);
    let rev = git(&mono, &["rev-parse", "HEAD"]);
    let sha = fastc::deps::hash_tree(&mono.join("packages/alpha")).unwrap();
    let index = home.join("packages.toml");
    let local = url(&index);
    let snapshot = format!(
        r#"schema = 1
sequence = 7
[[package]]
name = "alpha"
package = "fastc-core-alpha"
version = "0.2.0"
url = "{repo}"
subdir = "packages/alpha"
rev = "{rev}"
sha256 = "{sha}"
fastc = "*"
tier = "incubator"
status = "active"
summary = "Roll dice"
caps = ["CapRand"]
extern_count = 0
unsafe_sites = 0
audit = {{ date = "2026-11-01", record = "AUDIT.md" }}
"#
    );
    write(&index, &snapshot);
    let run = |args: &[&str]| fastc(home, &app, args);
    let out = run(&[
        "search",
        "DICE",
        "--offline",
        "--output-format",
        "json",
        "--index",
        &local,
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["sequence"], 7);
    assert_eq!(json["package"][0]["rev"], rev);
    let none = run(&["search", "--caps", "none", "--index", &local]);
    assert!(none.status.success() && none.stdout.is_empty());
    let hit = run(&["search", "--caps", "CapRand", "--index", &local]);
    assert!(hit.status.success() && stdout(&hit).contains("alpha"));
    for args in [["--path", "packages/beta"], ["--rev", "HEAD"]] {
        let out = run(&["add", "alpha", "--index", &local, args[0], args[1], "--yes"]);
        assert!(!out.status.success() && stderr(&out).contains("use a git URL"));
    }
    let typo = run(&["add", "alpa", "--index", &local, "--yes"]);
    assert!(!typo.status.success() && stderr(&typo).contains("Did you mean alpha"));
    let add = || run(&["add", "alpha", "--index", &local, "--yes"]);
    let manifest = std::fs::read(app.join("fastc.toml")).unwrap();
    for (bad, reason) in [
        (snapshot.replace(&rev, "abc"), "invalid"),
        (snapshot.replace("packages/alpha", "../alpha"), "subdir"),
        (
            snapshot.replace("unsafe_sites = 0", "unsafe_sites = 1"),
            "trust surface mismatch",
        ),
        (
            snapshot.replace("fastc-core-alpha", "fastc-core-beta"),
            "metadata differs",
        ),
        (snapshot.replace(&sha, &"0".repeat(64)), "sha256 mismatch"),
        (
            snapshot.replace("[\"CapRand\"]", "[]"),
            "capability mismatch",
        ),
        (snapshot.replace("active", "inactive"), "inactive"),
        (snapshot.replace("schema = 1", "schema = 9"), "unsupported"),
    ] {
        write(&index, &bad);
        let out = add();
        assert!(
            !out.status.success() && stderr(&out).contains(reason),
            "{}",
            stderr(&out)
        );
        assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), manifest);
        assert!(!app.join("fastc.lock").exists());
    }
    write(&index, &snapshot);
    let out = add();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stderr(&out).contains("incubator") && stderr(&out).contains("2026-11-01"));
    std::fs::remove_file(index).unwrap();
    let direct = home.join("direct");
    write(
        &direct.join("fastc.toml"),
        std::str::from_utf8(&manifest).unwrap(),
    );
    let out = fastc(
        home,
        &direct,
        &[
            "add",
            &repo,
            "--path",
            "packages/alpha",
            "--rev",
            &rev,
            "--yes",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    for file in ["fastc.toml", "fastc.lock"] {
        assert_eq!(
            std::fs::read(app.join(file)).unwrap(),
            std::fs::read(direct.join(file)).unwrap()
        );
    }
    write(
        &app.join("src/main.fc"),
        "mod fastc_core_alpha;\nuse fastc_core_alpha::answer;\nfn main() -> i32 { return answer(); }\n",
    );
    let build = run(&["build"]);
    assert!(build.status.success(), "{}", stderr(&build));
    let locked = run(&["lock"]);
    assert!(locked.status.success(), "{}", stderr(&locked));
}

#[test]
fn bundled_search_is_offline_and_sorted() {
    let dir = tempfile::tempdir().unwrap();
    let out = fastc(
        dir.path(),
        dir.path(),
        &["search", "--offline", "--caps", "none"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("unaudited") && !text.contains("CapRand"));
    assert!(text.find("base64 ").unwrap() < text.find("json ").unwrap());
}

#[test]
fn missing_pin_fails_before_fetch_even_with_a_stale_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    write(&app.join("src/main.fc"), "fn main() -> i32 { return 0; }\n");
    for selector in ["", ", branch = 'main'", ", tag = 'v1'", ", rev = 'HEAD'"] {
        write(
            &app.join("fastc.toml"),
            &format!(
                "[package]\nname = 'app'\nversion = '0.1.0'\n[dependencies]\nwidgets = {{ git = 'file:///missing'{selector} }}\n"
            ),
        );
        for command in ["fetch", "build", "check", "prove"] {
            let out = fastc(tmp.path(), &app, &[command]);
            let err = stderr(&out);
            assert!(!out.status.success(), "{command}");
            for message in ["widgets", "fastc lock", "fastc add"] {
                assert!(err.contains(message), "{command}: {err}");
            }
        }
        assert!(!app.join("fastc.lock").exists());
    }
    write(
        &tmp.path().join("fastc.toml"),
        "[package]\nname = 'root'\n[workspace]\nmembers = ['app']\n",
    );
    let out = fastc(tmp.path(), tmp.path(), &["build"]);
    assert!(
        !out.status.success() && stderr(&out).contains("widgets"),
        "{}",
        stderr(&out)
    );

    for source in [
        "git+file:///missing-other",
        "git+file:///missing?branch=main",
    ] {
        write(
            &app.join("fastc.lock"),
            &format!(
                "[[package]]\nname = 'widgets'\nversion = '1'\nsource = '{source}'\n{}",
                if source.ends_with("other") {
                    "resolved = '1111111111111111111111111111111111111111'"
                } else {
                    ""
                }
            ),
        );
        let out = fastc(tmp.path(), &app, &["fetch"]);
        assert!(
            !out.status.success() && stderr(&out).contains("fastc lock"),
            "{}",
            stderr(&out)
        );
    }
}

#[test]
fn lock_then_build_uses_the_locked_checkout() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let branch = git(&mono, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let rev = git(&mono, &["rev-parse", "HEAD"]);
    let manifest = |selector: &str| {
        write(
            &app.join("fastc.toml"),
            &format!(
                "[package]\nname = 'app'\nversion = '0.1.0'\n[dependencies]\nalpha = {{ git = '{}', subdir = 'packages/alpha', {selector} }}\n",
                url(&mono)
            ),
        )
    };
    write(
        &app.join("src/main.fc"),
        "mod alpha;\nuse alpha::answer;\nfn main() -> i32 { return answer(); }\n",
    );
    manifest(&format!("branch = '{branch}'"));
    let out = fastc(tmp.path(), &app, &["lock"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let lock = locked(&app, "alpha");
    assert_eq!(lock["resolved"].as_str(), Some(rev.as_str()));
    // A fresh cache has only the revision checkout after build.
    let fresh = tmp.path().join("fresh");
    let out = fastc(&fresh, &app, &["build"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // A legacy lock with only the resolved commit is still a pin.
    let lock_path = app.join("fastc.lock");
    let text = std::fs::read_to_string(&lock_path).unwrap();
    write(
        &lock_path,
        &text
            .lines()
            .filter(|l| !l.starts_with("sha256"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let out = fastc(&fresh, &app, &["fetch"]);
    assert!(out.status.success(), "{}", stderr(&out));

    for selector in [
        format!("rev = '{rev}'"),
        format!("sha256 = '{}'", lock["sha256"].as_str().unwrap()),
    ] {
        std::fs::remove_file(app.join("fastc.lock")).unwrap();
        manifest(&selector);
        let out = fastc(tmp.path(), &app, &["build"]);
        assert!(out.status.success(), "{}", stderr(&out));
    }
}

/// The `[dependencies]` entries of `app/fastc.toml` whose key is `name`.
/// The file must still parse: a duplicate key would fail here (#411).
fn dep_entries(app: &Path, name: &str) -> usize {
    let text = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    let parsed: toml::Table = text
        .parse()
        .unwrap_or_else(|e| panic!("fastc.toml no longer parses: {e}\n{text}"));
    assert!(parsed["dependencies"].get(name).is_some(), "{text}");
    text.lines()
        .filter(|l| l.trim_start().starts_with(&format!("{name} =")))
        .count()
}

/// A local package index naming `alpha` at the repository's HEAD.
fn alpha_index(home: &Path, mono: &Path) -> String {
    let rev = git(mono, &["rev-parse", "HEAD"]);
    let sha = fastc::deps::hash_tree(&mono.join("packages/alpha")).unwrap();
    let index = home.join("packages.toml");
    write(
        &index,
        &format!(
            r#"schema = 1
sequence = 1
[[package]]
name = "alpha"
package = "fastc-core-alpha"
version = "0.2.0"
url = "{}"
subdir = "packages/alpha"
rev = "{rev}"
sha256 = "{sha}"
fastc = "*"
tier = "incubator"
status = "active"
summary = "Roll dice"
caps = ["CapRand"]
extern_count = 0
unsafe_sites = 0
audit = {{ date = "2026-11-01", record = "AUDIT.md" }}
"#,
            url(mono)
        ),
    );
    url(&index)
}

#[test]
fn adding_a_dependency_again_changes_nothing() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let home = tmp.path();
    let repo = url(&mono);
    let out = add(home, &app, &[&repo, "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let manifest = std::fs::read(app.join("fastc.toml")).unwrap();
    let lock = std::fs::read(app.join("fastc.lock")).unwrap();

    let index = alpha_index(home, &mono);
    let fragment = format!("{repo}#packages/alpha");
    let slashed = format!("{repo}/");
    // The same source spelled every way `fastc add` accepts it: URL and
    // `--path`, URL fragment, trailing slashes, the index name, an explicit
    // `--rev` of the pinned commit, and without `--yes` (no prompt needed).
    let rev = git(&mono, &["rev-parse", "HEAD"]);
    let spellings: Vec<Vec<&str>> = vec![
        vec!["add", &repo, "--path", "packages/alpha", "--yes"],
        vec!["add", &fragment, "--yes"],
        vec!["add", &slashed, "--path", "packages/alpha/", "--yes"],
        vec!["add", "alpha", "--index", &index, "--yes"],
        vec!["add", &repo, "--path", "packages/alpha", "--rev", &rev],
    ];
    for args in spellings {
        let out = fastc(home, &app, &args);
        let err = stderr(&out);
        assert!(out.status.success(), "{args:?}: {err}");
        assert!(
            err.contains("`fastc-core-alpha` is already a dependency at this rev and sha256. Nothing changed."),
            "{args:?}: {err}"
        );
        assert!(!err.contains("Updated"), "{args:?}: {err}");
        assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), manifest);
        assert_eq!(std::fs::read(app.join("fastc.lock")).unwrap(), lock);
        assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);
    }

    // Under `--name`, the source is still found under its existing key.
    let out = add(
        home,
        &app,
        &[&repo, "--path", "packages/alpha", "--name", "dice"],
    );
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("already a dependency") && err.contains("not adding it again as `dice`"),
        "{err}"
    );
    assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), manifest);

    // The project still builds and locks.
    let out = fastc(home, &app, &["lock"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn a_new_pin_updates_the_entry_in_place_after_confirmation() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let home = tmp.path();
    let repo = url(&mono);
    let old_rev = git(&mono, &["rev-parse", "HEAD"]);
    let old_sha = fastc::deps::hash_tree(&mono.join("packages/alpha")).unwrap();
    let out = add(home, &app, &[&repo, "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // A comment and another entry around it survive the update.
    let text = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    write(
        &app.join("fastc.toml"),
        &text.replace("[dependencies]\n", "[dependencies]\n# dice for the demo\n"),
    );

    write(
        &mono.join("packages/alpha/src/lib.fc"),
        "pub fn answer() -> i32 {\n    return 41;\n}\n",
    );
    git(&mono, &["commit", "-q", "-am", "alpha 41"]);
    let new_rev = git(&mono, &["rev-parse", "HEAD"]);
    let new_sha = fastc::deps::hash_tree(&mono.join("packages/alpha")).unwrap();

    // Without --yes and nothing on stdin: the diff, then no change.
    let before = std::fs::read(app.join("fastc.toml")).unwrap();
    let lock_before = std::fs::read(app.join("fastc.lock")).unwrap();
    let repin = [repo.as_str(), "--path", "packages/alpha", "--rev", &new_rev];
    let out = fastc(home, &app, &[&["add"], &repin[..]].concat());
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    for want in [
        "`fastc-core-alpha` is already a dependency, pinned differently:".to_string(),
        format!("rev: {old_rev} -> {new_rev}"),
        format!("sha256: {old_sha} -> {new_sha}"),
        "Update `fastc-core-alpha` in fastc.toml? [y/N]".to_string(),
        "Aborted. Nothing changed.".to_string(),
    ] {
        assert!(err.contains(&want), "missing {want:?}: {err}");
    }
    assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), before);
    assert_eq!(std::fs::read(app.join("fastc.lock")).unwrap(), lock_before);

    // With --yes: the one entry is re-pinned in place, written exactly as
    // a fresh `fastc add` would write it, and the lockfile follows.
    let out = add(home, &app, &repin);
    assert!(out.status.success(), "{}", stderr(&out));
    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);
    let line = format!(
        "fastc-core-alpha = {{ git = \"{repo}\", subdir = \"packages/alpha\", rev = \"{new_rev}\", sha256 = \"{new_sha}\" }}"
    );
    assert!(manifest.contains(&line), "{manifest}");
    assert!(manifest.contains("# dice for the demo\n"), "{manifest}");
    assert!(!manifest.contains(&old_rev), "{manifest}");
    let lock = locked(&app, "fastc-core-alpha");
    assert_eq!(lock["resolved"].as_str(), Some(new_rev.as_str()));
    assert_eq!(lock["sha256"].as_str(), Some(new_sha.as_str()));

    // Back to the old commit with --rev, and a branch pin becomes a rev.
    let out = add(
        home,
        &app,
        &[&repo, "--path", "packages/alpha", "--rev", &old_rev],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        std::fs::read_to_string(app.join("fastc.toml"))
            .unwrap()
            .contains(&old_rev)
    );
    assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);
    let branch = git(&mono, &["rev-parse", "--abbrev-ref", "HEAD"]);
    write(
        &app.join("fastc.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nfastc-core-alpha = {{ git = \"{repo}\", subdir = \"packages/alpha\", branch = \"{branch}\" }}\n"
        ),
    );
    let out = add(home, &app, &repin);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains(&format!("branch: {branch} -> (removed)")),
        "{err}"
    );
    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    assert!(!manifest.contains("branch"), "{manifest}");
    assert!(manifest.contains(&new_rev), "{manifest}");
    assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);

    // An explicit new `--name` at another pin adds the same source as a
    // second, separate dependency (two versions side by side).
    let out = add(
        home,
        &app,
        &[
            &repo,
            "--path",
            "packages/alpha",
            "--rev",
            &old_rev,
            "--name",
            "alpha-old",
        ],
    );
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("`fastc-core-alpha` comes from the same source at another pin"),
        "{err}"
    );
    assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);
    assert_eq!(dep_entries(&app, "alpha-old"), 1);

    // A third pin without `--name` re-pins the entry under the package's
    // own name and leaves the other alone.
    write(
        &mono.join("packages/alpha/src/lib.fc"),
        "pub fn answer() -> i32 {\n    return 42;\n}\n",
    );
    git(&mono, &["commit", "-q", "-am", "alpha 42"]);
    let third = git(&mono, &["rev-parse", "HEAD"]);
    let out = add(
        home,
        &app,
        &[&repo, "--path", "packages/alpha", "--rev", &third],
    );
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("`fastc-core-alpha` is already a dependency, pinned differently"),
        "{err}"
    );
    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    assert!(
        manifest.contains(&third) && manifest.contains(&old_rev),
        "{manifest}"
    );
    assert_eq!(dep_entries(&app, "fastc-core-alpha"), 1);

    // When no entry has that name, which one? Refused, nothing changed.
    write(
        &app.join("fastc.toml"),
        &manifest.replace("fastc-core-alpha =", "alpha-new ="),
    );
    let before = std::fs::read(app.join("fastc.toml")).unwrap();
    let out = add(
        home,
        &app,
        &[&repo, "--path", "packages/alpha", "--rev", &new_rev],
    );
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("`alpha-new`, `alpha-old` all come from this source"),
        "{err}"
    );
    assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), before);
    // `--name` picks the entry to re-pin.
    let out = add(
        home,
        &app,
        &[
            &repo,
            "--path",
            "packages/alpha",
            "--rev",
            &new_rev,
            "--name",
            "alpha-old",
        ],
    );
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("`alpha-old` is already a dependency, pinned differently"),
        "{err}"
    );
    let manifest = std::fs::read_to_string(app.join("fastc.toml")).unwrap();
    assert!(
        manifest.contains(&third) && manifest.contains(&new_rev),
        "{manifest}"
    );
    assert!(!manifest.contains(&old_rev), "{manifest}");
    assert_eq!(dep_entries(&app, "alpha-old"), 1);
    assert_eq!(
        locked(&app, "alpha-old")["resolved"].as_str(),
        Some(new_rev.as_str())
    );
}

#[test]
fn a_name_taken_by_another_source_is_refused() {
    if !supported() {
        return;
    }
    let (tmp, mono, app) = fixture();
    let home = tmp.path();
    let repo = url(&mono);
    let out = add(home, &app, &[&repo, "--path", "packages/alpha"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let manifest = std::fs::read(app.join("fastc.toml")).unwrap();
    let lock = std::fs::read(app.join("fastc.lock")).unwrap();

    // Another package of the repository under the taken name.
    let out = add(
        home,
        &app,
        &[
            &repo,
            "--path",
            "packages/beta",
            "--name",
            "fastc-core-alpha",
        ],
    );
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    // A long temp path can wrap inside the URL. Ignore wrapping only there.
    let (source, _) = err
        .split_once("fastc.toml already has a dependency named `fastc-core-alpha`, from ")
        .and_then(|(_, rest)| rest.split_once(" (directory packages/alpha). Nothing changed."))
        .unwrap_or_else(|| panic!("{err}"));
    assert_eq!(source.replace(' ', ""), repo.replace(' ', ""), "{err}");
    assert!(err.contains("--name <name>"), "{err}");
    assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), manifest);
    assert_eq!(std::fs::read(app.join("fastc.lock")).unwrap(), lock);

    // A path dependency holding the package's own name.
    let text = String::from_utf8(manifest).unwrap();
    write(
        &app.join("fastc.toml"),
        &format!("{text}fastc-core-beta = {{ path = \"../beta\" }}\n"),
    );
    let before = std::fs::read(app.join("fastc.toml")).unwrap();
    let out = add(home, &app, &[&repo, "--path", "packages/beta"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("already has a dependency named `fastc-core-beta`, from path"),
        "{err}"
    );
    assert_eq!(std::fs::read(app.join("fastc.toml")).unwrap(), before);

    // Under a free name it is added as a second, separate dependency.
    write(&app.join("fastc.toml"), &text);
    let out = add(
        home,
        &app,
        &[&repo, "--path", "packages/beta", "--name", "beta"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(dep_entries(&app, "beta"), 1);
}
