//! store: a table of at most 64 keys (SPEC.md, "Commands"). The interface
//! is `api::Store`.

use crate::api::Store;

/// The table. Its fields are this module's.
pub struct Table {
    // TODO(store): the table's fields.
}

impl Store for Table {
    fn fnv_step(h: u32, _b: u8) -> u32 {
        h // TODO(store)
    }

    fn key_hash(_key: &[u8]) -> u32 {
        0 // TODO(store)
    }

    fn new() -> Self {
        Table {} // TODO(store)
    }

    fn count(&self) -> u32 {
        0 // TODO(store)
    }

    fn set(&mut self, _key: &[u8], _value: &[u8]) -> bool {
        false // TODO(store)
    }

    fn get(&self, _key: &[u8]) -> Option<Vec<u8>> {
        None // TODO(store)
    }

    fn del(&mut self, _key: &[u8]) -> bool {
        false // TODO(store)
    }
}
