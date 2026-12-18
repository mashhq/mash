//! Aggregate development timings, enabled only for explicit capacity fixtures.
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub(super) enum Scope {
    Route,
    Answer,
    Representation,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Stage {
    AnswerInclusive,
    Usage,
    RosterWait,
    StoreInclusive,
    Availability,
    RepresentationInclusive,
    FinalRevision,
    MapMask,
    JsonBound,
}

pub(super) struct Timer {
    scope: Scope,
    started: Instant,
    lap: Instant,
    enabled: bool,
}

impl Timer {
    pub(super) fn new(scope: Scope) -> Self {
        let now = Instant::now();
        Self {
            scope,
            started: now,
            lap: now,
            enabled: std::env::var("MASH_TOPIC_CAPACITY").as_deref() == Ok("bounded")
                && std::env::var_os("MASH_TOPIC_SQL_ARTIFACT").is_some(),
        }
    }

    pub(super) fn mark(&mut self, stage: Stage) {
        if self.enabled {
            eprintln!(
                "topic_read_timing scope=server_{:?} stage={stage:?} elapsed_us={} inclusive={}",
                self.scope,
                self.lap.elapsed().as_micros(),
                matches!(
                    stage,
                    Stage::AnswerInclusive | Stage::StoreInclusive | Stage::RepresentationInclusive
                )
            );
        }
        self.lap = Instant::now();
    }

    pub(super) fn finish(&self) {
        if self.enabled {
            eprintln!(
                "topic_read_timing scope=server_{:?} stage=Total elapsed_us={} inclusive=true",
                self.scope,
                self.started.elapsed().as_micros()
            );
        }
    }
}
