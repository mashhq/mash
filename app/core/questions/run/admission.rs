//! One question's bound across all model steps and their nested batches.
//! A failure closes admission; already admitted exchanges keep their permits
//! until they finish, and waiting work checks the stop again after waking.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) struct Work {
    slots: Arc<Semaphore>,
    stopped: AtomicBool,
}

impl Default for Work {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(4)),
            stopped: AtomicBool::new(false),
        }
    }
}

impl Work {
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub async fn admit(&self) -> Option<OwnedSemaphorePermit> {
        if self.stopped() {
            return None;
        }
        let permit = Arc::clone(&self.slots).acquire_owned().await.ok()?;
        if self.stopped() {
            return None;
        }
        Some(permit)
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failure_stops_waiters_but_keeps_admitted_work_owned_until_finished() {
        let work = Work::default();
        let mut active = Vec::new();
        for _ in 0..4 {
            active.push(work.admit().await.unwrap());
        }
        let waiting = work.admit();
        tokio::pin!(waiting);
        assert!(futures_util::poll!(&mut waiting).is_pending());
        work.stop();
        assert!(work.admit().await.is_none());
        assert_eq!(work.slots.available_permits(), 0);
        active.pop();
        assert!(waiting.await.is_none());
        assert_eq!(work.slots.available_permits(), 1);
        drop(active);
        assert_eq!(work.slots.available_permits(), 4);
    }
}
