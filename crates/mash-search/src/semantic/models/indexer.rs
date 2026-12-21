//! Each service or watcher can retain one idle embedding pool between writes.
use super::EmbeddingPool;
use std::cell::RefCell;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(all(test, target_os = "linux"))]
mod memory;

struct CachedIndexer {
    key: AssetsKey,
    pool: EmbeddingPool,
    idle_since: Instant,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct AssetsKey {
    /// A pool loaded for the CPU is not the one a GPU request wants.
    pub(super) accelerated: bool,
    pub(super) root: PathBuf,
    pub(super) marker_modified: Option<SystemTime>,
    pub(super) files: Vec<(String, u64, Option<SystemTime>)>,
}

#[derive(Clone, Default)]
pub struct Cache {
    entry: Arc<Mutex<Option<CachedIndexer>>>,
    watching: bool,
}

tokio::task_local! { static ASYNC_CACHE: Cache; }
thread_local! { static BLOCKING_CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) }; }

pub fn current() -> Option<Cache> {
    ASYNC_CACHE
        .try_with(Clone::clone)
        .ok()
        .or_else(|| BLOCKING_CACHE.with(|cache| cache.borrow().clone()))
}

pub fn on_blocking_thread<T>(cache: Option<Cache>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Cache>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BLOCKING_CACHE.with(|cache| *cache.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(BLOCKING_CACHE.with(|current| current.replace(cache)));
    work()
}

pub fn scope<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    scope_with_idle_timeout(Box::pin(work), IDLE_TIMEOUT)
}

async fn scope_with_idle_timeout<T>(work: impl Future<Output = T>, idle_timeout: Duration) -> T {
    let cache = Cache {
        watching: true,
        ..Cache::default()
    };
    cache
        .clone()
        .maintain_with_timeout(cache.scope(work), idle_timeout)
        .await
}

impl Cache {
    /// Scope a request explicitly. Server requests run in separate tasks.
    pub fn scope<T, F: Future<Output = T>>(&self, work: F) -> impl Future<Output = T> + use<T, F> {
        ASYNC_CACHE.scope(self.clone(), work)
    }

    /// Release idle models even if no more writes arrive.
    pub async fn maintain<T>(self, work: impl Future<Output = T>) -> T {
        self.maintain_with_timeout(work, IDLE_TIMEOUT).await
    }

    async fn maintain_with_timeout<T>(
        self,
        work: impl Future<Output = T>,
        idle_timeout: Duration,
    ) -> T {
        tokio::pin!(work);
        let period = idle_timeout / 2;
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let result = loop {
            tokio::select! {
                result = &mut work => break result,
                _ = ticks.tick() => {
                    let cache = self.clone();
                    // Dropping a model can join inference threads.
                    let mut expiry = tokio::task::spawn_blocking(move || cache.expire(idle_timeout));
                    tokio::select! {
                        result = &mut work => {
                            let _ = expiry.await;
                            break result;
                        }
                        _ = &mut expiry => {}
                    }
                }
            }
        };
        let _ = tokio::task::spawn_blocking(move || self.clear()).await;
        result
    }

    pub(super) const fn watching(&self) -> bool {
        self.watching
    }

    fn expire(&self, idle_timeout: Duration) {
        let expired = {
            let mut cached = self
                .entry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cached
                .as_ref()
                .is_some_and(|entry| entry.idle_since.elapsed() >= idle_timeout)
            {
                cached.take()
            } else {
                None
            }
        };
        drop(expired);
    }

    pub(super) fn clear(&self) {
        let previous = self
            .entry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(previous);
    }

    pub(super) fn take(&self, key: &AssetsKey) -> Option<EmbeddingPool> {
        let cached = self
            .entry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        match cached {
            Some(cached) if cached.key == *key => Some(cached.pool),
            // Drop mismatched assets outside the lock, never reuse another model.
            _ => None,
        }
    }
}

pub struct LoadedIndexer {
    pool: Option<EmbeddingPool>,
    cache: Option<(AssetsKey, Cache)>,
}

impl LoadedIndexer {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(state: std::sync::Arc<crate::semantic::test_embeddings::State>) -> Self {
        Self {
            pool: Some(EmbeddingPool {
                backend: crate::semantic::embeddings::EmbeddingPoolBackend::Fixture(state),
                assets_lease: None,
                fallback: None,
            }),
            cache: None,
        }
    }
    pub(super) fn new(pool: EmbeddingPool, key: AssetsKey, cache: Option<Cache>) -> Self {
        Self {
            pool: Some(pool),
            cache: cache.map(|cache| (key, cache)),
        }
    }

    pub(crate) fn discard_on_drop(&mut self) {
        self.cache = None;
    }
}

impl Deref for LoadedIndexer {
    type Target = EmbeddingPool;

    fn deref(&self) -> &Self::Target {
        self.pool.as_ref().expect("indexer is present until drop")
    }
}

impl DerefMut for LoadedIndexer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.pool.as_mut().expect("indexer is present until drop")
    }
}

impl Drop for LoadedIndexer {
    fn drop(&mut self) {
        if let (Some((key, cache)), Some(pool)) = (self.cache.take(), self.pool.take()) {
            let previous = cache
                .entry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(CachedIndexer {
                    key,
                    pool,
                    idle_since: Instant::now(),
                });
            drop(previous);
        }
    }
}

#[cfg(test)]
mod tests;
