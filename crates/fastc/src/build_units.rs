//! Building a program split into translation units (RFC 0015 phase 3):
//! each unit is compiled to an object on its own, objects are cached by
//! content, compiled in parallel, and linked; the link is skipped when
//! nothing it reads changed.
//!
//! A dev build (`fastc build`, `fastc run`, without `--release`) writes
//! the units next to the single C file, in `build/<stem>.units/`
//! ([`crate::emit::Units`]): the shared header, one `.c` per source file
//! and a manifest of their hashes. `fastc build --cc` then compiles each
//! unit whose object is not cached and links. A release build compiles the
//! single file, as before: splitting it would lose inlining across modules
//! at `-O2`.
//!
//! ## Object cache
//!
//! `<project>/.fastc/cache/obj/<key>.o` (`.obj` for `cl` and `clang-cl`),
//! keyed by SHA-256 of: the unit's text (its `#line` directives name the
//! source files), the shared header's, the runtime header's, every file in
//! the `[build] include_dirs`, the compiler (resolved path, size and
//! modification time), every compiler argument and the unit's path (debug
//! information records it). A unit compiles to a temporary file renamed
//! into place, so a concurrent build never links half an object. Deleting
//! the directory only costs a recompile.
//!
//! ## Link
//!
//! The link's inputs (the objects' keys, the arguments, the compiler) are
//! hashed into `<stem>.units/link.key`; when the executable exists and the
//! hash is unchanged, it is not linked again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::build::{BuildError, CcFlavor, CcInvocation};
use crate::emit::Units;

/// Bumped whenever an object's key or the layout changes.
const FORMAT: &str = "fastc-obj-v1";

/// The units' manifest: file name to SHA-256 of its text.
const MANIFEST: &str = "units.json";

/// The link's key, next to the units.
const LINK_KEY: &str = "link.key";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn sha(bytes: &[u8]) -> String {
    hex(&crate::db::sha256(bytes))
}

/// The directory the units of the C file `c_file` are written to.
pub fn units_dir(c_file: &Path) -> PathBuf {
    let stem = c_file.file_stem().unwrap_or_default().to_string_lossy();
    c_file.with_file_name(format!("{}.units", stem))
}

/// Write `units` into `dir`: each file whose text changed, the runtime
/// header, and the manifest; files of earlier builds that are no longer
/// units are removed.
pub fn write_units(dir: &Path, units: &Units) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let old: BTreeMap<String, String> = std::fs::read_to_string(dir.join(MANIFEST))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut manifest: BTreeMap<String, String> = BTreeMap::new();
    for (name, text) in std::iter::once(&units.header).chain(units.units.iter()) {
        let hash = sha(text.as_bytes());
        let path = dir.join(name);
        if old.get(name) != Some(&hash) || !path.exists() {
            crate::build_cache::write_atomic(&path, text)?;
        }
        manifest.insert(name.clone(), hash);
    }
    for name in old.keys().filter(|n| !manifest.contains_key(*n)) {
        let _ = std::fs::remove_file(dir.join(name));
    }
    if crate::runtime::override_dir().is_none() {
        crate::runtime::write_into(dir)?;
    }
    crate::build_cache::write_atomic(
        &dir.join(MANIFEST),
        &serde_json::to_string(&manifest).unwrap_or_default(),
    )
}

/// Remove the units of an earlier dev build (a release build compiles the
/// single file).
pub fn remove_units(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// The compiler as part of a key: its resolved path, size and
/// modification time.
fn compiler_identity(compiler: &str) -> String {
    let path = which(compiler).unwrap_or_else(|| PathBuf::from(compiler));
    let meta = std::fs::metadata(&path).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}:{}:{}", path.display(), len, mtime)
}

fn which(cmd: &str) -> Option<PathBuf> {
    let p = Path::new(cmd);
    if p.components().count() > 1 {
        return p.exists().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        vec![String::new(), ".exe".to_string()]
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
        exts.iter()
            .map(|e| dir.join(format!("{}{}", cmd, e)))
            .find(|c| c.is_file())
    })
}

/// SHA-256 over every file under the include directories (sorted by
/// path), or `None` past a size where hashing them would cost more than
/// compiling: then nothing is cached.
fn include_dirs_hash(dirs: &[PathBuf]) -> Option<String> {
    const MAX_FILES: usize = 4096;
    const MAX_BYTES: u64 = 64 << 20;
    let mut files = Vec::new();
    let mut stack: Vec<PathBuf> = dirs.to_vec();
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.push(p);
            }
            if files.len() > MAX_FILES {
                return None;
            }
        }
    }
    files.sort();
    let mut total = 0u64;
    let mut text = String::new();
    for f in files {
        let bytes = std::fs::read(&f).ok()?;
        total += bytes.len() as u64;
        if total > MAX_BYTES {
            return None;
        }
        text.push_str(&format!("{}\0{}\n", f.display(), sha(&bytes)));
    }
    Some(sha(text.as_bytes()))
}

/// The arguments compiling one unit takes besides its source and object
/// (`-c`, optimization, include directories, user flags), and the
/// libraries the link adds.
fn compile_args(flavor: CcFlavor, inv: &CcInvocation<'_>, runtime: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = inv.prefix_args.iter().map(|a| a.to_string()).collect();
    match flavor {
        CcFlavor::Gnu => {
            args.push("-c".to_string());
            if let Some(dir) = runtime {
                args.push("-I".to_string());
                args.push(dir.to_string());
            }
            if inv.release {
                args.extend(["-O2", "-DNDEBUG"].map(String::from));
            } else {
                args.extend(["-g", "-O0"].map(String::from));
            }
            args.extend(fp_args(flavor, inv.compiler));
        }
        CcFlavor::Msvc => {
            args.extend(["/nologo", "/std:c11", "/utf-8", "/c"].map(String::from));
            args.extend(fp_args(flavor, inv.compiler));
            if let Some(dir) = runtime {
                args.push(format!("/I{dir}"));
            }
            if inv.release {
                args.extend(["/O2", "/DNDEBUG"].map(String::from));
            } else {
                args.extend(["/Od", "/Z7"].map(String::from));
            }
        }
    }
    for dir in inv.include_dirs {
        match flavor {
            CcFlavor::Gnu => {
                args.push("-I".to_string());
                args.push(dir.display().to_string());
            }
            CcFlavor::Msvc => args.push(format!("/I{}", dir.display())),
        }
    }
    args.extend(inv.cflags.iter().map(|f| f.to_string()));
    args
}

/// Floats are IEEE 754 with every operation rounded on its own (RFC 0020),
/// as for the single file: `-ffp-contract=off` (gcc contracts `a * b + c`
/// into a fused multiply-add by default; tcc never does and doesn't take
/// the flag), `/fp:precise` for `cl` and `clang-cl`. Every unit's compile
/// and the link pass it, so a link-time optimization (`--cflags -flto`)
/// keeps it too.
fn fp_args(flavor: CcFlavor, compiler: &str) -> Vec<String> {
    match flavor {
        CcFlavor::Gnu if crate::build::is_tcc(compiler) => vec![],
        CcFlavor::Gnu => vec!["-ffp-contract=off".to_string()],
        CcFlavor::Msvc => vec!["/fp:precise".to_string()],
    }
}

/// The libraries a link adds after the objects: `[build] link_libs`, and
/// the math library (Winsock on Windows), as for the single file.
fn link_libs(flavor: CcFlavor, inv: &CcInvocation<'_>) -> Vec<String> {
    let windows_target = inv
        .prefix_args
        .iter()
        .find_map(|a| a.strip_prefix("--target="))
        .map_or(cfg!(windows), |t| t.contains("windows"));
    let mut out: Vec<String> = inv
        .link_libs
        .iter()
        .map(|lib| match flavor {
            CcFlavor::Gnu => format!("-l{lib}"),
            CcFlavor::Msvc => format!("{lib}.lib"),
        })
        .collect();
    if flavor == CcFlavor::Gnu {
        out.push(if windows_target { "-lws2_32" } else { "-lm" }.to_string());
    }
    out
}

/// How many units compile at once: `FASTC_CC_JOBS` when set to a positive
/// number, else the available parallelism, at most 16.
fn jobs() -> usize {
    std::env::var("FASTC_CC_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(16)
        })
}

/// Compile the units in `dir` (written by [`write_units`]) and link them
/// into `executable`, compiling only the units whose object is not in
/// `project_root`'s object cache, and linking only when the objects or the
/// arguments changed.
pub fn cc_compile_units(
    dir: &Path,
    project_root: &Path,
    executable: &Path,
    inv: &CcInvocation<'_>,
) -> Result<PathBuf, BuildError> {
    let io = |e: std::io::Error| BuildError::Io(e.to_string());
    let manifest: BTreeMap<String, String> = std::fs::read_to_string(dir.join(MANIFEST))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| BuildError::Io(format!("no {} in {}", MANIFEST, dir.display())))?;
    let flavor = CcFlavor::of(inv.compiler);
    let runtime_dir = crate::runtime::override_dir();
    let runtime_text = match &runtime_dir {
        Some(d) => std::fs::read_to_string(d.join(crate::runtime::FILE_NAME)).unwrap_or_default(),
        None => crate::runtime::HEADER.to_string(),
    };
    let runtime_arg = runtime_dir.as_ref().map(|d| d.display().to_string());
    let args = compile_args(flavor, inv, runtime_arg.as_deref());
    let headers: Vec<(&String, &String)> =
        manifest.iter().filter(|(n, _)| n.ends_with(".h")).collect();
    let cacheable = include_dirs_hash(inv.include_dirs);
    let identity = compiler_identity(inv.compiler);
    let obj_ext = match flavor {
        CcFlavor::Gnu => "o",
        CcFlavor::Msvc => "obj",
    };
    let cache = project_root.join(".fastc").join("cache").join("obj");
    std::fs::create_dir_all(&cache).map_err(io)?;
    let shared = format!(
        "{}\0{}\0{}\0{}\0{}\0{:?}",
        FORMAT,
        headers
            .iter()
            .map(|(n, h)| format!("{}={}", n, h))
            .collect::<Vec<_>>()
            .join(","),
        sha(runtime_text.as_bytes()),
        cacheable.as_deref().unwrap_or("uncached"),
        identity,
        args
    );

    // Each unit's object: cached, or to compile.
    let mut objects: Vec<(String, PathBuf)> = Vec::new();
    let mut todo: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    for (name, hash) in manifest.iter().filter(|(n, _)| n.ends_with(".c")) {
        let src = std::path::absolute(dir.join(name)).map_err(io)?;
        let key = sha(format!("{}\0{}\0{}", shared, hash, src.display()).as_bytes());
        let obj = cache.join(format!("{}.{}", key, obj_ext));
        if cacheable.is_none() || !obj.is_file() {
            todo.push((src, obj.clone(), dir.join(name)));
        } else {
            crate::cache_admin::touch(&obj);
        }
        objects.push((key, obj));
    }

    eprintln!(
        "Compiling C code with {}: {} of {} unit(s)...",
        inv.compiler,
        todo.len(),
        objects.len()
    );
    // The command of each unit compiled, as the single file's is printed.
    for (_, _, shown) in &todo {
        eprintln!("  {} {} {}", inv.compiler, args.join(" "), shown.display());
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs().min(todo.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((src, obj, _)) = todo.get(i) else {
                        break;
                    };
                    if let Err(e) = compile_one(inv.compiler, flavor, &args, src, obj) {
                        failures.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    if !failures.is_empty() {
        return Err(BuildError::CcError(failures.join("\n")));
    }

    // Link, unless the executable is up to date.
    let mut link_args: Vec<String> = inv.prefix_args.iter().map(|a| a.to_string()).collect();
    match flavor {
        CcFlavor::Gnu => {
            link_args.extend(objects.iter().map(|(_, o)| o.display().to_string()));
            link_args.push("-o".to_string());
            link_args.push(executable.display().to_string());
            if !inv.release {
                link_args.push("-g".to_string());
            }
            link_args.extend(fp_args(flavor, inv.compiler));
        }
        CcFlavor::Msvc => {
            link_args.push("/nologo".to_string());
            link_args.extend(fp_args(flavor, inv.compiler));
            link_args.extend(objects.iter().map(|(_, o)| o.display().to_string()));
            link_args.push(format!("/Fe{}", executable.display()));
        }
    }
    link_args.extend(inv.cflags.iter().map(|f| f.to_string()));
    link_args.extend(link_libs(flavor, inv));
    let link_key = sha(format!("{}\0{}\0{:?}", FORMAT, identity, link_args).as_bytes());
    let key_path = dir.join(LINK_KEY);
    let up_to_date = cacheable.is_some()
        && executable.is_file()
        && std::fs::read_to_string(&key_path).ok().as_deref() == Some(link_key.as_str());
    if up_to_date {
        eprintln!("  Up to date: {}", executable.display());
        return Ok(executable.to_path_buf());
    }
    let _ = std::fs::remove_file(&key_path);
    eprintln!("  Linking {} object(s)", objects.len());
    // The objects' paths are content hashes: shown as a count.
    let shown: Vec<String> = link_args
        .iter()
        .filter(|a| !objects.iter().any(|(_, o)| o.display().to_string() == **a))
        .cloned()
        .collect();
    let first_obj = link_args
        .iter()
        .position(|a| objects.iter().any(|(_, o)| o.display().to_string() == *a))
        .unwrap_or(0);
    let mut line: Vec<String> = shown[..first_obj.min(shown.len())].to_vec();
    line.push(format!("[{} objects]", objects.len()));
    line.extend(shown[first_obj.min(shown.len())..].iter().cloned());
    eprintln!("  {} {}", inv.compiler, line.join(" "));
    let out = Command::new(inv.compiler)
        .args(&link_args)
        .output()
        .map_err(|e| BuildError::CcError(format!("failed to run {}: {}", inv.compiler, e)))?;
    if !out.status.success() {
        return Err(BuildError::CcError(format!(
            "{} failed to link:\n{}{}",
            inv.compiler,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    crate::build_cache::write_atomic(&key_path, &link_key).map_err(io)?;
    eprintln!("  Wrote: {}", executable.display());
    eprintln!("C compilation complete.");
    Ok(executable.to_path_buf())
}

/// Compile one unit `src` to the object `obj`, through a temporary file
/// renamed into place.
fn compile_one(
    compiler: &str,
    flavor: CcFlavor,
    args: &[String],
    src: &Path,
    obj: &Path,
) -> Result<(), String> {
    let tmp = obj.with_extension(format!(
        "tmp{}.{}",
        std::process::id(),
        obj.extension().unwrap_or_default().to_string_lossy()
    ));
    let mut cmd = Command::new(compiler);
    cmd.args(args);
    match flavor {
        CcFlavor::Gnu => {
            cmd.arg(src).arg("-o").arg(&tmp);
        }
        CcFlavor::Msvc => {
            cmd.arg(src).arg(format!("/Fo{}", tmp.display()));
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run {}: {}", compiler, e))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "{} failed on {}:\n{}{}",
            compiler,
            src.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    std::fs::rename(&tmp, obj).map_err(|e| format!("{}: {}", obj.display(), e))
}
