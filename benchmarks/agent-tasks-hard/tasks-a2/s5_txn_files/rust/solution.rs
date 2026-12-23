use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn suffixed(p: &Path, s: &str) -> PathBuf {
    let mut n: OsString = p.as_os_str().to_owned();
    n.push(s);
    PathBuf::from(n)
}

pub fn apply_batch(files: &[(&Path, &[u8])]) -> io::Result<()> {
    let tmp: Vec<PathBuf> = files.iter().map(|(p, _)| suffixed(p, ".tmp")).collect();
    let bak: Vec<PathBuf> = files.iter().map(|(p, _)| suffixed(p, ".bak")).collect();
    let mut had = Vec::new();
    let mut made = 0;
    let mut renamed = 0;
    let r = (|| -> io::Result<()> {
        for (i, (p, data)) in files.iter().enumerate() {
            match fs::read(p) {
                Ok(old) => {
                    had.push(true);
                    made = i + 1;
                    fs::write(&bak[i], old)?;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    had.push(false);
                    made = i + 1;
                }
                Err(e) => return Err(e),
            }
            fs::write(&tmp[i], data)?;
        }
        for (i, (p, _)) in files.iter().enumerate() {
            fs::rename(&tmp[i], p)?;
            renamed = i + 1;
        }
        Ok(())
    })();
    match r {
        Ok(()) => {
            for i in 0..files.len() {
                if had[i] {
                    let _ = fs::remove_file(&bak[i]);
                }
            }
            Ok(())
        }
        Err(e) => {
            for i in 0..renamed {
                if had[i] {
                    let _ = fs::rename(&bak[i], files[i].0);
                } else {
                    let _ = fs::remove_file(files[i].0);
                }
            }
            for i in renamed..made {
                let _ = fs::remove_file(&tmp[i]);
                if had[i] {
                    let _ = fs::remove_file(&bak[i]);
                }
            }
            Err(e)
        }
    }
}
