//! In-memory caches for a long-lived compiler process (`fastc daemon`,
//! RFC 0015 phase 4, #31): what a build reads from disk and decodes on
//! every run, kept decoded between runs.
//!
//! Off unless [`enable`] was called (the daemon does), so a CLI run
//! never holds them. Every entry is keyed by exactly what its value is a
//! function of, so a hit returns what a fresh decode would:
//!
//! - **records** (`fastc check`/`prove`/`build` per-module records and
//!   file infos, [`super::units`]): by query and key. Module proofs also
//!   validate body-dependent facts. Replaying a proof refreshes the
//!   record under the same key when a callee's effects change.
//! - **blanked module files**: a module file parsed with its bodies
//!   blanked, by the hash of the blanked text, the file name and the base
//!   offset it is parsed at (spans depend on all three).
//! - **decoded records**: a module record turned into the obligations and
//!   facts of its functions, by the record's identity and the layout of the
//!   program's files (each file's path and base offset), which is all the
//!   decoding reads besides the record.
//!
//! The table is cleared whole when it holds more than `LIMIT` entries,
//! which bounds memory after many edits.

use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Entries kept before the table is cleared.
const LIMIT: usize = 50_000;

type Entry = Arc<dyn Any + Send + Sync>;

fn table() -> &'static Mutex<HashMap<String, Entry>> {
    static TABLE: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Keep decoded inputs in memory from now on (a compiler service).
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Are the caches on?
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The value cached under `key`, if the caches are on and it is there
/// with type `T`.
pub fn get<T: Any + Send + Sync>(key: &str) -> Option<Arc<T>> {
    if !enabled() {
        return None;
    }
    let entry = table().lock().ok()?.get(key).cloned()?;
    entry.downcast::<T>().ok()
}

/// Cache `value` under `key` (nothing when the caches are off).
pub fn put<T: Any + Send + Sync>(key: String, value: Arc<T>) {
    if !enabled() {
        return;
    }
    if let Ok(mut t) = table().lock() {
        if t.len() >= LIMIT {
            t.clear();
        }
        t.insert(key, value);
    }
}

/// Replace a record that a previous request loaded. On a cold compile
/// leave the table empty for this key: retaining fresh summaries can
/// pin allocations from the full compilation until the daemon exits.
pub fn refresh<T: Any + Send + Sync>(key: &str, value: T) {
    if let Ok(mut t) = table().lock()
        && let Some(entry) = t.get_mut(key)
    {
        *entry = Arc::new(value);
    }
}

/// [`get`], else compute `f`, cache what it returns (when `Some`) and
/// return it.
pub fn get_or<T: Any + Send + Sync>(key: String, f: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
    if let Some(v) = get::<T>(&key) {
        return Some(v);
    }
    let v = Arc::new(f()?);
    put(key, v.clone());
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `enable` is process-wide, so the tests never call it: other tests
    // of this binary must run without the caches, as the CLI does.
    #[test]
    fn off_unless_enabled() {
        assert!(!enabled());
        put("memo-test".to_string(), Arc::new(1u32));
        assert!(get::<u32>("memo-test").is_none());
        let mut calls = 0;
        for _ in 0..2 {
            let v = get_or("memo-test".to_string(), || {
                calls += 1;
                Some(7u32)
            });
            assert_eq!(*v.unwrap(), 7);
        }
        assert_eq!(calls, 2, "computed every time while off");
    }

    #[test]
    fn refresh_only_replaces_loaded_records() {
        let key = "memo-refresh";
        refresh(key, 1u32);
        assert!(!table().lock().unwrap().contains_key(key));
        let old = Arc::new(2u32);
        table().lock().unwrap().insert(key.into(), old.clone());
        refresh(key, 3u32);
        let new = table().lock().unwrap().remove(key).unwrap();
        assert_eq!(*new.downcast::<u32>().unwrap(), 3);
        assert_eq!(*old, 2);
    }

    #[test]
    fn entries_are_typed() {
        let t = table();
        t.lock()
            .unwrap()
            .insert("memo-typed".to_string(), Arc::new(3u32));
        let e = t.lock().unwrap().get("memo-typed").cloned().unwrap();
        assert!(e.clone().downcast::<String>().is_err());
        assert_eq!(*e.downcast::<u32>().unwrap(), 3);
    }
}
