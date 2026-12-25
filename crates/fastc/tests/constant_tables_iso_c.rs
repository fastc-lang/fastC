//! A constant table whose elements are structs (a table of slices,
//! `arr(slice(u8), N)`) is valid ISO C: each element is a brace
//! initializer, not a compound literal, which is not a constant
//! expression (`-Wpedantic` and MSVC reject it in a static initializer).
//! Built with every C compiler of the host (or `FASTC_TEST_CC`), warnings
//! as errors.

mod common;

use std::process::Command;

#[test]
fn constant_table_of_slices_is_iso_c() {
    let compilers = common::compilers();
    if compilers.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let root = common::workspace_root();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("t.fc");
    std::fs::write(
        &src,
        "const WORDS: arr(slice(u8), 3) = [bytes(\"fn\"), bytes(\"let\"), bytes(\"x\")];\n\
         fn main() -> i32 {\n\
             let n: usize = 0;\n\
             for (let i: usize = 0; i < 3; i += 1) {\n\
                 n += at(WORDS, i).len;\n\
             }\n\
             return cast(i32, n) - 6;\n\
         }\n",
    )
    .unwrap();
    let c_file = dir.path().join("t.c");
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(&c_file).unwrap();
    assert!(
        c.contains("WORDS[3] = {{ .data = "),
        "a table of slices is a list of brace initializers:\n{}",
        c.lines().find(|l| l.contains("WORDS[3]")).unwrap_or("")
    );
    let runtime = root.join("runtime");
    for cc in &compilers {
        let exe = common::exe_path(dir.path(), &format!("t_{}", cc.name));
        cc.must_build("table", &c_file, &[runtime.as_path()], &exe, &[]);
        let status = Command::new(&exe).status().unwrap();
        assert_eq!(status.code(), Some(0), "{}", cc.name);
    }
}
