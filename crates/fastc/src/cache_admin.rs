//! `fastc cache info` / `fastc cache clean` and automatic trimming (#91).
//!
//! fastC keeps several on-disk caches. None of them is needed for
//! correctness: deleting any entry only means the next run recomputes it.
//!
//! | Name            | Scope   | Path                                         | Kind   |
//! |-----------------|---------|----------------------------------------------|--------|
//! | `build`         | user    | `<cache>/fastc/build/<hex>.c`                | build  |
//! | `build-project` | user    | `<cache>/fastc/project/<hex>.{c,h}`          | build  |
//! | `proofs-smt`    | project | `<root>/.fastc/cache/discharge/<hex>.json`   | proofs |
//! | `proofs-fn`     | project | `<root>/.fastc/cache/queries/discharge/…`    | proofs |
//! | `mutate`        | project | `<root>/.fastc/cache/mutate/<hex>.json`      | proofs |
//! | `modules`       | project | `<root>/.fastc/cache/queries/modules/…`      | build  |
//! | `units`         | project | `<root>/.fastc/cache/queries/units/…`        | build  |
//! | `objects`       | project | `<root>/.fastc/cache/obj/<hex>.o`            | build  |
//! | `proofs-smt`    | user    | `<cache>/fastc/proofs/.fastc/cache/discharge` | proofs |
//! | `proofs-fn`     | user    | `<cache>/fastc/proofs/.fastc/cache/queries/…` | proofs |
//! | `proofs-smt`    | shared  | `$FASTC_CACHE_DIR/discharge/<hex>.json`      | proofs |
//! | `proofs-fn`     | shared  | `$FASTC_CACHE_DIR/queries/discharge/…`       | proofs |
//! | `mutate`        | shared  | `$FASTC_CACHE_DIR/mutate/<hex>.json`         | proofs |
//! | `deps`          | user    | `<cache>/fastc/deps/<name>/<hash>/`          | deps   |
//!
//! `<cache>` is the user cache directory (`$XDG_CACHE_HOME` or
//! `~/.cache` on Linux, `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on
//! Windows). The user-level proof caches hold proofs of files that are
//! not inside a project (see [`crate::prove::cache_root_for`]).
//!
//! ## A shared proof cache (`FASTC_CACHE_DIR`)
//!
//! `FASTC_CACHE_DIR=<dir>` moves the three proof caches of every project
//! (`proofs-smt`, `proofs-fn`, `mutate`) to `<dir>/discharge`,
//! `<dir>/queries/discharge` and `<dir>/mutate`, so copies of a project
//! (git worktrees, agentvfs forks, agent-harness runs) share one cache
//! instead of each re-proving everything. Their keys are content
//! addresses (the query text, or the function, its dependencies and the
//! solver and compiler identity), and every write is atomic, so
//! concurrent `fastc` processes on different copies can share a directory
//! and never see each other's verdicts for code they don't have.
//!
//! With `FASTC_CACHE_READONLY=1` as well, `<dir>` is read-mostly: `fastc`
//! looks there after a miss in the project's own `.fastc/cache`, writes
//! new results only to the project's own cache, never refreshes `<dir>`'s
//! mtimes and `fastc cache clean` leaves it alone. That is the mode for
//! untrusted writers such as coding agents: a trusted process (CI, or the
//! person orchestrating the agents) warms `<dir>` from the main branch,
//! and a fork can't plant a verdict another fork will read. Anyone who
//! can write to `<dir>` can, which is why it is in the trusted computing
//! base (THREAT_MODEL.md).
//!
//! ## Eviction
//!
//! A cache hit refreshes the entry's modification time ([`touch`]), so
//! ordering entries by mtime is least-recently-used order. `clean` removes
//! entries older than `--older-than`, then the least recently used ones
//! until the selected caches fit in `--max-size`; with neither, it
//! removes every entry of the selected caches.
//!
//! ## Concurrency
//!
//! Another `fastc` may be reading or writing the caches while they are
//! cleaned. Every writer writes a temporary file and renames it into
//! place (`build_cache::write_atomic`), so:
//!
//! - temporary files (`*.tmp*`) are in-flight writes and are never
//!   removed, unless they are more than an hour old (left behind by a
//!   process that crashed);
//! - a project-build entry is a `.c` plus an optional `.h`, written `.h`
//!   first. Eviction removes the `.c` first (after which a reader sees a
//!   miss) and never removes a lone `.h` younger than a minute (its `.c`
//!   may be about to land). [`crate::build_cache::lookup_project`]
//!   re-checks the `.c` after reading the `.h`, so a reader racing an
//!   eviction sees a miss, not a C file without its header;
//! - removing a file another process has open is harmless on Unix; on
//!   Windows it fails, and the entry is skipped and counted.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Environment variable capping the user-level caches (build, project
/// build and the user-level proof caches) after each `fastc build` /
/// `fastc run`. Example: `FASTC_CACHE_MAX_SIZE=500MB`.
pub const MAX_SIZE_ENV: &str = "FASTC_CACHE_MAX_SIZE";

/// Environment variable naming a proof cache shared by every project
/// (see the module docs). Example: `FASTC_CACHE_DIR=/srv/fastc-proofs`.
pub const CACHE_DIR_ENV: &str = "FASTC_CACHE_DIR";

/// Parent of the user-level fastC caches. Unlike XDG_CACHE_HOME this
/// override also works on Windows and macOS. Never silently fall back to
/// the user's real caches for a malformed isolation directory.
pub(crate) fn user_cache() -> Option<PathBuf> {
    let parent = match std::env::var_os("FASTC_USER_CACHE_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => dirs::cache_dir()?,
    };
    parent.is_absolute().then(|| parent.join("fastc"))
}

/// Environment variable that makes [`CACHE_DIR_ENV`] read-mostly:
/// `1`, `true` or `yes`.
pub const CACHE_READONLY_ENV: &str = "FASTC_CACHE_READONLY";

/// The proof cache directory `--cache-dir` names, which overrides
/// `FASTC_CACHE_DIR`.
static CACHE_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Use `dir` as the shared proof cache for the rest of the process, as
/// `FASTC_CACHE_DIR=dir` would (`fastc --cache-dir`, since 1.6). The first
/// call wins.
pub fn set_proof_cache_dir(dir: &Path) {
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let _ = CACHE_DIR_OVERRIDE.set(abs);
}

/// The shared proof cache directory from `--cache-dir` or else
/// `FASTC_CACHE_DIR` (made absolute), if it is set and not empty.
pub fn shared_proof_cache() -> Option<PathBuf> {
    if let Some(dir) = CACHE_DIR_OVERRIDE.get() {
        return Some(dir.clone());
    }
    let v = std::env::var_os(CACHE_DIR_ENV)?;
    if v.is_empty() {
        return None;
    }
    let p = PathBuf::from(v);
    Some(std::path::absolute(&p).unwrap_or(p))
}

/// Is the shared proof cache read-mostly (`FASTC_CACHE_READONLY`)?
pub fn shared_proof_cache_readonly() -> bool {
    std::env::var(CACHE_READONLY_ENV)
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Where the proof caches of the project at `root` are: the directory new
/// results are written to, and the directories looked up, in order. Each
/// is a directory like `<root>/.fastc/cache`, holding `discharge/`,
/// `queries/discharge/` and `mutate/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofCacheDirs {
    pub write: PathBuf,
    pub read: Vec<PathBuf>,
}

impl ProofCacheDirs {
    /// The proof cache directories for the project (or user-level proof
    /// root) at `root`, honouring `FASTC_CACHE_DIR` and
    /// `FASTC_CACHE_READONLY`.
    pub fn for_root(root: &Path) -> Self {
        Self::resolve(
            root,
            shared_proof_cache().as_deref(),
            shared_proof_cache_readonly(),
        )
    }

    /// [`Self::for_root`] with the environment passed in.
    pub fn resolve(root: &Path, shared: Option<&Path>, readonly: bool) -> Self {
        let own = root.join(".fastc").join("cache");
        match shared {
            None => Self {
                write: own.clone(),
                read: vec![own],
            },
            Some(s) if readonly => Self {
                write: own.clone(),
                read: vec![own, s.to_path_buf()],
            },
            Some(s) => Self {
                write: s.to_path_buf(),
                read: vec![s.to_path_buf()],
            },
        }
    }

    /// Look `rel` up in each read directory in turn. A hit in the write
    /// directory refreshes its mtime (LRU eviction); a hit in a read-only
    /// shared directory doesn't, so it is never written.
    pub fn find<T>(&self, rel: &Path, read: impl Fn(&Path) -> Option<T>) -> Option<T> {
        for dir in &self.read {
            let path = dir.join(rel);
            if let Some(v) = read(&path) {
                if *dir == self.write {
                    touch(&path);
                }
                return Some(v);
            }
        }
        None
    }
}

/// Temporary files younger than this are in-flight writes.
const TMP_GRACE: Duration = Duration::from_secs(3600);
/// A cache hit refreshes an entry's mtime only if it is older than this.
pub const TOUCH_GRANULARITY: Duration = Duration::from_secs(600);
/// A project-build header younger than this, without its `.c`, may be
/// half of an in-flight write.
const PAIR_GRACE: Duration = Duration::from_secs(60);

/// What a cache holds; `clean --build` / `--proofs` / `--deps` select by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CacheKind {
    Build,
    Proofs,
    Deps,
}

impl CacheKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CacheKind::Build => "build",
            CacheKind::Proofs => "proofs",
            CacheKind::Deps => "deps",
        }
    }
}

/// Whether a cache belongs to the user (shared by every project), to
/// the current project, or is the proof cache `FASTC_CACHE_DIR` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
    Shared,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
            Scope::Shared => "shared",
        }
    }
}

/// How the files of a cache directory group into entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// One file per entry.
    Files,
    /// `<hex>.c` plus an optional `<hex>.h`.
    Pairs,
    /// `<name>/<hash>/` directories.
    Trees,
}

/// One cache directory.
#[derive(Debug, Clone)]
pub struct CacheLocation {
    pub name: &'static str,
    pub kind: CacheKind,
    pub scope: Scope,
    pub path: PathBuf,
    layout: Layout,
}

/// The caches fastC uses, for the project at `project_root` (if any) and
/// the user. Directories that don't exist are still listed.
pub fn locations(project_root: Option<&Path>) -> Vec<CacheLocation> {
    let mut out = Vec::new();
    let proof_dirs = |base: PathBuf, scope: Scope, out: &mut Vec<CacheLocation>| {
        out.push(CacheLocation {
            name: "proofs-smt",
            kind: CacheKind::Proofs,
            scope,
            path: base.join("discharge"),
            layout: Layout::Files,
        });
        out.push(CacheLocation {
            name: "proofs-fn",
            kind: CacheKind::Proofs,
            scope,
            path: base.join("queries").join("discharge"),
            layout: Layout::Files,
        });
        // The last `fastc mutate` result per source (#182), read by
        // `fastc review`'s spec-strength block.
        out.push(CacheLocation {
            name: "mutate",
            kind: CacheKind::Proofs,
            scope,
            path: base.join("mutate"),
            layout: Layout::Files,
        });
        // Per-module check records and module file summaries (RFC 0015,
        // `crate::db::units`).
        out.push(CacheLocation {
            name: "modules",
            kind: CacheKind::Build,
            scope,
            path: base.join("queries").join("modules"),
            layout: Layout::Files,
        });
        out.push(CacheLocation {
            name: "units",
            kind: CacheKind::Build,
            scope,
            path: base.join("queries").join("units"),
            layout: Layout::Files,
        });
    };
    if let Some(root) = project_root {
        proof_dirs(root.join(".fastc").join("cache"), Scope::Project, &mut out);
        // The objects of a dev build's translation units (RFC 0015 phase
        // 3, `crate::build_units`).
        out.push(CacheLocation {
            name: "objects",
            kind: CacheKind::Build,
            scope: Scope::Project,
            path: root.join(".fastc").join("cache").join("obj"),
            layout: Layout::Files,
        });
    }
    if let Some(shared) = shared_proof_cache() {
        proof_dirs(shared, Scope::Shared, &mut out);
    }
    if let Some(user) = user_cache() {
        out.push(CacheLocation {
            name: "build",
            kind: CacheKind::Build,
            scope: Scope::User,
            path: user.join("build"),
            layout: Layout::Files,
        });
        out.push(CacheLocation {
            name: "build-project",
            kind: CacheKind::Build,
            scope: Scope::User,
            path: user.join("project"),
            layout: Layout::Pairs,
        });
        proof_dirs(
            user.join("proofs").join(".fastc").join("cache"),
            Scope::User,
            &mut out,
        );
        out.push(CacheLocation {
            name: "deps",
            kind: CacheKind::Deps,
            scope: Scope::User,
            path: user.join("deps"),
            layout: Layout::Trees,
        });
    }
    out
}

/// One cache entry: the files to delete, in order, and its LRU time.
#[derive(Debug, Clone)]
struct Entry {
    paths: Vec<PathBuf>,
    is_dir: bool,
    bytes: u64,
    mtime: SystemTime,
}

/// Size and entry count of one cache.
#[derive(Debug, Clone, Default)]
pub struct CacheStats {
    pub exists: bool,
    pub entries: u64,
    pub bytes: u64,
    /// Modification time of the least recently used entry.
    pub oldest: Option<SystemTime>,
    /// Modification time of the most recently used entry.
    pub newest: Option<SystemTime>,
}

fn is_tmp(name: &str) -> bool {
    name.contains(".tmp")
}

fn age(now: SystemTime, t: SystemTime) -> Duration {
    now.duration_since(t).unwrap_or(Duration::ZERO)
}

fn mtime_of(md: &std::fs::Metadata) -> SystemTime {
    md.modified().unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Total size and newest mtime of a directory tree (symlinks not followed).
fn tree_size(dir: &Path) -> (u64, SystemTime) {
    let mut bytes = 0;
    let mut newest = std::fs::symlink_metadata(dir)
        .map(|m| mtime_of(&m))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(md) = e.path().symlink_metadata() else {
                continue;
            };
            if md.is_dir() {
                stack.push(e.path());
            } else {
                bytes += md.len();
            }
            newest = newest.max(mtime_of(&md));
        }
    }
    (bytes, newest)
}

/// The entries of `loc`, and the stale temporary files in it (crashed
/// writers), which `clean` removes too.
fn scan(loc: &CacheLocation, now: SystemTime) -> (Vec<Entry>, Vec<Entry>) {
    let mut entries = Vec::new();
    let mut stale = Vec::new();
    let Ok(rd) = std::fs::read_dir(&loc.path) else {
        return (entries, stale);
    };
    let mut files: Vec<(PathBuf, String, std::fs::Metadata)> = Vec::new();
    for e in rd.flatten() {
        let Ok(md) = e.path().symlink_metadata() else {
            continue;
        };
        let name = e.file_name().to_string_lossy().into_owned();
        files.push((e.path(), name, md));
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));

    match loc.layout {
        Layout::Trees => {
            for (path, _, md) in files {
                if !md.is_dir() {
                    continue;
                }
                let Ok(inner) = std::fs::read_dir(&path) else {
                    continue;
                };
                let mut inner: Vec<PathBuf> = inner
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false))
                    .collect();
                inner.sort();
                for p in inner {
                    let (bytes, mtime) = tree_size(&p);
                    entries.push(Entry {
                        paths: vec![p],
                        is_dir: true,
                        bytes,
                        mtime,
                    });
                }
            }
        }
        Layout::Files | Layout::Pairs => {
            let mut pairs: std::collections::BTreeMap<String, Entry> = Default::default();
            for (path, name, md) in files {
                if !md.is_file() {
                    continue;
                }
                let mtime = mtime_of(&md);
                if is_tmp(&name) {
                    if age(now, mtime) > TMP_GRACE {
                        stale.push(Entry {
                            paths: vec![path],
                            is_dir: false,
                            bytes: md.len(),
                            mtime,
                        });
                    }
                    continue;
                }
                if loc.layout == Layout::Files {
                    entries.push(Entry {
                        paths: vec![path],
                        is_dir: false,
                        bytes: md.len(),
                        mtime,
                    });
                    continue;
                }
                let stem = name
                    .rsplit_once('.')
                    .map(|(s, _)| s.to_string())
                    .unwrap_or(name.clone());
                let is_c = name.ends_with(".c");
                let e = pairs.entry(stem).or_insert(Entry {
                    paths: Vec::new(),
                    is_dir: false,
                    bytes: 0,
                    mtime: SystemTime::UNIX_EPOCH,
                });
                // The `.c` goes first: once it is gone, the entry is a miss.
                if is_c {
                    e.paths.insert(0, path);
                } else {
                    e.paths.push(path);
                }
                e.bytes += md.len();
                e.mtime = e.mtime.max(mtime);
            }
            for (_, e) in pairs {
                let has_c = e
                    .paths
                    .first()
                    .is_some_and(|p| p.extension().is_some_and(|x| x == "c"));
                // A lone header, freshly written: its `.c` may be on the way.
                if !has_c && age(now, e.mtime) < PAIR_GRACE {
                    continue;
                }
                entries.push(e);
            }
        }
    }
    (entries, stale)
}

/// Size and entry count of `loc`.
pub fn stats(loc: &CacheLocation) -> CacheStats {
    let (entries, _) = scan(loc, SystemTime::now());
    CacheStats {
        exists: loc.path.is_dir(),
        entries: entries.len() as u64,
        bytes: entries.iter().map(|e| e.bytes).sum(),
        oldest: entries.iter().map(|e| e.mtime).min(),
        newest: entries.iter().map(|e| e.mtime).max(),
    }
}

/// What `clean` should remove.
#[derive(Debug, Clone, Default)]
pub struct CleanOptions {
    /// Remove entries not used for longer than this.
    pub older_than: Option<Duration>,
    /// Then remove least recently used entries until the selected caches
    /// together take at most this many bytes.
    pub max_size: Option<u64>,
    /// Report what would be removed, remove nothing.
    pub dry_run: bool,
}

/// What `clean` removed (or would remove, in a dry run).
#[derive(Debug, Clone, Default)]
pub struct CleanReport {
    pub removed_entries: u64,
    pub removed_bytes: u64,
    pub kept_entries: u64,
    pub kept_bytes: u64,
    /// Entries that could not be removed (in use on Windows, permissions).
    pub failed: u64,
    /// Per cache: (name, scope, removed entries, removed bytes).
    pub per_cache: Vec<(&'static str, Scope, u64, u64)>,
}

fn remove(e: &Entry) -> bool {
    let mut ok = true;
    for p in &e.paths {
        let r = if e.is_dir {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        };
        // Already gone (a concurrent clean) counts as removed.
        if let Err(err) = r
            && err.kind() != std::io::ErrorKind::NotFound
        {
            ok = false;
        }
    }
    ok
}

/// Remove entries from the caches in `locs` according to `opts`. With
/// neither `older_than` nor `max_size`, every entry goes.
///
/// A read-mostly shared proof cache (`FASTC_CACHE_READONLY`) is skipped:
/// clean it with that variable unset.
pub fn clean(locs: &[CacheLocation], opts: &CleanOptions) -> CleanReport {
    let now = SystemTime::now();
    let mut all: Vec<(usize, Entry)> = Vec::new();
    let mut doomed: Vec<(usize, Entry)> = Vec::new();
    let readonly = shared_proof_cache_readonly();
    for (i, loc) in locs.iter().enumerate() {
        if loc.scope == Scope::Shared && readonly {
            continue;
        }
        let (entries, stale) = scan(loc, now);
        all.extend(entries.into_iter().map(|e| (i, e)));
        // Stale temp files are not entries: removed, but not counted.
        if !opts.dry_run {
            for s in &stale {
                remove(s);
            }
        }
    }
    if opts.older_than.is_none() && opts.max_size.is_none() {
        doomed = std::mem::take(&mut all);
    } else {
        if let Some(limit) = opts.older_than {
            let (old, keep): (Vec<_>, Vec<_>) = all
                .into_iter()
                .partition(|(_, e)| age(now, e.mtime) > limit);
            doomed.extend(old);
            all = keep;
        }
        if let Some(max) = opts.max_size {
            // Least recently used first; ties broken by path for determinism.
            all.sort_by(|a, b| a.1.mtime.cmp(&b.1.mtime).then(a.1.paths.cmp(&b.1.paths)));
            let mut total: u64 = all.iter().map(|(_, e)| e.bytes).sum();
            let mut keep = Vec::new();
            for (i, e) in all {
                if total > max {
                    total -= e.bytes;
                    doomed.push((i, e));
                } else {
                    keep.push((i, e));
                }
            }
            all = keep;
        }
    }

    let mut report = CleanReport {
        per_cache: locs.iter().map(|l| (l.name, l.scope, 0, 0)).collect(),
        ..Default::default()
    };
    for (i, e) in doomed {
        if opts.dry_run || remove(&e) {
            report.removed_entries += 1;
            report.removed_bytes += e.bytes;
            report.per_cache[i].2 += 1;
            report.per_cache[i].3 += e.bytes;
        } else {
            report.failed += 1;
            all.push((i, e));
        }
    }
    report.kept_entries = all.len() as u64;
    report.kept_bytes = all.iter().map(|(_, e)| e.bytes).sum();
    report
}

/// Refresh the modification time of a cache entry on a hit, so eviction
/// is least-recently-used. Errors are ignored: a read-only cache still
/// works, it just evicts in write order.
///
/// An entry refreshed less than [`TOUCH_GRANULARITY`] ago is left alone,
/// so last-use times are accurate to ten minutes. At worst that evicts an
/// entry a little early (a re-proof, never a wrong verdict), and a warm
/// `fastc prove` then writes nothing: on a
/// FUSE mount (an agentvfs fork) or a network file system every refresh
/// is a write, and a warm run of a few hundred functions spent most of
/// its time refreshing.
pub fn touch(path: &Path) {
    let fresh = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| age(SystemTime::now(), t) < TOUCH_GRANULARITY)
        .unwrap_or(false);
    if fresh {
        return;
    }
    if let Ok(f) = std::fs::File::options().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// Parse a size such as `500MB`, `2GiB`, `100k` or `4096`. `KB`, `MB`,
/// `GB` are powers of 1000; `K`, `M`, `G`, `KiB`, `MiB`, `GiB` powers of
/// 1024.
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: f64 = num
        .parse()
        .map_err(|_| format!("invalid size `{}`: expected e.g. 500MB, 2GiB", s))?;
    let mult: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kb" => 1000,
        "mb" => 1000 * 1000,
        "gb" => 1000 * 1000 * 1000,
        "k" | "kib" => 1 << 10,
        "m" | "mib" => 1 << 20,
        "g" | "gib" => 1 << 30,
        _ => {
            return Err(format!(
                "invalid size unit in `{}`: use B, KB, MB, GB, KiB, MiB or GiB",
                s
            ));
        }
    };
    Ok((n * mult as f64) as u64)
}

/// Parse an age such as `30` (days), `30d`, `12h`, `90m` or `45s`.
pub fn parse_age(s: &str) -> Result<Duration, String> {
    let t = s.trim();
    let (num, unit) = match t.char_indices().last() {
        Some((i, c)) if c.is_ascii_alphabetic() => (&t[..i], c),
        _ => (t, 'd'),
    };
    let n: f64 = num
        .trim()
        .parse()
        .map_err(|_| format!("invalid age `{}`: expected days, or e.g. 30d, 12h", s))?;
    let secs = match unit.to_ascii_lowercase() {
        'd' => 86400.0,
        'h' => 3600.0,
        'm' => 60.0,
        's' => 1.0,
        _ => return Err(format!("invalid age unit in `{}`: use d, h, m or s", s)),
    };
    if n < 0.0 {
        return Err(format!("invalid age `{}`: must not be negative", s));
    }
    Ok(Duration::from_secs_f64(n * secs))
}

/// Human-readable byte count (binary units).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", v, UNITS[u])
    }
}

/// The user-level size cap from [`MAX_SIZE_ENV`], if set and valid.
pub fn user_max_size() -> Result<Option<u64>, String> {
    match std::env::var(MAX_SIZE_ENV) {
        Ok(v) if !v.trim().is_empty() => parse_size(&v)
            .map(Some)
            .map_err(|e| format!("{}: {}", MAX_SIZE_ENV, e)),
        _ => Ok(None),
    }
}

/// Trim the caches after a build: the project's proof caches to
/// `project_max` (`[cache] max_size` in `fastc.toml`), and the user-level
/// build and proof caches to [`MAX_SIZE_ENV`]. The dependency cache is
/// never trimmed automatically. Does nothing when no limit is set.
/// Returns a note for the build log when something was removed.
pub fn auto_trim(project_root: &Path, project_max: Option<u64>) -> Vec<String> {
    let mut notes = Vec::new();
    let locs = locations(Some(project_root));
    let mut run = |scope: Scope, max: u64, what: &str| {
        let sel: Vec<CacheLocation> = locs
            .iter()
            .filter(|l| l.scope == scope && l.kind != CacheKind::Deps)
            .cloned()
            .collect();
        let r = clean(
            &sel,
            &CleanOptions {
                max_size: Some(max),
                ..Default::default()
            },
        );
        if r.removed_entries > 0 {
            notes.push(format!(
                "Trimmed {} cache: removed {} entries ({}), {} left",
                what,
                r.removed_entries,
                human_size(r.removed_bytes),
                human_size(r.kept_bytes)
            ));
        }
    };
    if let Some(max) = project_max {
        run(Scope::Project, max, "project");
    }
    match user_max_size() {
        Ok(Some(max)) => run(Scope::User, max, "user"),
        Ok(None) => {}
        Err(e) => notes.push(format!("warning: {}", e)),
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_cache_dirs_follow_fastc_cache_dir() {
        let root = Path::new("/p");
        let own = root.join(".fastc").join("cache");
        let shared = Path::new("/s");
        let none = ProofCacheDirs::resolve(root, None, false);
        assert_eq!(
            (none.write.as_path(), none.read.clone()),
            (own.as_path(), vec![own.clone()])
        );
        // `FASTC_CACHE_READONLY` without `FASTC_CACHE_DIR` changes nothing.
        assert_eq!(ProofCacheDirs::resolve(root, None, true), none);
        let rw = ProofCacheDirs::resolve(root, Some(shared), false);
        assert_eq!(
            (rw.write.as_path(), rw.read.clone()),
            (shared, vec![shared.to_path_buf()])
        );
        let ro = ProofCacheDirs::resolve(root, Some(shared), true);
        assert_eq!(ro.write, own);
        assert_eq!(ro.read, vec![own.clone(), shared.to_path_buf()]);
    }

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("4096").unwrap(), 4096);
        assert_eq!(parse_size("500MB").unwrap(), 500_000_000);
        assert_eq!(parse_size("2GiB").unwrap(), 2 << 30);
        assert_eq!(parse_size("100k").unwrap(), 100 * 1024);
        assert_eq!(parse_size("1.5 KB").unwrap(), 1500);
        assert!(parse_size("ten").is_err());
        assert!(parse_size("5 parsecs").is_err());
    }

    #[test]
    fn ages_parse() {
        assert_eq!(parse_age("30").unwrap(), Duration::from_secs(30 * 86400));
        assert_eq!(parse_age("30d").unwrap(), Duration::from_secs(30 * 86400));
        assert_eq!(parse_age("12h").unwrap(), Duration::from_secs(12 * 3600));
        assert_eq!(parse_age("0").unwrap(), Duration::ZERO);
        assert!(parse_age("3w").is_err());
        assert!(parse_age("-1").is_err());
    }

    fn set_age(p: &Path, secs: u64) {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs))
            .unwrap();
    }

    fn loc(dir: &Path, layout: Layout) -> CacheLocation {
        CacheLocation {
            name: "test",
            kind: CacheKind::Build,
            scope: Scope::User,
            path: dir.to_path_buf(),
            layout,
        }
    }

    #[test]
    fn evicts_by_age_and_by_size_in_lru_order() {
        let d = tempfile::tempdir().unwrap();
        // Ages above TOUCH_GRANULARITY, so a hit does refresh `a`.
        for (name, secs) in [("a.c", 4000), ("b.c", 3000), ("c.c", 2000), ("d.c", 1000)] {
            std::fs::write(d.path().join(name), "x".repeat(100)).unwrap();
            set_age(&d.path().join(name), secs);
        }
        // `a` is the oldest by write time, but a hit refreshes it.
        touch(&d.path().join("a.c"));
        let l = [loc(d.path(), Layout::Files)];
        let r = clean(
            &l,
            &CleanOptions {
                older_than: Some(Duration::from_secs(2500)),
                ..Default::default()
            },
        );
        assert_eq!(r.removed_entries, 1, "only b is older than 2500 s");
        assert!(!d.path().join("b.c").exists());
        let r = clean(
            &l,
            &CleanOptions {
                max_size: Some(150),
                ..Default::default()
            },
        );
        assert_eq!(r.removed_entries, 2);
        assert_eq!(r.kept_bytes, 100);
        assert!(
            d.path().join("a.c").exists(),
            "the most recently used survives"
        );
    }

    #[test]
    fn temp_files_and_fresh_lone_headers_are_left_alone() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("k.tmp.1.2"), "partial").unwrap();
        std::fs::write(d.path().join("old.tmp.1.2"), "crashed").unwrap();
        set_age(&d.path().join("old.tmp.1.2"), 7200);
        std::fs::write(d.path().join("p.h"), "header").unwrap();
        std::fs::write(d.path().join("q.c"), "c").unwrap();
        std::fs::write(d.path().join("q.h"), "h").unwrap();
        let l = [loc(d.path(), Layout::Pairs)];
        assert_eq!(
            stats(&l[0]).entries,
            1,
            "q is one entry; lone p.h is in flight"
        );
        let r = clean(&l, &CleanOptions::default());
        assert_eq!(r.removed_entries, 1);
        assert!(d.path().join("k.tmp.1.2").exists(), "in-flight write kept");
        assert!(d.path().join("p.h").exists(), "fresh lone header kept");
        assert!(!d.path().join("old.tmp.1.2").exists(), "stale temp removed");
        assert!(!d.path().join("q.c").exists() && !d.path().join("q.h").exists());
    }

    #[test]
    fn dry_run_removes_nothing() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.json"), "{}").unwrap();
        let l = [loc(d.path(), Layout::Files)];
        let r = clean(
            &l,
            &CleanOptions {
                dry_run: true,
                ..Default::default()
            },
        );
        assert_eq!(r.removed_entries, 1);
        assert!(d.path().join("a.json").exists());
    }

    #[test]
    fn dependency_trees_are_entries() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("json").join("0123");
        std::fs::create_dir_all(t.join("src")).unwrap();
        std::fs::write(t.join("src/lib.fc"), "x".repeat(10)).unwrap();
        std::fs::write(t.join("fastc.toml"), "y".repeat(5)).unwrap();
        let l = [loc(d.path(), Layout::Trees)];
        let s = stats(&l[0]);
        assert_eq!((s.entries, s.bytes), (1, 15));
        clean(&l, &CleanOptions::default());
        assert!(!t.exists());
    }
}
