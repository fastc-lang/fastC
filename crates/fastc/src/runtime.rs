//! The C runtime header (`fastc_runtime.h`) that generated C includes.
//!
//! The header is compiled into the `fastc` binary, so an installed
//! compiler (`cargo install`, a release download) needs no separate
//! runtime directory. `fastc build` and `fastc compile -o FILE` write
//! it next to the generated `.c` file, where `#include
//! "fastc_runtime.h"` finds it without any `-I` flag.
//!
//! Setting `FASTC_RUNTIME=<dir>` opts out: the header in `<dir>` is
//! used instead (via `-I`), for projects that customise the runtime.

use std::path::{Path, PathBuf};

/// File name the generated C includes.
pub const FILE_NAME: &str = "fastc_runtime.h";

/// The runtime header this compiler was built with.
///
/// The canonical copy lives inside the crate (`crates/fastc/runtime/`)
/// so `cargo package` / `cargo publish` include it. The repository's
/// top-level `runtime/fastc_runtime.h` is a copy for C users and
/// in-tree tests; `top_level_runtime_copy_matches` keeps the two in
/// sync.
pub const HEADER: &str = include_str!("../runtime/fastc_runtime.h");

/// The `FASTC_RUNTIME` override directory, if set and it exists.
pub fn override_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("FASTC_RUNTIME")?);
    dir.exists().then_some(dir)
}

/// Write the runtime header into `dir` (skipped when an identical
/// copy is already there, so timestamps stay put for `make`). Returns
/// the header path.
pub fn write_into(dir: &Path) -> std::io::Result<PathBuf> {
    let path = dir.join(FILE_NAME);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(HEADER) {
        std::fs::write(&path, HEADER)?;
    }
    Ok(path)
}

/// Write the runtime header next to the C file at `c_file`, unless
/// `FASTC_RUNTIME` points at a custom runtime or `c_file` is not a
/// regular file (such as `/dev/null`). Returns the path
/// written, or `None` when the override is in effect.
pub fn write_next_to(c_file: &Path) -> std::io::Result<Option<PathBuf>> {
    if override_dir().is_some() {
        return Ok(None);
    }
    // `-o /dev/null` and other special files: nothing to put a header
    // next to.
    if let Ok(meta) = std::fs::metadata(c_file)
        && !meta.is_file()
    {
        return Ok(None);
    }
    let dir = match c_file.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    write_into(dir).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_header_is_the_runtime() {
        assert!(HEADER.contains("#ifndef FASTC_RUNTIME_H"));
        assert!(HEADER.contains("fc_trap"));
    }

    /// `runtime/fastc_runtime.h` at the repository root must be an exact
    /// copy of the embedded header. After editing one, copy it over the
    /// other: `cp crates/fastc/runtime/fastc_runtime.h runtime/`.
    #[test]
    fn top_level_runtime_copy_matches() {
        let top =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/fastc_runtime.h");
        // Not present when building from a published crate.
        let Ok(copy) = std::fs::read_to_string(&top) else {
            return;
        };
        assert_eq!(
            copy.replace("\r\n", "\n"),
            HEADER.replace("\r\n", "\n"),
            "runtime/fastc_runtime.h and crates/fastc/runtime/fastc_runtime.h differ; \
             copy crates/fastc/runtime/fastc_runtime.h over runtime/fastc_runtime.h"
        );
    }

    #[test]
    fn write_into_creates_and_keeps_identical_copy() {
        let dir = tempfile::tempdir().unwrap();
        let p = write_into(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), HEADER);
        let before = std::fs::metadata(&p).unwrap().modified().unwrap();
        write_into(dir.path()).unwrap();
        let after = std::fs::metadata(&p).unwrap().modified().unwrap();
        assert_eq!(before, after, "identical header is not rewritten");
    }
}
