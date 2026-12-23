use std::io;
use std::path::Path;

/// Replace the contents of the file at `path` with `data` (see the task).
pub fn replace_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let _ = (path, data);
    Err(io::Error::other("not implemented"))
}
