//! Caches for the tests of what the process keeps in Loco's cache (ADR 0016
//! §2): the rich-text copies (`tests/models/content_serve.rs`) and the
//! dashboard's figures (`tests/models/dashboard.rs`). Each proves that its
//! reads answer the same with the `Null` cache ([`null_cache`]) as with the
//! in-memory one ([`memory_cache`]), that every insert has an expiry, and that
//! a cache that fails is a miss ([`Recording`]).

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use loco_rs::{
    cache::{
        Cache, CacheDriver, CacheError, CacheResult,
        drivers::{inmem, null},
    },
    config::InMemCacheConfig,
};

/// An insert that [`Recording`] saw: its key, and its expiry, `None` for an
/// insert without one.
pub type Insert = (String, Option<Duration>);

/// A cache driver that keeps no value and records every insert with its
/// expiry. Its reads miss, or fail ([`Recording::failing`]).
#[derive(Clone, Default)]
pub struct Recording {
    /// The key and the expiry of each insert, in order.
    inserts: Arc<Mutex<Vec<Insert>>>,
    /// Whether every read fails.
    failing_reads: bool,
}

impl Recording {
    /// A driver whose every read fails, as a cache that is down would.
    pub fn failing() -> Self {
        Self {
            failing_reads: true,
            ..Self::default()
        }
    }

    /// The inserts so far.
    ///
    /// # Panics
    ///
    /// When another holder of the lock panicked.
    pub fn inserts(&self) -> Vec<Insert> {
        self.inserts.lock().expect("the inserts").clone()
    }

    /// Records an insert.
    fn record(&self, key: &str, expiry: Option<Duration>) {
        self.inserts
            .lock()
            .expect("the inserts")
            .push((key.to_owned(), expiry));
    }
}

#[async_trait]
impl CacheDriver for Recording {
    async fn ping(&self) -> CacheResult<()> {
        Ok(())
    }

    async fn contains_key(&self, _key: &str) -> CacheResult<bool> {
        Ok(false)
    }

    async fn get(&self, _key: &str) -> CacheResult<Option<String>> {
        if self.failing_reads {
            Err(CacheError::Any("the cache is down".into()))
        } else {
            Ok(None)
        }
    }

    async fn insert(&self, key: &str, _value: &str) -> CacheResult<()> {
        self.record(key, None);
        Ok(())
    }

    async fn insert_with_expiry(
        &self,
        key: &str,
        _value: &str,
        duration: Duration,
    ) -> CacheResult<()> {
        self.record(key, Some(duration));
        Ok(())
    }

    async fn remove(&self, _key: &str) -> CacheResult<()> {
        Ok(())
    }

    async fn clear(&self) -> CacheResult<()> {
        Ok(())
    }
}

/// The `Null` cache, which keeps nothing: the test configuration's.
pub fn null_cache() -> Cache {
    Cache::new(null::new())
}

/// The in-memory cache of the other configurations.
pub fn memory_cache() -> Cache {
    inmem::new(&InMemCacheConfig { max_capacity: 1000 })
}
