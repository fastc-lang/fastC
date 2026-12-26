//! `fastc test`: discover, build and run a program's tests (#190, RFC 0006).
//!
//! A test is a function marked `@test`, a function inside a `test { }`
//! block, or a `test "name" { ... }` block. Only named blocks with domains take parameters. Each test
//! returns `void`: it **passes by returning** and **fails by trapping**
//! (a failed `@assert`, a violated contract, a runtime safety check, an
//! explicit non-zero exit, or a crash).
//!
//! The tests of a program are compiled once, into one executable whose
//! `main` ([`runner_main`]) runs the test whose index is its argument.
//! Each test then runs in its own process, so a trap fails that test and
//! nothing else.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::ast::{File, Item, TypeExpr};
use crate::diag::CompileError;
use crate::discharge::DischargeReport;
use crate::verify::{ProveBudget, VerifyLevel};

/// A test function found in a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCase {
    /// What the test is called: the name of a `test "name" { }` block,
    /// or the function's path (`geometry::area_of_unit_square`).
    pub name: String,
    /// The function's path; for a `test "name" { }` block, a generated
    /// `__fc_test_N`.
    pub function: String,
    /// The function's C name in the test program.
    pub c_name: String,
    /// One half-open range per parameter, empty for ordinary tests.
    pub domains: Vec<std::ops::Range<i32>>,
    /// Source file and line of the test.
    pub file: String,
    pub line: u32,
}

impl TestCase {
    /// Size of the declared input space, even if the test stops early.
    fn combinations(&self) -> Option<u64> {
        (!self.domains.is_empty()).then(|| {
            self.domains
                .iter()
                .map(|r| u64::from(r.end.abs_diff(r.start)))
                .product()
        })
    }

    fn display_name(&self) -> String {
        match self.combinations() {
            Some(n) => format!("{} ({n} combinations)", self.name),
            None => self.name.clone(),
        }
    }
}

/// A program compiled for testing: C code with a runner `main`, its tests
/// in index order and the discharge report of the test build.
#[derive(Debug, Clone)]
pub struct TestProgram {
    pub c_code: String,
    pub tests: Vec<TestCase>,
    pub report: DischargeReport,
}

/// Reject test functions `fastc test` cannot run, with a reason each: a
/// test takes only parameters with domains, returns `void`, is not generic, has no
/// `@requires` (nothing calls it, so nothing could establish one), is a
/// free function, and its name is unique.
pub fn check_tests(file: &File, source: &str) -> Result<(), CompileError> {
    let mut errors = Vec::new();
    let mut seen: std::collections::HashMap<String, ()> = std::collections::HashMap::new();
    check_items(&file.items, &mut Vec::new(), source, &mut errors, &mut seen);
    match errors.len() {
        0 => Ok(()),
        1 => Err(errors.remove(0)),
        _ => Err(CompileError::multiple(errors)),
    }
}

fn check_items(
    items: &[Item],
    path: &mut Vec<String>,
    source: &str,
    errors: &mut Vec<CompileError>,
    seen: &mut std::collections::HashMap<String, ()>,
) {
    for item in items {
        match item {
            Item::Fn(f) if f.is_test_entry() => {
                let what = f
                    .test_name
                    .as_ref()
                    .map_or_else(|| format!("test `{}`", f.name), |n| format!("test \"{n}\""));
                let span = f.span.clone();
                let mut fail = |msg: String, hint: &str| {
                    errors.push(CompileError::type_error_with_hint(
                        msg,
                        span.clone(),
                        source,
                        hint,
                    ));
                };
                if path.is_empty() && f.name == "main" {
                    fail(
                        "`main` cannot be a test".to_string(),
                        "the test runner replaces `main`; give the test another name",
                    );
                }
                if !f.generics.is_empty() {
                    fail(
                        format!("{what} is generic"),
                        "a test is a plain function: call the generic function from it instead",
                    );
                }
                if f.params.len() != f.test_domains.len() {
                    fail(
                        format!("{what} takes parameters"),
                        "a test takes no parameters: the runner calls it with none",
                    );
                }
                if !matches!(f.return_type, TypeExpr::Void) {
                    fail(
                        format!("{what} returns `{}`; a test returns `void`", f.return_type),
                        "a test passes by returning and fails by trapping: write `-> void` and \
                         check results with `@assert(cond);` (for example `return x == 4;` \
                         becomes `@assert(x == 4);`)",
                    );
                }
                if !f.requires.is_empty() {
                    fail(
                        format!("{what} has a `@requires`"),
                        "nothing calls a test but the runner, so nothing could establish a \
                         precondition; check the condition with `@assert` in the body",
                    );
                }
                let name = match &f.test_name {
                    Some(n) => n.clone(),
                    None if path.is_empty() => f.name.clone(),
                    None => format!("{}::{}", path.join("::"), f.name),
                };
                if seen.insert(name.clone(), ()).is_some() {
                    fail(
                        format!("two tests are named \"{name}\""),
                        "test names select tests (`fastc test --filter`), so each must be unique",
                    );
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    check_items(body, path, source, errors, seen);
                    path.pop();
                }
            }
            Item::Impl(block) => {
                for m in block.methods.iter().filter(|m| m.is_test) {
                    errors.push(CompileError::type_error_with_hint(
                        format!("method `{}` is marked `@test`", m.name),
                        m.span.clone(),
                        source,
                        "a test must be a free function; call the method from one",
                    ));
                }
            }
            _ => {}
        }
    }
}

/// One test per `@example` that has values (#180): a C function that
/// calls the example's function and, unless it returns the expected
/// value, prints why and traps. Appends the tests to `tests` and returns
/// the C. Named `example: <the example>`.
pub fn example_tests(
    report: &DischargeReport,
    source: &str,
    filename: &str,
    files: &crate::diag::files::SourceFiles,
    tests: &mut Vec<TestCase>,
) -> String {
    let mut c = String::new();
    let mut seen: std::collections::HashSet<String> =
        tests.iter().map(|t| t.name.clone()).collect();
    for (k, e) in report.examples.iter().enumerate() {
        let (Some(want), Some((cty, signed))) = (e.expected, crate::examples::c_type(&e.ret))
        else {
            continue;
        };
        let c_name = format!("fc_example_test_{k}");
        let args: Vec<String> = e
            .args
            .iter()
            .map(|a| crate::examples::c_literal(*a))
            .collect();
        let what = c_string(&format!("fastc: @example failed: {} returned ", e.text));
        let print = if cty == "bool" {
            "fputs(r ? \"true\" : \"false\", stderr);".to_string()
        } else if signed {
            "fprintf(stderr, \"%lld\", (long long)r);".to_string()
        } else {
            "fprintf(stderr, \"%llu\", (unsigned long long)r);".to_string()
        };
        c.push_str(&format!(
            "\nstatic void {c_name}(void) {{\n    {cty} r = {f}({args});\n    \
             if (!(r == ({cty})({want}))) {{\n        fputs({what}, stderr);\n        \
             {print}\n        fputc('\\n', stderr);\n        fc_abort();\n    }}\n}}\n",
            f = crate::c_names::c_global_name(&e.function),
            args = args.join(", "),
            want = crate::examples::c_literal(want),
        ));
        let mut name = format!("example: {}", e.text);
        let mut n = 2;
        while !seen.insert(name.clone()) {
            name = format!("example: {} ({n})", e.text);
            n += 1;
        }
        let (file, line) = match files.locate(e.span.start) {
            Some(f) => (f.path.clone(), line_of(&f.text, e.span.start - f.base)),
            None => (filename.to_string(), line_of(source, e.span.start)),
        };
        tests.push(TestCase {
            name,
            function: e.function.replace("__", "::"),
            c_name,
            domains: Vec::new(),
            file,
            line,
        });
    }
    c
}

/// 1-based line of byte `offset` in `text`.
fn line_of(text: &str, offset: usize) -> u32 {
    let end = offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
        + 1
}

/// A C string literal for `s`.
fn c_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("\\{b:03o}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// The C `main` of a test program: `prog N` runs test `N` and exits 0
/// when it returns; any other argument exits 125. Arguments the program
/// itself would see (`cli::count()`) are just the program name.
pub fn runner_main(tests: &[TestCase]) -> String {
    let mut out = String::from(
        "\n/* fastc test runner (#190): `<program> N` runs test N. */\n\
         int main(int argc, char** argv) {\n    \
         long fc_test_index = -1;\n    \
         if (argc == 2 && argv[1][0] != '\\0') {\n        \
         fc_test_index = 0;\n        \
         for (const char* p = argv[1]; *p != '\\0'; p++) {\n            \
         if (*p < '0' || *p > '9' || fc_test_index > 100000000L) {\n                \
         fc_test_index = -1;\n                \
         break;\n            \
         }\n            \
         fc_test_index = fc_test_index * 10 + (*p - '0');\n        \
         }\n    \
         }\n    \
         fc_args_init(1, argv);\n    \
         switch (fc_test_index) {\n",
    );
    for (i, t) in tests.iter().enumerate() {
        out.push_str(&format!("    case {i}: "));
        let mut args = Vec::new();
        for (j, r) in t.domains.iter().enumerate() {
            let v = format!("fc_domain_{j}");
            out.push_str(&format!(
                "for (int32_t {v} = {}; {v} < {}; ++{v}) ",
                r.start, r.end
            ));
            args.push(v);
        }
        out.push_str(&format!("{}({}); return 0;\n", t.c_name, args.join(", ")));
    }
    out.push_str("    default: return 125;\n    }\n}\n");
    out
}

/// How to run a program's tests.
#[derive(Debug, Clone)]
pub struct TestOptions {
    /// Run only tests whose name contains one of these (all when empty).
    pub filters: Vec<String>,
    /// Include tests with declared parameter domains.
    pub exhaustive: bool,
    /// Allow diagnostic execution with unproven panic claims.
    pub ignore_claims: bool,
    /// Filters must match the whole name.
    pub exact: bool,
    /// List the tests without building or running them.
    pub list_only: bool,
    /// Verification level; `None` means the project's `[verification]
    /// default` (V2 outside a project).
    pub level: Option<VerifyLevel>,
    /// Solver bounds from the command line.
    pub budget: ProveBudget,
    /// Per-test wall-clock limit.
    pub timeout: Duration,
    /// Tests run at the same time (at least 1).
    pub jobs: usize,
    /// C compiler; `None` means the default (`cc`).
    pub compiler: Option<String>,
    /// Extra C compiler flags.
    pub cflags: Vec<String>,
}

impl Default for TestOptions {
    fn default() -> Self {
        TestOptions {
            filters: Vec::new(),
            exhaustive: false,
            ignore_claims: false,
            exact: false,
            list_only: false,
            level: None,
            budget: ProveBudget::default(),
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            jobs: std::thread::available_parallelism().map_or(1, |n| n.get()),
            compiler: None,
            cflags: Vec::new(),
        }
    }
}

/// The default per-test time limit, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Why the tests could not be run. Exit code 2 for `fastc test`.
#[derive(Debug)]
pub enum TestError {
    /// The program, or its tests, failed to compile or verify.
    Compile {
        file: String,
        error: Box<CompileError>,
    },
    /// Anything else: no input, the project, the C compiler.
    Other(String),
}

impl std::fmt::Display for TestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TestError::Compile { file, error } => write!(f, "{file}: {error}"),
            TestError::Other(m) => f.write_str(m),
        }
    }
}

/// How one test ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    TimedOut,
}

impl Outcome {
    /// `"passed"`, `"failed"` or `"timed_out"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::TimedOut => "timed_out",
        }
    }
}

/// The result of one test.
#[derive(Debug, Clone)]
pub struct TestResult {
    /// Index of the test in [`TestRun::tests`].
    pub index: usize,
    pub outcome: Outcome,
    pub duration_ms: u64,
    /// The process's exit code, when it exited.
    pub exit_code: Option<i32>,
    /// The signal that killed it, on Unix.
    pub signal: Option<i32>,
    /// Why it failed, in one line: the runtime's `fastc: ...` message,
    /// or how the process ended.
    pub message: Option<String>,
    pub stdout: String,
    pub stderr: String,
}

/// A finished `fastc test`.
#[derive(Debug, Clone)]
pub struct TestRun {
    /// The entry file.
    pub file: String,
    pub level: VerifyLevel,
    /// Every test of the program.
    pub tests: Vec<TestCase>,
    /// Indices of the tests the filters selected.
    pub selected: Vec<usize>,
    /// Results of the selected tests, in index order (empty when listing).
    pub results: Vec<TestResult>,
    /// Contract obligations of the test build: (proven, runtime).
    pub proven: usize,
    pub runtime: usize,
    /// Panic claims that would normally have blocked this test build.
    pub unproven_claims: Vec<crate::panics::FnPanics>,
}

impl TestRun {
    pub fn passed(&self) -> usize {
        self.count(Outcome::Passed)
    }

    /// Failed or timed out.
    pub fn failed(&self) -> usize {
        self.results.len() - self.passed()
    }

    fn count(&self, o: Outcome) -> usize {
        self.results.iter().filter(|r| r.outcome == o).count()
    }

    /// `fastc test`'s exit code: 0 when every selected test passed (or
    /// none was selected), 1 when one failed. (2, a build failure, is a
    /// [`TestError`].)
    pub fn exit_code(&self) -> i32 {
        if self.failed() > 0 { 1 } else { 0 }
    }
}

/// Does a test name match the filters?
pub fn selected(name: &str, filters: &[String], exact: bool) -> bool {
    filters.is_empty()
        || filters.iter().any(|f| {
            if exact {
                name == f
            } else {
                name.contains(f.as_str())
            }
        })
}

/// Resolve what to test: a `.fc` file, a project directory, or (`None`)
/// the project around the current directory. Returns the entry file.
pub fn resolve_input(input: Option<&Path>) -> Result<PathBuf, TestError> {
    let entry_of = |root: &Path| {
        ["src/main.fc", "src/lib.fc"]
            .iter()
            .map(|rel| root.join(rel))
            .find(|p| p.exists())
    };
    match input {
        Some(p) if p.is_dir() => {
            let manifest = crate::deps::Manifest::find(p).ok_or_else(|| {
                TestError::Other(format!("no fastc.toml in or above {}", p.display()))
            })?;
            let root = manifest.parent().unwrap_or(Path::new("."));
            entry_of(root).ok_or_else(|| {
                TestError::Other(format!(
                    "no src/main.fc or src/lib.fc in {}",
                    root.display()
                ))
            })
        }
        Some(p) => Ok(p.to_path_buf()),
        None => crate::prove::resolve_input(None).ok_or_else(|| {
            TestError::Other(
                "no input file, and no fastc.toml with src/main.fc or src/lib.fc here".into(),
            )
        }),
    }
}

/// Build the tests of `entry` and run the selected ones.
pub fn run(entry: &Path, opts: &TestOptions) -> Result<TestRun, TestError> {
    let filename = entry.display().to_string();
    let source = std::fs::read_to_string(entry)
        .map_err(|e| TestError::Other(format!("cannot read {filename}: {e}")))?;
    let dir = entry
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));

    // Inside a project: its dependencies, `[verification]`, include
    // directories and libraries, as `fastc build` uses them.
    let ctx = match crate::deps::Manifest::find(dir) {
        Some(_) => {
            let mut ctx =
                crate::BuildContext::new(dir).map_err(|e| TestError::Other(e.to_string()))?;
            ctx.set_level_override(opts.level);
            ctx.set_budget_override(opts.budget);
            ctx.fetch_dependencies()
                .map_err(|e| TestError::Other(e.to_string()))?;
            Some(ctx)
        }
        None => None,
    };
    let (policy, budget, dep_dirs) = match &ctx {
        Some(ctx) => (
            ctx.verify_policy(false),
            ctx.prove_budget(),
            ctx.dependency_dirs(),
        ),
        None => (
            crate::prove::policy_for(&filename, opts.level),
            crate::prove::budget_for(&filename, opts.budget),
            Vec::new(),
        ),
    };
    if !policy.level.checks_contracts() {
        return Err(TestError::Other(format!(
            "`fastc test` runs at V1 or above: at {} `@assert` and contracts are not checked, \
             so no test could fail. Pass `--level V1` or `--level V2`.",
            policy.level
        )));
    }

    if let Some(e) = budget.solver_error() {
        return Err(TestError::Other(e));
    }
    let z3 = crate::discharge::SmtBackend::detect_for(budget.solver()).is_available();
    let mut cfg = crate::discharge::DischargeConfig {
        enable: policy.level >= VerifyLevel::V2 && z3,
        syntactic: true,
        cache_root: crate::prove::cache_root_for(entry),
        lint_smt: false,
        ..Default::default()
    };
    budget.apply(&mut cfg);

    eprintln!(
        "Compiling tests: {} (verification {})",
        filename, policy.level
    );
    let program = crate::driver::compile_test_runner(
        &source,
        &filename,
        dep_dirs,
        &cfg,
        &policy,
        opts.ignore_claims,
    )
    .map_err(|error| TestError::Compile {
        file: filename.clone(),
        error: Box::new(error),
    })?;
    run_program(entry, opts, ctx.as_ref(), policy.level, program)
}

pub(crate) fn run_program(
    entry: &Path,
    opts: &TestOptions,
    ctx: Option<&crate::BuildContext>,
    level: VerifyLevel,
    program: TestProgram,
) -> Result<TestRun, TestError> {
    let filename = entry.display().to_string();
    let selected_idx: Vec<usize> = program
        .tests
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            (opts.exhaustive || t.domains.is_empty())
                && selected(&t.name, &opts.filters, opts.exact)
        })
        .map(|(i, _)| i)
        .collect();
    let mut run = TestRun {
        file: filename,
        level,
        tests: program.tests.clone(),
        selected: selected_idx,
        results: Vec::new(),
        proven: program.report.proven_count(),
        runtime: program.report.obligations.len() - program.report.proven_count(),
        unproven_claims: program
            .report
            .panics
            .into_iter()
            .filter(|v| !v.proven && !v.deferred())
            .collect(),
    };
    if opts.list_only || run.selected.is_empty() {
        return Ok(run);
    }

    let exe = build_executable(entry, &program.c_code, ctx, opts)?;
    run.results = execute(&exe, &run.selected, opts);
    if ctx.is_none()
        && let Some(dir) = exe.parent()
    {
        // A single file's test program lives in a temporary directory.
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(run)
}

/// Write the test program's C next to the project's build output
/// (`build/test/`), or into a temporary directory for a single file, and
/// compile it.
fn build_executable(
    entry: &Path,
    c_code: &str,
    ctx: Option<&crate::BuildContext>,
    opts: &TestOptions,
) -> Result<PathBuf, TestError> {
    let io = |e: std::io::Error| TestError::Other(e.to_string());
    let stem = entry
        .file_stem()
        .map_or("main".into(), |s| s.to_string_lossy().into_owned());
    let out_dir = match ctx {
        Some(ctx) => ctx.root().join("build").join("test"),
        None => std::env::temp_dir().join(format!("fastc-test-{}-{stem}", std::process::id())),
    };
    std::fs::create_dir_all(&out_dir).map_err(io)?;
    let c_file = out_dir.join(format!("{stem}_test.c"));
    std::fs::write(&c_file, c_code).map_err(io)?;
    crate::runtime::write_next_to(&c_file).map_err(io)?;

    let compiler = opts
        .compiler
        .clone()
        .unwrap_or_else(crate::build::default_c_compiler);
    let cflags: Vec<&str> = opts.cflags.iter().map(String::as_str).collect();
    let (include_dirs, link_libs) = match ctx {
        Some(ctx) => (
            ctx.include_dirs()
                .map_err(|e| TestError::Other(e.to_string()))?,
            ctx.link_libs()
                .map_err(|e| TestError::Other(e.to_string()))?,
        ),
        None => (Vec::new(), Vec::new()),
    };
    crate::build::cc_compile_with(
        &c_file,
        &crate::build::CcInvocation {
            compiler: &compiler,
            prefix_args: &[],
            cflags: &cflags,
            release: false,
            output_ext: "",
            include_dirs: &include_dirs,
            link_libs: &link_libs,
        },
    )
    .map_err(|e| TestError::Other(e.to_string()))
}

/// Run the selected tests, `opts.jobs` at a time, each in its own process.
fn execute(exe: &Path, selected: &[usize], opts: &TestOptions) -> Vec<TestResult> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(selected.len()));
    let jobs = opts.jobs.clamp(1, selected.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&index) = selected.get(k) else {
                        break;
                    };
                    let r = run_one(exe, index, opts.timeout);
                    results.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|r| r.index);
    results
}

/// The most output kept per stream.
const MAX_OUTPUT: usize = 64 * 1024;

fn run_one(exe: &Path, index: usize, timeout: Duration) -> TestResult {
    let started = Instant::now();
    let failed = |message: String| TestResult {
        index,
        outcome: Outcome::Failed,
        duration_ms: 0,
        exit_code: None,
        signal: None,
        message: Some(message),
        stdout: String::new(),
        stderr: String::new(),
    };
    let mut child = match Command::new(exe)
        .arg(index.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return failed(format!("could not start {}: {e}", exe.display())),
    };
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                timed_out = true;
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => break None,
        }
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    let text = |h: std::thread::JoinHandle<Vec<u8>>| {
        let mut b = h.join().unwrap_or_default();
        b.truncate(MAX_OUTPUT);
        String::from_utf8_lossy(&b).into_owned()
    };
    let (stdout, stderr) = (text(out), text(err));
    let exit_code = status.and_then(|s| s.code());
    let signal = status.as_ref().and_then(signal_of);
    let runtime_message = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("fastc: "))
        .map(str::to_string);
    let (outcome, message) = if timed_out {
        (
            Outcome::TimedOut,
            Some(format!("timed out after {} ms", timeout.as_millis())),
        )
    } else if exit_code == Some(0) {
        (Outcome::Passed, None)
    } else {
        let how = match (exit_code, signal) {
            (_, Some(sig)) => format!("killed by signal {sig}{}", signal_name(sig)),
            (Some(3), None) if cfg!(windows) => "exited with code 3 (a trap)".to_string(),
            (Some(c), None) => format!("exited with code {c}"),
            (None, None) => "ended without an exit code".to_string(),
        };
        (Outcome::Failed, Some(runtime_message.unwrap_or(how)))
    };
    TestResult {
        index,
        outcome,
        duration_ms,
        exit_code,
        signal,
        message,
        stdout,
        stderr,
    }
}

#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_of(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

fn signal_name(sig: i32) -> &'static str {
    match sig {
        6 => " (SIGABRT)",
        8 => " (SIGFPE)",
        9 => " (SIGKILL)",
        11 => " (SIGSEGV)",
        _ => "",
    }
}

/// The human-readable report.
pub fn render_text(run: &TestRun, list_only: bool) -> String {
    let mut out = String::new();
    for claim in &run.unproven_claims {
        out.push_str(&format!(
            "warning: {}: @panics(never) not proven (--ignore-claims)\n",
            claim.function
        ));
        for site in &claim.blocking {
            out.push_str(&format!("  {}\n", site.describe()));
        }
    }
    if list_only {
        for &i in &run.selected {
            let t = &run.tests[i];
            out.push_str(&format!("{}  ({}:{})\n", t.display_name(), t.file, t.line));
        }
        out.push_str(&format!(
            "{} test(s), {} filtered out\n",
            run.selected.len(),
            run.tests.len() - run.selected.len()
        ));
        return out;
    }
    out.push_str(&format!(
        "running {} test(s) (verification {})\n",
        run.selected.len(),
        run.level
    ));
    for r in &run.results {
        let t = &run.tests[r.index];
        let word = match r.outcome {
            Outcome::Passed => "ok",
            Outcome::Failed => "FAILED",
            Outcome::TimedOut => "TIMED OUT",
        };
        out.push_str(&format!(
            "test {} ... {} ({} ms)\n",
            t.display_name(),
            word,
            r.duration_ms
        ));
    }
    let failures: Vec<&TestResult> = run
        .results
        .iter()
        .filter(|r| r.outcome != Outcome::Passed)
        .collect();
    if !failures.is_empty() {
        out.push_str("\nfailures:\n");
        for r in &failures {
            let t = &run.tests[r.index];
            out.push_str(&format!(
                "\n---- {} ({}:{}) ----\n",
                t.display_name(),
                t.file,
                t.line
            ));
            if let Some(m) = &r.message {
                out.push_str(&format!("{m}\n"));
            }
            if !r.stdout.is_empty() {
                out.push_str(&format!("stdout:\n{}", ensure_nl(&r.stdout)));
            }
            let only_message = r.message.as_deref().map(|m| format!("{m}\n"));
            if !r.stderr.is_empty() && only_message.as_deref() != Some(r.stderr.as_str()) {
                out.push_str(&format!("stderr:\n{}", ensure_nl(&r.stderr)));
            }
        }
    }
    out.push_str(&format!(
        "\ntest result: {}. {} passed; {} failed; {} filtered out\n",
        if failures.is_empty() { "ok" } else { "FAILED" },
        run.passed(),
        run.failed(),
        run.tests.len() - run.selected.len()
    ));
    out
}

fn ensure_nl(s: &str) -> String {
    if s.ends_with('\n') {
        s.to_string()
    } else {
        format!("{s}\n")
    }
}

/// The JSON report (`--output-format json`, the MCP `test` tool). Its
/// fields are a stable interface; see `documentation/docs/cli/test.md`.
pub fn render_json(run: &TestRun, list_only: bool) -> serde_json::Value {
    let case = |t: &TestCase| {
        let mut v = serde_json::json!({
            "name": t.name,
            "function": t.function,
            "file": t.file,
            "line": t.line,
        });
        if let Some(n) = t.combinations() {
            v["combinations"] = n.into();
        }
        v
    };
    let tests: Vec<serde_json::Value> = if list_only {
        run.selected.iter().map(|&i| case(&run.tests[i])).collect()
    } else {
        run.results
            .iter()
            .map(|r| {
                let mut v = case(&run.tests[r.index]);
                let m = v.as_object_mut().expect("object");
                m.insert("outcome".into(), r.outcome.as_str().into());
                m.insert("duration_ms".into(), r.duration_ms.into());
                m.insert("exit_code".into(), r.exit_code.into());
                m.insert("signal".into(), r.signal.into());
                m.insert("message".into(), r.message.clone().into());
                m.insert("stdout".into(), r.stdout.clone().into());
                m.insert("stderr".into(), r.stderr.clone().into());
                v
            })
            .collect()
    };
    let status = if list_only {
        "listed"
    } else if run.failed() > 0 {
        "failed"
    } else {
        "passed"
    };
    let mut report = serde_json::json!({
        "status": status,
        "file": run.file,
        "level": run.level.as_str(),
        "summary": {
            "total": run.tests.len(),
            "selected": run.selected.len(),
            "passed": run.passed(),
            "failed": run.count(Outcome::Failed),
            "timed_out": run.count(Outcome::TimedOut),
            "filtered_out": run.tests.len() - run.selected.len(),
        },
        "obligations": {
            "proven": run.proven,
            "runtime": run.runtime,
        },
        "tests": tests,
    });
    if !run.unproven_claims.is_empty() {
        report["unproven_claims"] = run.unproven_claims.iter().map(|v| v.to_json()).collect();
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_match_substrings_or_whole_names() {
        let f = vec!["add".to_string()];
        assert!(selected("adds two", &f, false));
        assert!(!selected("adds two", &f, true));
        assert!(selected("add", &f, true));
        assert!(selected("anything", &[], true));
    }

    #[test]
    fn c_strings_are_escaped() {
        assert_eq!(c_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(c_string("é"), "\"\\303\\251\"");
        assert_eq!(line_of("a\nb\nc", 4), 3);
    }

    #[test]
    fn runner_dispatches_by_index() {
        let t = TestCase {
            name: "a".into(),
            function: "a".into(),
            c_name: "a".into(),
            domains: Vec::new(),
            file: "x.fc".into(),
            line: 1,
        };
        let c = runner_main(&[t]);
        assert!(c.contains("case 0: a(); return 0;"));
        assert!(c.contains("default: return 125;"));
    }
}
