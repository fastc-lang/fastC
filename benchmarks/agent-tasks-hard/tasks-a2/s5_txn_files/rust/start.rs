use std::io;
use std::path::Path;

/// Write every `(path, contents)` all-or-nothing (see the task).
pub fn apply_batch(files: &[(&Path, &[u8])]) -> io::Result<()> {
    let _ = files;
    Err(io::Error::other("not implemented"))
}
