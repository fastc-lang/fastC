//! The build caches must key on the solver (#226). A compile made without
//! Z3 is not final once Z3 is installed (an `@example` it could not judge
//! may be wrong), and one made with Z3 is not valid without it (a
//! `@panics(never)` it proved can no longer be). Each test runs the same
//! input through one shared cache, once with `PATH` lacking `z3` and once
//! with `FASTC_Z3` set, and checks that the second run verifies again.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The Z3 binary the tests use, if any.
fn z3() -> Option<PathBuf> {
    fastc::discharge::SmtBackend::detect()
        .path()
        .map(Path::to_path_buf)
}

/// An `@example` the contract does not entail: accepted at V2 without a
/// solver (it can't be judged), rejected with one.
const WEAK_EXAMPLE: &str = r#"
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@example(clamp(5, 0, 3) == 3)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

fn main() -> i32 {
    return clamp(1, 0, 3);
}
"#;

/// A `@panics(never)` only the SMT tier can prove (the bound on `a`
/// depends on `b`): accepted with a solver, rejected without.
const RELATIONAL_PANICS: &str = r#"
@requires(b > 0)
@requires(a > 0)
@requires(a < (2147483647 - b))
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2);
}
"#;

struct Env {
    _root: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
    /// A `PATH` with nothing on it, so no `z3`.
    empty_path: PathBuf,
}

impl Env {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("fastc_solver_cache_")
            .tempdir()
            .unwrap();
        let path = root.path().to_path_buf();
        let cache = path.join("cache");
        let empty_path = path.join("empty-path");
        std::fs::create_dir_all(&empty_path).unwrap();
        Self {
            _root: root,
            root: path,
            cache,
            empty_path,
        }
    }

    /// Run `fastc args` in `dir`, with `z3` named by `FASTC_Z3` or with
    /// no solver at all.
    fn run(&self, dir: &Path, args: &[&str], z3: Option<&Path>) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
        cmd.env("HOME", &self.cache)
            .env("XDG_CACHE_HOME", &self.cache)
            .env("LOCALAPPDATA", &self.cache)
            .env("PATH", &self.empty_path)
            .env_remove("FASTC_Z3")
            .args(args)
            .current_dir(dir);
        if let Some(z3) = z3 {
            cmd.env("FASTC_Z3", z3);
        }
        cmd.output().unwrap()
    }

    fn compile(&self, src: &str, z3: Option<&Path>) -> Output {
        let file = self.root.join("main.fc");
        std::fs::write(&file, src).unwrap();
        self.run(&self.root, &["compile", "main.fc", "-o", "main.c"], z3)
    }

    /// A project whose `src/main.fc` is `src`.
    fn project(&self, src: &str) -> PathBuf {
        let dir = self.root.join("proj");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("fastc.toml"),
            "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src").join("main.fc"), src).unwrap();
        dir
    }
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn compile_without_z3_is_not_replayed_once_z3_is_available() {
    let Some(z3) = z3() else {
        eprintln!("skipping: z3 not on PATH");
        return;
    };
    let env = Env::new();
    let first = env.compile(WEAK_EXAMPLE, None);
    assert!(first.status.success(), "{}", stderr(&first));
    let second = env.compile(WEAK_EXAMPLE, Some(&z3));
    assert!(
        !second.status.success(),
        "the cached compile made without z3 was replayed"
    );
    assert!(
        stderr(&second).contains("example not entailed"),
        "{}",
        stderr(&second)
    );
}

#[test]
fn compile_with_z3_is_not_replayed_without_it() {
    let Some(z3) = z3() else {
        eprintln!("skipping: z3 not on PATH");
        return;
    };
    let env = Env::new();
    let first = env.compile(RELATIONAL_PANICS, Some(&z3));
    assert!(first.status.success(), "{}", stderr(&first));
    let second = env.compile(RELATIONAL_PANICS, None);
    assert!(
        !second.status.success(),
        "the cached compile made with z3 was replayed without it"
    );
    assert!(
        stderr(&second).contains("is @panics(never), but a trap may be reachable"),
        "{}",
        stderr(&second)
    );
}

#[test]
fn project_build_without_z3_is_not_replayed_once_z3_is_available() {
    let Some(z3) = z3() else {
        eprintln!("skipping: z3 not on PATH");
        return;
    };
    let env = Env::new();
    let dir = env.project(WEAK_EXAMPLE);
    let first = env.run(&dir, &["build"], None);
    assert!(first.status.success(), "{}", stderr(&first));
    let second = env.run(&dir, &["build"], Some(&z3));
    assert!(
        !stderr(&second).contains("Cache hit"),
        "{}",
        stderr(&second)
    );
    assert!(!second.status.success(), "{}", stderr(&second));
    assert!(
        stderr(&second).contains("example not entailed"),
        "{}",
        stderr(&second)
    );
}

#[test]
fn project_build_with_z3_is_not_replayed_without_it() {
    let Some(z3) = z3() else {
        eprintln!("skipping: z3 not on PATH");
        return;
    };
    let env = Env::new();
    let dir = env.project(RELATIONAL_PANICS);
    let first = env.run(&dir, &["build"], Some(&z3));
    assert!(first.status.success(), "{}", stderr(&first));
    let second = env.run(&dir, &["build"], None);
    assert!(
        !stderr(&second).contains("Cache hit"),
        "{}",
        stderr(&second)
    );
    assert!(!second.status.success(), "{}", stderr(&second));
}

/// The solver is named by version, not path: the same Z3 reached another
/// way still hits the cache. Unix only, for the symlink.
#[cfg(unix)]
#[test]
fn the_same_solver_at_another_path_shares_the_cache() {
    let Some(z3) = z3() else {
        eprintln!("skipping: z3 not on PATH");
        return;
    };
    let env = Env::new();
    let dir = env.project(RELATIONAL_PANICS);
    let first = env.run(&dir, &["build"], Some(&z3));
    assert!(first.status.success(), "{}", stderr(&first));
    let link = env.root.join("elsewhere-z3");
    std::os::unix::fs::symlink(&z3, &link).unwrap();
    let second = env.run(&dir, &["build"], Some(&link));
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stderr(&second).contains("Cache hit"), "{}", stderr(&second));
}
