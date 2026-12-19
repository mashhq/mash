//! A failed reader has its own restart budget. The index scheduler keeps
//! running the other readers while this one waits or has stopped.
use crate::{AppError, ErrorKind};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const FIRST_PAUSE: Duration = Duration::from_secs(1);
const WINDOW: Duration = Duration::from_mins(5);
const LIMIT: usize = 5;

#[derive(Default)]
pub(super) struct Restarts {
    failures: VecDeque<Instant>,
    pause: Option<Pause>,
}

enum Pause {
    Until { next: Instant, reason: String },
    Stopped { reason: String },
}

impl Restarts {
    pub(super) fn ready(&mut self, now: Instant) -> Result<(), AppError> {
        match &self.pause {
            Some(Pause::Until { next, reason }) if now < *next => Err(AppError::new(
                9,
                ErrorKind::Configuration,
                format!(
                    "connector restart is paused after a failure ({reason}); retry in {} ms",
                    next.duration_since(now).as_millis().max(1)
                ),
                true,
            )),
            Some(Pause::Stopped { reason }) => Err(AppError::configuration(format!(
                "connector stopped after {LIMIT} failures within {} seconds ({reason}); restart the watcher to start it again",
                WINDOW.as_secs()
            ))),
            _ => {
                self.pause = None;
                Ok(())
            }
        }
    }

    pub(super) fn failed(&mut self, now: Instant, reason: &str) {
        self.failures
            .retain(|failed| now.duration_since(*failed) <= WINDOW);
        self.failures.push_back(now);
        let failures = self.failures.len();
        let reason = reason.to_owned();
        self.pause = Some(if failures >= LIMIT {
            Pause::Stopped { reason }
        } else {
            let multiplier = 1 << (failures - 1);
            let delay = FIRST_PAUSE * multiplier;
            Pause::Until {
                next: now + delay,
                reason,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_failures_pause_and_then_stop_restarts() {
        let mut restarts = Restarts::default();
        let mut now = Instant::now();
        assert!(restarts.ready(now).is_ok());
        for seconds in [1, 2, 4, 8] {
            restarts.failed(now, "child exited");
            let before = now + Duration::from_millis(seconds * 1000 - 1);
            let error = restarts.ready(before).unwrap_err();
            assert!(error.error.retryable);
            assert!(error.error.message.contains("child exited"));
            now += Duration::from_secs(seconds);
            assert!(restarts.ready(now).is_ok());
        }
        restarts.failed(now, "could not start");
        let stopped = restarts.ready(now + WINDOW * 2).unwrap_err();
        assert!(!stopped.error.retryable);
        assert!(stopped.error.message.contains("5 failures"));
        assert!(stopped.error.message.contains("could not start"));
    }

    #[test]
    fn failures_outside_the_window_do_not_accumulate() {
        let mut restarts = Restarts::default();
        let mut now = Instant::now();
        for _ in 0..LIMIT {
            restarts.failed(now, "child exited");
            assert!(restarts.ready(now + FIRST_PAUSE).is_ok());
            now += WINDOW + FIRST_PAUSE;
        }
    }
}
