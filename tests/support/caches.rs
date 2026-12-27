//! Caches for the tests of what the process keeps in Loco's cache (ADR 0016
//! §2): the rich-text copies (`tests/models/content_serve.rs`) and the
//! dashboard's figures (`tests/models/dashboard.rs`). Each proves that its
//! reads answer the same with the `Null` cache ([`null_cache`]) as with the
//! in-memory one ([`memory_cache`]), that every insert has an expiry, and that
//! a cache that fails is a miss ([`Recording`]). How often something was read
//! and stored is what [`Recording::keeping`] tells.

use std::{
    collections::HashMap,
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

/// A cache driver that records every insert with its expiry, and the key of
/// every read. It keeps no value, so its reads miss, or they fail
/// ([`Recording::failing`]), or it does keep them ([`Recording::keeping`]).
#[derive(Clone, Default)]
pub struct Recording {
    /// The key and the expiry of each insert, in order.
    inserts: Arc<Mutex<Vec<Insert>>>,
    /// The key of each read, in order.
    looks: Arc<Mutex<Vec<String>>>,
    /// Whether every read fails.
    failing_reads: bool,
    /// The values, in a driver that keeps them, whatever their expiry.
    kept: Option<Arc<Mutex<HashMap<String, String>>>>,
}

impl Recording {
    /// A driver whose every read fails, as a cache that is down would.
    pub fn failing() -> Self {
        Self {
            failing_reads: true,
            ..Self::default()
        }
    }

    /// A driver that keeps every value, as the in-memory cache does.
    pub fn keeping() -> Self {
        Self {
            kept: Some(Arc::default()),
            ..Self::default()
        }
    }

    /// A cache over this driver, which goes on recording.
    pub fn cache(&self) -> Cache {
        Cache::new(Box::new(self.clone()))
    }

    /// The keys of the reads so far.
    ///
    /// # Panics
    ///
    /// When another holder of the lock panicked.
    pub fn looks(&self) -> Vec<String> {
        self.looks.lock().expect("the reads").clone()
    }

    /// The inserts so far.
    ///
    /// # Panics
    ///
    /// When another holder of the lock panicked.
    pub fn inserts(&self) -> Vec<Insert> {
        self.inserts.lock().expect("the inserts").clone()
    }

    /// Records an insert, and keeps its value in a driver that keeps them.
    fn record(&self, key: &str, value: &str, expiry: Option<Duration>) {
        self.inserts
            .lock()
            .expect("the inserts")
            .push((key.to_owned(), expiry));
        if let Some(kept) = &self.kept {
            kept.lock()
                .expect("the values")
                .insert(key.to_owned(), value.to_owned());
        }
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

    async fn get(&self, key: &str) -> CacheResult<Option<String>> {
        self.looks.lock().expect("the reads").push(key.to_owned());
        if self.failing_reads {
            return Err(CacheError::Any("the cache is down".into()));
        }
        let kept = self.kept.as_ref();
        Ok(kept.and_then(|kept| kept.lock().expect("the values").get(key).cloned()))
    }

    async fn insert(&self, key: &str, value: &str) -> CacheResult<()> {
        self.record(key, value, None);
        Ok(())
    }

    async fn insert_with_expiry(
        &self,
        key: &str,
        value: &str,
        duration: Duration,
    ) -> CacheResult<()> {
        self.record(key, value, Some(duration));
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
