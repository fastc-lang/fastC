//! `fastc new --template parser|out-param|state-machine` (since 1.6): each
//! starter program passes V3 as written, its tests pass, and the copies in
//! `examples/templates/` are the same programs.

use std::path::Path;
use std::process::Command;

const TEMPLATES: [(&str, &str); 3] = [
    ("parser", "parser.fc"),
    ("out-param", "out_param.fc"),
    ("state-machine", "state_machine.fc"),
];

fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir).env("XDG_CACHE_HOME", dir.join("xdg"));
    cmd
}

fn on_path(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn print_matches_the_examples() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = tempfile::tempdir().unwrap();
    for (name, file) in TEMPLATES {
        let out = fastc(tmp.path())
            .args(["new", "--print", "--template", name])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let example = std::fs::read_to_string(repo.join("examples/templates").join(file)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), example, "{name}");
    }
    // --print needs a program template.
    let out = fastc(tmp.path())
        .args(["new", "--print", "--template", "cmake"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn each_template_passes_v3_and_its_tests() {
    if !on_path("z3") {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    for (name, _) in TEMPLATES {
        let proj = format!("p_{}", name.replace('-', "_"));
        let out = fastc(tmp.path())
            .args(["new", &proj, "--template", name, "--no-agent-files"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let dir = tmp.path().join(&proj);
        let out = fastc(&dir)
            .args(["prove", "--level", "V3", "--output-format", "json"])
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["verdict"]["passes"], true, "{name}: {}", v["verdict"]);
        assert_eq!(v["safety_checks"]["kept"], 0, "{name}");
        if on_path("cc") || on_path("gcc") {
            let out = fastc(&dir).args(["test"]).output().unwrap();
            assert!(
                out.status.success(),
                "{name}: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[test]
fn a_program_template_needs_a_binary_project() {
    let tmp = tempfile::tempdir().unwrap();
    let out = fastc(tmp.path())
        .args(["new", "l", "--type", "lib", "--template", "parser"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    // The build-system values still work, and `--build` picks one for a
    // program template.
    let out = fastc(tmp.path())
        .args(["new", "b", "--template", "cmake", "--no-agent-files"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(tmp.path().join("b/CMakeLists.txt").exists());
    let out = fastc(tmp.path())
        .args([
            "new",
            "c",
            "--template",
            "parser",
            "--build",
            "meson",
            "--no-agent-files",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(tmp.path().join("c/meson.build").exists());
}
