//! `fastc build` runs the same contract-discharge pass as
//! `fastc compile`: obligations the syntactic tier proves lose their
//! runtime trap, and unproven ones keep it.

use std::path::Path;
use std::process::Command;

/// A per-test directory under the system temp dir, removed when it is
/// dropped, so test runs leave nothing behind (#140).
struct TestDir(tempfile::TempDir);

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        self.0.path()
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}

fn unique_dir(label: &str) -> TestDir {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_build_discharge_{label}_"))
        .tempdir()
        .expect("tempdir");
    std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
    TestDir(dir)
}

/// Return the C body of `name`'s definition (not its prototype).
fn fn_body<'a>(c: &'a str, name: &str) -> &'a str {
    let needle = format!(" {}(", name);
    let start = c
        .lines()
        .scan(0usize, |off, line| {
            let at = *off;
            *off += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| line.contains(&needle) && line.trim_end().ends_with('{'))
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("definition of {} not found", name));
    let end = c[start..].find("\n}").map(|j| start + j).unwrap_or(c.len());
    &c[start..end]
}

fn build(dir: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .arg("build")
        .current_dir(dir)
        .output()
        .expect("spawn fastc build");
    assert!(
        out.status.success(),
        "fastc build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(dir.join("build").join("main.c")).expect("read build/main.c")
}

#[test]
fn build_elides_syntactically_proven_requires() {
    let dir = unique_dir("elide");
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.fc"),
        r#"
@requires(x >= 0)
fn always_true(x: u32) -> u32 {
    return x;
}

@requires(y > 3)
fn needs_check(y: i32) -> i32 {
    return y;
}

fn main() -> i32 {
    let a: u32 = always_true(cast(u32, 1));
    return needs_check(4) - 4;
}
"#,
    )
    .unwrap();

    let c = build(&dir);
    assert!(
        !fn_body(&c, "always_true").contains("fc_contract_fail"),
        "x >= 0 on a u32 is proven by the syntactic tier; build must drop its trap"
    );
    assert!(
        fn_body(&c, "needs_check").contains("fc_contract_fail"),
        "y > 3 is not provable; its runtime trap must stay"
    );
}

#[test]
fn build_discharges_functions_inside_inline_mods() {
    let dir = unique_dir("mod");
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.fc"),
        r#"
mod util {
    @requires(x >= 0)
    @ensures(true)
    pub fn ident(x: u32) -> u32 {
        return x;
    }
}

fn main() -> i32 {
    let a: u32 = util::ident(cast(u32, 1));
    return 0;
}
"#,
    )
    .unwrap();

    let c = build(&dir);
    let body = fn_body(&c, "util__ident");
    assert!(
        !body.contains("fc_contract_fail"),
        "both contracts inside `mod util` are syntactically proven; got:\n{}",
        body
    );
}
