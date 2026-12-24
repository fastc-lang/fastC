//! On-disk cache for stage-2.1 SMT discharge results.
//!
//! Z3 calls are deterministic on the SMT-LIB text we hand it (the
//! solver itself has internal nondeterminism but for the universal-
//! tautology + body-aware shapes we generate, the result for a
//! given input is stable). Caching by SMT-LIB-text hash lets a
//! re-run of `fastc compile --prove` reuse a previously-discharged
//! result in milliseconds instead of re-shelling z3.
//!
//! ## Layout
//!
//! ```text
//! .fastc/cache/discharge/
//!   <hex sha256 of SMT-LIB text>.bin
//! ```
//!
//! Each `.bin` is exactly one byte. The encoding is intentionally
//! tiny — no version header, no JSON, no length prefix — because
//! a cache miss is cheap (we'd shell z3 anyway) and the cache hit
//! path benefits from `read_to_string`-free I/O:
//!
//! - `b'P'` (0x50) — proven.
//! - `b'F'` (0x46) — z3 returned `sat` (counterexample). Falls to runtime.
//! - `b'T'` (0x54) — `unknown`: Z3's resource limit was spent. (A
//!   wall-clock timeout is never stored.)
//! - `b'U'` (0x55) — unsupported / encoder skipped.
//!
//! The cache is purely a performance optimization. A user can
//! `rm -rf .fastc/cache/discharge/` at any time; the worst that
//! happens is that the next build re-discharges every obligation.
//!
//! ## Invalidation
//!
//! There's no explicit invalidation. The key is the solver's identity
//! ([`super::SmtBackend::identity`]: Z3's version and binary size, not its
//! path) and the full SMT-LIB text, so another Z3 version never replays
//! this one's verdicts (#226), and any change to the obligation expression, an assumption,
//! the body model, or the per-query resource limit (`rlimit`) produces a different
//! hash and therefore a different cache entry. Old entries pile up
//! until `fastc cache clean` (or `[cache] max_size` in `fastc.toml`)
//! prunes them, least recently used first: a hit refreshes the entry's
//! mtime. See [`crate::cache_admin`].

use std::path::{Path, PathBuf};

use super::smt::SmtResult;
use crate::db::sha256;

/// Encode an SMT result as a JSON record. Unlike the old one-byte
/// format, this keeps the reason and the counterexample model, so a
/// cache hit reports exactly what a fresh solve would.
fn encode(result: &SmtResult) -> String {
    let v = match result {
        SmtResult::Proven => serde_json::json!({"r": "proven"}),
        SmtResult::Failed { reason, model } => {
            serde_json::json!({"r": "failed", "reason": reason, "model": model})
        }
        SmtResult::Timeout => serde_json::json!({"r": "timeout"}),
        // Never stored (see `SmtBackend::try_query`); if it were, `decode`
        // would read it as a miss.
        SmtResult::TimedOut => serde_json::json!({"r": "timed_out"}),
        SmtResult::Unsupported(reason) => serde_json::json!({"r": "unsupported", "reason": reason}),
        SmtResult::Inconclusive(reason, model) => {
            serde_json::json!({"r": "inconclusive", "reason": reason, "model": model})
        }
        // Never stored either: it is the combination of two solvers'
        // answers, each cached on its own. `decode` reads it as a miss.
        SmtResult::Disagreement(reason) => {
            serde_json::json!({"r": "disagreement", "reason": reason})
        }
    };
    v.to_string()
}

/// Decode a stored record. `None` (unreadable, or written by another
/// version) is treated as a cache miss and the solver runs again.
fn decode(text: &str) -> Option<SmtResult> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let reason = || v["reason"].as_str().unwrap_or("").to_string();
    match v["r"].as_str()? {
        "proven" => Some(SmtResult::Proven),
        "failed" => Some(SmtResult::Failed {
            reason: reason(),
            model: serde_json::from_value(v["model"].clone()).ok()?,
        }),
        "timeout" => Some(SmtResult::Timeout),
        "unsupported" => Some(SmtResult::Unsupported(reason())),
        "inconclusive" => Some(SmtResult::Inconclusive(
            reason(),
            serde_json::from_value(v["model"].clone()).ok()?,
        )),
        _ => None,
    }
}

/// Hex-encode 32 bytes to a 64-char filename-safe string.
fn hex_encode(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes.iter() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// The entry for `solver` and `smt_lib`, relative to a proof cache
/// directory ([`crate::cache_admin::ProofCacheDirs`]):
/// `discharge/<hex>.json`. The hash is the cache key; users with a hash
/// collision are doing something deeply unusual.
fn rel_path(solver: &str, smt_lib: &str) -> PathBuf {
    let mut buf = Vec::with_capacity(solver.len() + smt_lib.len() + 1);
    buf.extend_from_slice(solver.as_bytes());
    buf.push(0);
    buf.extend_from_slice(smt_lib.as_bytes());
    let digest = sha256(&buf);
    Path::new("discharge").join(format!("{}.json", hex_encode(&digest)))
}

/// Look up a cached result of `solver` (its [`super::SmtBackend::identity`]):
/// in the project's `.fastc/cache`, or in the shared cache
/// `FASTC_CACHE_DIR` names. Returns `None` on miss or on a read error
/// (treated identically — the caller will just re-run Z3).
pub fn lookup(project_root: &Path, solver: &str, smt_lib: &str) -> Option<SmtResult> {
    // A hit refreshes the mtime, so `fastc cache clean` evicts LRU.
    crate::cache_admin::ProofCacheDirs::for_root(project_root)
        .find(&rel_path(solver, smt_lib), |p| {
            decode(&std::fs::read_to_string(p).ok()?)
        })
}

/// Record a result. Failures are swallowed silently — a permission
/// problem on `.fastc/` shouldn't fail the build. Future cache
/// lookups will just see a miss and reprove.
pub fn store(project_root: &Path, solver: &str, smt_lib: &str, result: &SmtResult) {
    let path = crate::cache_admin::ProofCacheDirs::for_root(project_root)
        .write
        .join(rel_path(solver, smt_lib));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Atomic, so a concurrent reader or `fastc cache clean` never sees
    // half a record.
    let _ = crate::build_cache::write_atomic(&path, &encode(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z3: &str = "Z3 version 4.13.0 - 64 bit size=1";

    /// #226: a verdict of one Z3 is never replayed for another.
    #[test]
    fn different_solver_different_entries() {
        let dir = std::env::temp_dir().join(format!(
            "fastc_discharge_cache_solver_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let smt = "(check-sat)";
        store(&dir, Z3, smt, &SmtResult::Timeout);
        assert!(matches!(lookup(&dir, Z3, smt), Some(SmtResult::Timeout)));
        assert!(lookup(&dir, "Z3 version 4.15.0 - 64 bit size=1", smt).is_none());
        assert!(lookup(&dir, "none", smt).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_proven() {
        let dir = std::env::temp_dir().join("fastc_discharge_cache_test");
        let _ = std::fs::remove_dir_all(&dir);
        let smt = "(set-logic QF_LIA)\n(check-sat)";
        assert!(lookup(&dir, Z3, smt).is_none(), "fresh cache is empty");
        store(&dir, Z3, smt, &SmtResult::Proven);
        let got = lookup(&dir, Z3, smt).expect("cached value");
        assert!(matches!(got, SmtResult::Proven));
    }

    #[test]
    fn different_smt_text_different_entries() {
        let dir = std::env::temp_dir().join("fastc_discharge_cache_diff");
        let _ = std::fs::remove_dir_all(&dir);
        store(&dir, Z3, "a", &SmtResult::Proven);
        store(&dir, Z3, "b", &SmtResult::Timeout);
        assert!(matches!(lookup(&dir, Z3, "a"), Some(SmtResult::Proven)));
        assert!(matches!(lookup(&dir, Z3, "b"), Some(SmtResult::Timeout)));
    }

    #[test]
    fn corrupt_byte_is_a_cache_miss() {
        let dir = std::env::temp_dir().join("fastc_discharge_cache_corrupt");
        let _ = std::fs::remove_dir_all(&dir);
        let smt = "anything";
        let path = dir.join(".fastc").join("cache").join(rel_path(Z3, smt));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0xFFu8]).unwrap();
        assert!(lookup(&dir, Z3, smt).is_none(), "unrecognized byte → miss");
    }

    #[test]
    fn store_failure_is_silent() {
        // Pointing the project root at a non-writable parent should
        // not panic. The discharge pipeline keeps running.
        let bogus = std::path::PathBuf::from("/dev/null/no/such/place");
        store(&bogus, Z3, "x", &SmtResult::Proven);
    }
}
