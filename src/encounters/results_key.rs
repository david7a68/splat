//! The owner of a draft’s results.

#![warn(deprecated)]

use std::sync::{Arc, Weak};
use uuid::Uuid;

thread_local! {
    static DEAD_KEYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn dead_keys() -> u64 {
    DEAD_KEYS.get()
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Key(Uuid);

impl Drop for Key {
    fn drop(&mut self) {
        DEAD_KEYS.with(|count| count.set(count.get() + 1));
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct ResultsKey(Arc<Key>);

impl ResultsKey {
    pub(super) fn new() -> Self {
        Self(Arc::new(Key(crate::hermetic::new_uuid())))
    }
    pub(super) fn id(&self) -> Uuid {
        self.0.0
    }
    pub(super) fn watch(&self) -> KeyWatch {
        KeyWatch(Arc::downgrade(&self.0))
    }
}

#[derive(Clone, Default)]
pub struct KeyWatch(Weak<Key>);

impl KeyWatch {
    pub fn alive(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        super::KEY_CHECKS.with(|count| count.set(count.get() + 1));
        self.0.strong_count() > 0
    }
}
