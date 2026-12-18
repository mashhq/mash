//! Phase durations and typed outcomes for the request's existing trace.
use crate::{AppError, ErrorKind};
use std::{future::Future, time::Instant};
use tracing::{Instrument, Span, field};

#[derive(Clone, Copy)]
pub(super) enum TracePhase {
    Query,
    Validate,
    Queue,
    Session,
    ReaderAcquire,
    Authorize,
    Prepare,
    ProvenancePlan,
    Provenance,
    Coverage,
    Warnings,
    ProvenancePlanRestore,
    ResultSize,
    ResultPlan,
    Result,
    Cleanup,
    Builder,
    BuilderCompile,
    BuilderResultSize,
    TopicMembers,
    TopicMetadata,
    TopicCoverage,
    TopicCertificate,
}

impl TracePhase {
    const fn name(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Validate => "validate",
            Self::Queue => "queue",
            Self::Session => "session",
            Self::ReaderAcquire => "reader_acquire",
            Self::Authorize => "authorize",
            Self::Prepare => "prepare",
            Self::ProvenancePlan => "provenance_plan",
            Self::Provenance => "provenance",
            Self::Coverage => "coverage",
            Self::Warnings => "warnings",
            Self::ProvenancePlanRestore => "provenance_plan_restore",
            Self::ResultSize => "result_size",
            Self::ResultPlan => "result_plan",
            Self::Result => "result",
            Self::Cleanup => "cleanup",
            Self::Builder => "builder",
            Self::BuilderCompile => "builder_compile",
            Self::BuilderResultSize => "builder_result_size",
            Self::TopicMembers => "topic_members",
            Self::TopicMetadata => "topic_metadata",
            Self::TopicCoverage => "topic_coverage",
            Self::TopicCertificate => "topic_certificate",
        }
    }
}

enum Outcome {
    Ok,
    Error,
    Timeout,
    Cancelled,
}

struct Observation {
    span: Span,
    started: Instant,
    outcome: Outcome,
}

impl Drop for Observation {
    fn drop(&mut self) {
        let outcome = match self.outcome {
            Outcome::Ok => "ok",
            Outcome::Error => "error",
            Outcome::Timeout => "timeout",
            Outcome::Cancelled => "cancelled",
        };
        self.span.record("outcome", outcome);
        self.span
            .record("elapsed_ms", self.started.elapsed().as_secs_f64() * 1000.0);
    }
}

/// A pending phase dropped by a deadline or disconnected caller closes as
/// cancelled. The enclosing request records the typed deadline error when it
/// owns the timeout.
pub(super) async fn phase<T>(
    stage: TracePhase,
    work: impl Future<Output = Result<T, AppError>>,
) -> Result<T, AppError> {
    let span = tracing::info_span!(
        "analytics_phase",
        phase = stage.name(),
        outcome = field::Empty,
        error_kind = field::Empty,
        elapsed_ms = field::Empty,
    );
    let observation = (!span.is_disabled()).then(|| Observation {
        span: span.clone(),
        started: Instant::now(),
        outcome: Outcome::Cancelled,
    });
    let result = work.instrument(span).await;
    if let Some(mut observation) = observation {
        observation.outcome = match &result {
            Ok(_) => Outcome::Ok,
            Err(error) => {
                observation
                    .span
                    .record("error_kind", error.error.kind.name());
                if error.error.kind == ErrorKind::QueryTimeout {
                    Outcome::Timeout
                } else {
                    Outcome::Error
                }
            }
        };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::analytics::{Scalar, tests};
    use std::{future::pending, time::Duration};
    use tracing::instrument::WithSubscriber;

    #[tokio::test]
    async fn phase_records_success_error_and_deadline_without_external_payloads() {
        let (bytes, subscriber) = mash_search::observability::test_support::capture();
        async {
            phase(TracePhase::Result, async { Ok("private row") })
                .await
                .unwrap();
            let _ = phase(TracePhase::Prepare, async {
                Err::<(), _>(AppError::usage("private SQL text"))
            })
            .await;
            let limit = Duration::from_millis(5);
            let _ = phase(TracePhase::Query, async {
                tokio::time::timeout(
                    limit,
                    phase(TracePhase::Queue, pending::<Result<(), AppError>>()),
                )
                .await
                .map_err(|_| AppError::query_timeout(limit))?
            })
            .await;
        }
        .with_subscriber(subscriber)
        .await;
        let output = bytes.lock().unwrap();
        let output = std::str::from_utf8(&output).unwrap();
        assert!(!output.contains("private"));
        let events: Vec<serde_json::Value> = output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        for (phase, outcome, error) in [
            ("result", "ok", None),
            ("prepare", "error", Some("usage")),
            ("queue", "cancelled", None),
            ("query", "timeout", Some("query-timeout")),
        ] {
            let event = events
                .iter()
                .find(|event| {
                    event["fields"]["message"] == "close" && event["span"]["phase"] == phase
                })
                .unwrap_or_else(|| panic!("missing phase {phase} in {output}"));
            assert_eq!(event["span"]["name"], "analytics_phase");
            assert_eq!(event["span"]["outcome"], outcome);
            assert_eq!(event["span"]["error_kind"].as_str(), error);
            assert!(event["span"]["elapsed_ms"].as_f64().unwrap() >= 0.0);
        }
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    async fn postgres_analytical_query_traces_scoped_phases_without_payload() {
        let (store, identity) = tests::fixture().await;
        let nodes = [identity.node_id.clone()];
        let request = tests::query("SELECT 'private analytics marker' AS value");
        let (bytes, subscriber) = mash_search::observability::test_support::capture();
        let result = store
            .analyze(&identity, &nodes, &request)
            .with_subscriber(subscriber)
            .await
            .unwrap();
        assert_eq!(
            result.rows,
            vec![vec![Scalar::Text("private analytics marker".into())]]
        );
        {
            let output = bytes.lock().unwrap();
            let output = std::str::from_utf8(&output).unwrap();
            assert!(!output.contains("private analytics marker"));
            assert!(!output.contains(&identity.group_id));
            let closed: Vec<_> = output
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .filter(|event| event["fields"]["message"] == "close")
                .collect();
            for name in [
                "validate",
                "queue",
                "reader_acquire",
                "authorize",
                "prepare",
                "provenance",
                "coverage",
                "warnings",
                "result",
                "cleanup",
                "query",
            ] {
                assert!(
                    closed
                        .iter()
                        .any(|event| event["span"]["phase"] == name
                            && event["span"]["outcome"] == "ok"),
                    "missing successful phase {name}"
                );
            }
        }
        store.retire(&identity).await.unwrap();
    }
}
