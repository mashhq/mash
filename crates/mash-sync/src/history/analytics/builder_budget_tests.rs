use super::{Scalar, bound_result_rows, encoded_size};
use serde::Serialize;

#[derive(Clone, Serialize)]
struct Envelope {
    rows: Vec<Vec<Scalar>>,
    truncated: bool,
    advice: String,
}

#[test]
fn analytics_builder_response_budget_counts_escaped_rows_and_envelope() {
    for count in [0, 1, 2, 100] {
        for truncated in [false, true] {
            let original = Envelope {
                rows: (0..count)
                    .map(|index| vec![Scalar::Text(format!("\"\\\n日本語 {index}"))])
                    .collect(),
                truncated,
                advice: "Query guidance".into(),
            };
            let full_size = encoded_size(&original).unwrap();
            for maximum in [10, 70, 100, full_size - 1, full_size, full_size + 1] {
                let mut value = original.clone();
                let result =
                    bound_result_rows(&mut value.rows, &mut value.truncated, full_size, maximum);
                if result.is_ok() {
                    assert!(encoded_size(&value).unwrap() <= maximum);
                    assert_eq!(value.rows, original.rows[..value.rows.len()]);
                    assert_eq!(value.truncated, truncated || value.rows.len() < count);
                } else {
                    assert_eq!(value.rows, Vec::<Vec<Scalar>>::new());
                    assert!(encoded_size(&value).unwrap() > maximum);
                }
            }
        }
    }
}

#[test]
fn analytics_builder_limit_note_keeps_truncated_for_safety_caps() {
    let result = |rows: usize, truncated: bool| super::ResultSet {
        columns: Vec::new(),
        rows: vec![vec![Scalar::Integer(1)]; rows],
        truncated,
        provenance: super::Provenance {
            source_revision: String::new(),
            sources: Vec::new(),
            sql: String::new(),
            parameters: std::collections::BTreeMap::new(),
            executed_at: String::new(),
            scope: None,
            excluded_undated_messages: 0,
            coverage: Vec::new(),
        },
        warnings: Vec::new(),
    };
    // (rows read, cut by a cap) -> (rows kept, truncated, limit_reached) at limit 5.
    for (read, cut, kept, truncated, reached) in [
        (6, false, 5, false, true),  // the extra row was read
        (5, true, 5, false, true),   // a cap removed only the extra row
        (5, false, 5, false, false), // exactly five matched
        (3, false, 3, false, false),
        (3, true, 3, true, false), // a cap removed rows the caller asked for
    ] {
        let mut value = result(read, cut);
        let mut advice = Vec::new();
        super::builder_execution::note_limit(&mut value, &mut advice, 5);
        assert_eq!((value.rows.len(), value.truncated), (kept, truncated));
        assert_eq!(
            advice
                .iter()
                .map(|advice| advice.code.as_str())
                .collect::<Vec<_>>(),
            if reached {
                vec!["limit_reached"]
            } else {
                Vec::new()
            }
        );
    }
}

#[test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
fn postgres_analytics_builder_deadline_includes_waiting_to_compile() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (store, identity) = super::tests::fixture().await;
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, held) = std::sync::mpsc::channel();
        let blocker = tokio::task::spawn_blocking(move || {
            entered.send(()).unwrap();
            held.recv().unwrap();
        });
        waiting.await.unwrap();
        let request = serde_json::from_value(serde_json::json!({
            "version":1, "measures":[{"name":"prompts"}],
            "limits":{"timeout_ms":20,"max_rows":100,"max_bytes":10000}
        }))
        .unwrap();
        let answer = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            store.analyze_builder(&identity, std::slice::from_ref(&identity.node_id), request),
        )
        .await;
        release.send(()).unwrap();
        blocker.await.unwrap();
        let error = answer
            .expect("deadline must cover compilation admission")
            .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::QueryTimeout);
        assert!(!error.error.retryable);
        assert!(error.error.message.contains("0.02 s time limit"));
        store.retire(&identity).await.unwrap();
    });
}
