//! The `wc` port in `examples/porting/wc/` must behave exactly like the
//! C original it was ported from.
//!
//! Builds `wc.c` with the system C compiler and the fastC port with
//! `fastc build --cc`, runs both on every fixture (and on stdin, several
//! files at once, a missing file and an unreadable one), and compares
//! stdout, stderr and the exit status. Skipped when no C compiler is on PATH. The guide at
//! `documentation/docs/examples/porting-c-utility.md` embeds both sources;
//! `guide_embeds_current_sources` keeps it in sync.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn port_dir() -> PathBuf {
    repo_root().join("examples/porting/wc")
}

fn find_cc() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| {
        Command::new(c)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

fn run(exe: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(port_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    {
        let mut pipe = child.stdin.take().expect("stdin");
        if let Some(bytes) = stdin {
            pipe.write_all(bytes).expect("write stdin");
        }
    }
    child.wait_with_output().expect("wait")
}

fn fixtures() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(port_dir().join("fixtures"))
        .expect("fixtures dir")
        .flatten()
        .map(|e| format!("fixtures/{}", e.file_name().to_string_lossy()))
        .collect();
    names.sort();
    names
}

// The Windows CRT writes CRLF in text mode; fastC writes LF. Preserve
// all other bytes, including non-UTF-8 output and lone carriage returns.
fn output_bytes(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(i, b)| {
            if cfg!(windows) && b == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                None
            } else {
                Some(b)
            }
        })
        .collect()
}

#[test]
fn fastc_port_matches_c_original() {
    let Some(cc) = find_cc() else {
        eprintln!("skipping: no C compiler on PATH");
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let c_exe = work.path().join("wc_c");
    let out = Command::new(cc)
        .args(["-std=c11", "-O2", "-o"])
        .arg(&c_exe)
        .arg(port_dir().join("wc.c"))
        .output()
        .expect("run cc");
    assert!(
        out.status.success(),
        "{cc} wc.c failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let build_dir = work.path().join("build");
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .env("HOME", work.path())
        .env("XDG_CACHE_HOME", work.path())
        .args(["build", "--cc", "--compiler", cc, "-o"])
        .arg(&build_dir)
        .current_dir(port_dir())
        .output()
        .expect("run fastc build");
    assert!(
        out.status.success(),
        "fastc build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let fc_exe = build_dir.join("main");

    let fixtures = fixtures();
    assert!(
        fixtures.len() >= 5,
        "expected the fixture set, found {fixtures:?}"
    );
    let poem = std::fs::read(port_dir().join("fixtures/poem.txt")).unwrap();

    let mut cases: Vec<(String, Vec<String>, Option<Vec<u8>>)> = Vec::new();
    for f in &fixtures {
        cases.push((f.clone(), vec![f.clone()], None));
    }
    cases.push(("stdin".into(), vec![], Some(poem)));
    cases.push(("empty stdin".into(), vec![], Some(Vec::new())));
    cases.push(("all fixtures".into(), fixtures.clone(), None));
    cases.push((
        "missing file".into(),
        vec![fixtures[0].clone(), "fixtures/does-not-exist".into()],
        None,
    ));

    // A file the user may not read (permission bits do not stop root).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = work.path().join("locked.txt");
        std::fs::write(&locked, "secret\n").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&locked).is_err() {
            cases.push((
                "unreadable file".into(),
                vec![locked.display().to_string()],
                None,
            ));
        }
    }

    for (name, args, stdin) in &cases {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let c = run(&c_exe, &args, stdin.as_deref());
        let f = run(&fc_exe, &args, stdin.as_deref());
        assert_eq!(
            output_bytes(&c.stdout),
            output_bytes(&f.stdout),
            "stdout differs for {name}"
        );
        assert_eq!(
            output_bytes(&c.stderr),
            output_bytes(&f.stderr),
            "stderr differs for {name}"
        );
        assert_eq!(
            c.status.code(),
            f.status.code(),
            "exit status differs for {name}"
        );
    }

    // The fixture set covers the edge cases the guide claims it does.
    let out = run(&fc_exe, &["fixtures/no-newline.txt"], None);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "      0       3      19 fixtures/no-newline.txt\n"
    );
    let out = run(&fc_exe, &["fixtures/empty.txt"], None);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "      0       0       0 fixtures/empty.txt\n"
    );
}

#[test]
fn guide_embeds_current_sources() {
    let root = repo_root();
    let page =
        std::fs::read_to_string(root.join("documentation/docs/examples/porting-c-utility.md"))
            .expect("read guide");
    for file in ["wc.c", "src/main.fc"] {
        let src = std::fs::read_to_string(port_dir().join(file)).unwrap();
        assert!(
            page.replace("\r\n", "\n")
                .contains(&src.replace("\r\n", "\n")),
            "porting-c-utility.md must embed the current examples/porting/wc/{file} verbatim"
        );
    }
}
