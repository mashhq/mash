//! The core's side of the usage log: when the surface recording a call has
//! opened a trace, note the operation, its time, the index and settings it
//! ran against, and for a search what `--diagnostics` would report. Also
//! owns stage capture, which diagnostics and the trace share.
use std::future::Future;
use std::path::Path;
use std::time::Instant;

use super::{Operation, Response};
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::observability::retrieval::Capture;
use crate::usage::{Trace, trace};

pub(super) struct Observation {
    started: Instant,
    operation: &'static str,
    capture: Option<Capture>,
    trace: Option<Trace>,
    /// Whether the caller asked for diagnostics in the answer itself.
    diagnostics: bool,
}

pub(super) fn begin(operation: &Operation, started: Instant) -> Observation {
    let trace = Trace::current();
    let search = matches!(operation, Operation::Search { .. });
    let diagnostics = matches!(
        operation,
        Operation::Search {
            diagnostics: true,
            ..
        }
    );
    Observation {
        started,
        operation: operation.name(),
        capture: (diagnostics || (search && trace.is_some())).then(Capture::default),
        trace,
        diagnostics,
    }
}

/// Whether a search should work out its diagnostics although the caller did
/// not ask for them: the trace keeps them, and the answer goes out without.
pub(super) fn keeps_diagnostics() -> bool {
    Trace::current().is_some()
}

impl Observation {
    pub(super) async fn run(
        self,
        work: impl Future<Output = Result<Response, AppError>>,
    ) -> Result<Response, AppError> {
        let mut result = match &self.capture {
            Some(capture) => capture.scope(work).await,
            None => work.await,
        };
        let elapsed = crate::progress::milliseconds(self.started);
        if let Ok(Response::Search(response)) = &mut result {
            if let Some(diagnostics) = &mut response.diagnostics {
                diagnostics.elapsed_ms = elapsed;
                if let Some(capture) = &self.capture {
                    diagnostics.record(capture.finish());
                }
            }
            if let Some(trace) = &self.trace {
                let diagnostics = if self.diagnostics {
                    response.diagnostics.clone()
                } else {
                    response.diagnostics.take()
                };
                let searched = trace::searched(response, diagnostics);
                let ranked = trace::ranked(&response.results);
                trace.note(|details| {
                    details.search = Some(searched);
                    details.ranked = ranked;
                });
            }
        }
        if let Some(trace) = &self.trace {
            trace.note(|details| {
                details.operation = Some(self.operation);
                details.core_ms = Some(elapsed);
            });
        }
        result
    }
}

/// Note the machine, the settings and the index a call runs against.
pub(super) async fn context(configuration: &ResolvedConfig, database: &Path) {
    let Some(trace) = Trace::current() else {
        return;
    };
    let node = trace::node(configuration);
    let settings = trace::settings(configuration);
    let database = database.to_path_buf();
    let index = crate::blocking(move || Ok(trace::index_state(&database)))
        .await
        .ok()
        .flatten();
    trace.note(|details| {
        details.node = node;
        details.settings = Some(settings);
        details.index = index;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::SearchResponse;
    use crate::views::diagnostics::{Diagnostics, Scope};

    fn search(diagnostics: bool) -> Operation {
        Operation::Search {
            shared_vector_search: None,
            query: "needle".into(),
            intent: None,
            limit: None,
            offset: 0,
            unit: None,
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            diagnostics,
            filters: Box::default(),
            shared: false,
            local: true,
        }
    }

    /// One chat result, with the diagnostics a traced search always works out.
    fn answer() -> Response {
        let mut response: SearchResponse = serde_json::from_value(serde_json::json!({
            "query": "needle", "realized_mode": "local-lexical", "unit": "chats",
            "shared": false, "next_offset": 10,
            "results": [{"chat_id": "c1", "provider": "codex", "node_id": null, "score": 0.75,
                "matches": [{"message_id": "m1", "node_id": null, "role": "user",
                    "created_at": null, "snippet": "needle",
                    "projection_span": {"start_char": 0, "end_char": 6},
                    "rerank_score": 0.5, "fusion_score": 0.25, "copies": []}]}]
        }))
        .unwrap();
        response.diagnostics = Some(Diagnostics::new(
            &response,
            Scope::Local,
            crate::search_results::Page {
                offset: 0,
                limit: 10,
            },
            crate::views::config::Fusion::default(),
            crate::views::config::Ranking::default(),
        ));
        Response::Search(response)
    }

    async fn observed(operation: &Operation) -> Response {
        begin(operation, Instant::now())
            .run(async { Ok(answer()) })
            .await
            .unwrap()
    }

    fn diagnostics(response: &Response) -> bool {
        matches!(response, Response::Search(search) if search.diagnostics.is_some())
    }

    #[tokio::test]
    async fn a_traced_search_keeps_its_diagnostics_and_scores_out_of_the_answer() {
        let trace = Trace::default();
        let response = trace.scope(observed(&search(false))).await;
        assert!(
            !diagnostics(&response),
            "the caller did not ask for diagnostics"
        );
        let details = serde_json::to_value(trace.take()).unwrap();
        assert_eq!(details["operation"], "search");
        assert!(details["core_ms"].is_u64());
        assert_eq!(details["search"]["mode"], "local-lexical");
        assert_eq!(details["search"]["next_offset"], 10);
        assert_eq!(details["search"]["limit"], 10);
        assert_eq!(details["search"]["requested_scope"], "local");
        assert!(details["search"]["stages"].is_array());

        let trace = Trace::default();
        let response = trace.scope(observed(&search(true))).await;
        assert!(diagnostics(&response), "asked for, so answered and kept");
        let details = trace.take();
        assert!(
            details
                .search
                .is_some_and(|search| search.diagnostics.is_some())
        );
        assert_eq!(details.ranked.len(), 1);
        let ranked = &details.ranked[0];
        assert_eq!((ranked.kind, ranked.id.as_str()), ("chat", "c1"));
        assert_eq!(ranked.score, Some(0.75));
        assert_eq!(ranked.fusion_score, Some(0.25));
        assert_eq!(ranked.rerank_score, Some(0.5));
        assert_eq!(ranked.matches, Some(1));
    }

    #[tokio::test]
    async fn without_a_trace_nothing_is_kept_and_diagnostics_stay_as_asked() {
        assert!(!keeps_diagnostics());
        assert!(diagnostics(&observed(&search(true)).await));
        // No surface is recording, so the core asked search for nothing extra;
        // diagnostics present anyway are the answer's own and are left alone.
        assert!(diagnostics(&observed(&search(false)).await));
    }
}
