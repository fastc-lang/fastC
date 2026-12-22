//! store: a table of at most 64 keys (SPEC.md, "Commands"). The interface
//! is `api::Store`.

use std::collections::HashMap;

use crate::api::{Store, STORE_CAPACITY};

/// The table.
pub struct Table {
    map: HashMap<Vec<u8>, Vec<u8>>,
}

impl Store for Table {
    fn fnv_step(h: u32, b: u8) -> u32 {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    }

    fn key_hash(key: &[u8]) -> u32 {
        key.iter().fold(2_166_136_261, |h, &b| Self::fnv_step(h, b))
    }

    fn new() -> Self {
        Table { map: HashMap::new() }
    }

    fn count(&self) -> u32 {
        self.map.len() as u32
    }

    fn set(&mut self, key: &[u8], value: &[u8]) -> bool {
        if !self.map.contains_key(key) && self.count() >= STORE_CAPACITY {
            return false;
        }
        self.map.insert(key.to_vec(), value.to_vec());
        true
    }

    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.map.get(key).cloned()
    }

    fn del(&mut self, key: &[u8]) -> bool {
        self.map.remove(key).is_some()
    }
}
