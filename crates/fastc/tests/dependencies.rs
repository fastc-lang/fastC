//! Consuming dependencies (#65): a dependency whose name has hyphens is
//! imported with underscores, `[build] link_libs` of the project and of
//! its dependencies reaches the linker (and only as library names), an
//! edit to a path dependency invalidates the project cache, and
//! `fastc add` shows the linked libraries and the `mod` line.

use std::path::Path;
use std::process::{Command, Output};

fn have(cmd: &str) -> bool {
    Command::new(cmd)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// `fastc` with a private cache, run in `dir`.
fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join(".home"))
        .env("XDG_CACHE_HOME", dir.join(".home/cache"))
        .env_remove("FASTC_RUNTIME")
        .output()
        .expect("spawn fastc")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// `app/` depending on the path dependency `fastc-core-demo` in `dep/`.
/// `dep_build` and `app_build` are extra `[build]` tables.
fn project(dep_build: &str, app_build: &str) -> tempfile::TempDir {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_dependencies_")
        .tempdir()
        .unwrap();
    write(
        &tmp.path().join("dep/fastc.toml"),
        &format!(
            "[package]\nname = \"fastc-core-demo\"\nversion = \"0.2.0\"\ntype = \"library\"\n{}",
            dep_build
        ),
    );
    write(
        &tmp.path().join("dep/src/lib.fc"),
        "pub fn answer() -> i32 {\n    return 42;\n}\n",
    );
    write(
        &tmp.path().join("app/fastc.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}\n[dependencies]\nfastc-core-demo = {{ path = \"../dep\" }}\n",
            app_build
        ),
    );
    write(
        &tmp.path().join("app/src/main.fc"),
        "mod fastc_core_demo;\nuse fastc_core_demo::answer;\n\nfn main() -> i32 {\n    return answer();\n}\n",
    );
    tmp
}

#[test]
fn hyphenated_dependency_is_imported_with_underscores() {
    let tmp = project("", "");
    let app = tmp.path().join("app");
    let out = fastc(&app, &["build"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let c = std::fs::read_to_string(app.join("build/main.c")).unwrap();
    assert!(
        c.contains("answer"),
        "the dependency's function is missing:\n{c}"
    );
}

#[test]
fn link_libs_of_project_and_dependency_reach_the_linker_once() {
    if !have("cc") || cfg!(windows) {
        eprintln!("skipping: needs a Unix cc");
        return;
    }
    let tmp = project(
        "\n[build]\nlink_libs = [\"m\"]\n",
        "\n[build]\nlink_libs = [\"m\"]\n",
    );
    let app = tmp.path().join("app");
    let out = fastc(&app, &["build", "--cc"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    // A dev build compiles its translation units (RFC 0015), then links:
    // the link line has the libraries.
    let cc_line = err
        .lines()
        .find(|l| l.contains(" objects] ") && l.contains(" -o "))
        .expect("the link command line is printed");
    // One `-lm` from link_libs (deduplicated) plus fastC's own.
    assert_eq!(cc_line.matches(" -lm").count(), 2, "{cc_line}");
}

#[test]
fn a_dependency_library_is_passed_to_the_linker() {
    if !have("cc") || cfg!(windows) {
        eprintln!("skipping: needs a Unix cc");
        return;
    }
    let tmp = project("\n[build]\nlink_libs = [\"fastc_test_no_such_lib\"]\n", "");
    let app = tmp.path().join("app");
    let out = fastc(&app, &["build", "--cc"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "linking a missing library succeeded");
    assert!(err.contains("-lfastc_test_no_such_lib"), "{err}");
}

#[test]
fn a_link_libs_entry_that_is_a_flag_is_rejected() {
    if !have("cc") {
        eprintln!("skipping: needs cc");
        return;
    }
    for bad in ["-fplugin=evil.so", "m -fplugin=x", "", "../lib/x"] {
        let tmp = project(&format!("\n[build]\nlink_libs = [{:?}]\n", bad), "");
        let app = tmp.path().join("app");
        let out = fastc(&app, &["build", "--cc"]);
        let err = stderr(&out);
        assert!(!out.status.success(), "{bad:?} was accepted");
        assert!(err.contains("is not a library name"), "{bad:?}: {err}");
        assert!(
            !err.contains("fplugin=evil.so -lm"),
            "{bad:?} reached the compiler: {err}"
        );
    }
}

#[test]
fn editing_a_path_dependency_invalidates_the_project_cache() {
    let tmp = project("", "");
    let app = tmp.path().join("app");
    let first = fastc(&app, &["build"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let warm = fastc(&app, &["build"]);
    assert!(stderr(&warm).contains("Cache hit:"), "{}", stderr(&warm));

    write(
        &tmp.path().join("dep/src/lib.fc"),
        "pub fn answer() -> i32 {\n    return 41;\n}\n",
    );
    let edited = fastc(&app, &["build"]);
    let err = stderr(&edited);
    assert!(edited.status.success(), "{err}");
    assert!(
        !err.contains("Cache hit:"),
        "a stale build was served after the dependency changed:\n{err}"
    );
    let c = std::fs::read_to_string(app.join("build/main.c")).unwrap();
    assert!(c.contains("41"), "the edit is not in the C:\n{c}");
}

#[test]
fn add_shows_linked_libraries_and_the_mod_line() {
    // A `file://` URL for a Windows path is not portable; Unix only.
    if !have("git") || cfg!(windows) {
        eprintln!("skipping: needs git on Unix");
        return;
    }
    let tmp = project("\n[build]\nlink_libs = [\"sqlite3\"]\n", "");
    let dep = tmp.path().join("dep");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&dep)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", stderr(&out));
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "init"]);

    let user = tmp.path().join("user");
    write(
        &user.join("fastc.toml"),
        "[package]\nname = \"user\"\nversion = \"0.1.0\"\n",
    );
    let url = format!("file://{}", dep.display());
    let out = fastc(&user, &["add", &url, "--yes"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("links:   sqlite3"), "{err}");
    assert!(
        err.contains("Import it with `mod fastc_core_demo;`"),
        "{err}"
    );
    let manifest = std::fs::read_to_string(user.join("fastc.toml")).unwrap();
    assert!(manifest.contains("fastc-core-demo = {"), "{manifest}");
}

// ---- #194: `[build] include_dirs` ----

/// Builds `app` with `--cflags "-include <header>"`, which only finds the
/// header through an `-I` from `include_dirs`.
fn build_including(app: &Path, header: &str) -> Output {
    fastc(
        app,
        &["build", "--cc", &format!("--cflags=-include {header}")],
    )
}

#[test]
fn include_dirs_of_project_and_dependency_reach_the_compiler() {
    if !have("cc") || cfg!(windows) {
        eprintln!("skipping: needs a Unix cc");
        return;
    }
    let tmp = project(
        "\n[build]\ninclude_dirs = [\"include\"]\n",
        "\n[build]\ninclude_dirs = [\"cinc\", \"cinc\"]\n",
    );
    write(
        &tmp.path().join("dep/include/fastc_dep_conf.h"),
        "#define FASTC_DEP_CONF 1\n",
    );
    write(
        &tmp.path().join("app/cinc/fastc_app_conf.h"),
        "#include \"fastc_dep_conf.h\"\n#define FASTC_APP_CONF FASTC_DEP_CONF\n",
    );
    let app = tmp.path().join("app");
    let out = build_including(&app, "fastc_app_conf.h");
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    // A dev build compiles its translation units (RFC 0015): a unit's
    // compile line has the include directories.
    let cc_line = err
        .lines()
        .find(|l| l.contains("main.units") && l.contains(" -c "))
        .expect("a unit's cc command line is printed");
    // Resolved against the manifest's directory, deduplicated, project
    // first.
    let app_inc = std::fs::canonicalize(&app).unwrap().join("cinc");
    assert_eq!(
        cc_line
            .matches(&format!("-I {}", app_inc.display()))
            .count(),
        1,
        "{cc_line}"
    );
    assert!(cc_line.contains("include"), "{cc_line}");
    let app_pos = cc_line.find("cinc").unwrap();
    let dep_pos = cc_line.find("dep/include").expect("dependency's -I");
    assert!(app_pos < dep_pos, "{cc_line}");
}

#[test]
fn without_include_dirs_the_header_is_not_found() {
    if !have("cc") || cfg!(windows) {
        eprintln!("skipping: needs a Unix cc");
        return;
    }
    let tmp = project("", "");
    write(&tmp.path().join("app/cinc/fastc_app_conf.h"), "\n");
    let app = tmp.path().join("app");
    let out = build_including(&app, "fastc_app_conf.h");
    assert!(!out.status.success(), "{}", stderr(&out));
}

/// A diagnostic with miette's line wrapping and gutter removed.
fn flat(s: &str) -> String {
    s.replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn an_include_dirs_entry_that_is_a_flag_is_rejected() {
    if !have("cc") {
        eprintln!("skipping: needs cc");
        return;
    }
    // The project may name any plain path, relative or absolute, but not
    // a flag.
    for bad in ["-fplugin=evil.so", "", "-I/etc", "inc\nlude"] {
        let tmp = project("", &format!("\n[build]\ninclude_dirs = [{:?}]\n", bad));
        let app = tmp.path().join("app");
        let out = fastc(&app, &["build", "--cc"]);
        let err = flat(&stderr(&out));
        assert!(!out.status.success(), "{bad:?} was accepted");
        assert!(
            err.contains("is not a plain directory path"),
            "{bad:?}: {err}"
        );
        assert!(!err.contains("fplugin=evil.so -"), "{bad:?}: {err}");
    }
    // A dependency's entries must also stay inside the dependency.
    for bad in [
        "-fplugin=evil.so",
        "../outside",
        "/usr/include",
        "inc/../../x",
    ] {
        let tmp = project(&format!("\n[build]\ninclude_dirs = [{:?}]\n", bad), "");
        let app = tmp.path().join("app");
        let out = fastc(&app, &["build", "--cc"]);
        let err = flat(&stderr(&out));
        assert!(!out.status.success(), "{bad:?} was accepted");
        assert!(
            err.contains("dependency `fastc-core-demo`") && err.contains("inside the dependency"),
            "{bad:?}: {err}"
        );
    }
}

#[test]
fn an_absolute_project_include_dir_is_accepted() {
    if !have("cc") || cfg!(windows) {
        eprintln!("skipping: needs a Unix cc");
        return;
    }
    let tmp = project("", "");
    let inc = tmp.path().join("shared-headers");
    write(&inc.join("fastc_abs_conf.h"), "\n");
    let app = tmp.path().join("app");
    write(
        &app.join("fastc.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\ninclude_dirs = [{:?}]\n\n\
             [dependencies]\nfastc-core-demo = {{ path = \"../dep\" }}\n",
            inc.display().to_string()
        ),
    );
    let out = build_including(&app, "fastc_abs_conf.h");
    assert!(out.status.success(), "{}", stderr(&out));
}
