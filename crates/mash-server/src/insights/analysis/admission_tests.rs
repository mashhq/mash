//! Batch buffers remain live during preparation, including spare capacity.
use super::*;
use mash_protocol::insights::analysis::{EmbeddingBatch, EmbeddingVector};

fn data() -> Dataset {
    Dataset {
        format_version: 1,
        source_revision: "synthetic-revision".into(),
        sources: Vec::new(),
        warnings: Vec::new(),
        chats: Vec::new(),
        messages: Vec::new(),
        tool_calls: Vec::new(),
        turns: Vec::new(),
        memories: Vec::new(),
        evidence: Vec::new(),
        scope: None,
        excluded_undated_messages: 0,
        excluded_automated_messages: 0,
    }
}

#[test]
fn insights_categories_preparation_reserves_real_batch_capacity_before_preparing() {
    let cancelled = AtomicBool::new(false);
    let work = topics::Work {
        deadline: Instant::now() + Duration::from_secs(2),
        cancelled: &cancelled,
        max_bytes: 8 * 1024 * 1024 + 16_384,
    };
    let options = Options::reflection();
    let mut options = Options {
        action: Action::Prepare,
        ..options
    };
    // Preparation itself fits; retaining a currently empty vector with a real
    // allocation must still be refused under the same request's budget.
    assert!(matches!(
        attempt(data(), None, &options, &work, Code::Deadline),
        Attempt::Complete(_)
    ));
    let batch = EmbeddingBatch {
        vectors: vec![EmbeddingVector {
            fingerprint: "synthetic".into(),
            values: Vec::with_capacity(4096),
        }],
        recipe: "r".into(),
        device: "cpu".into(),
        model: "m".into(),
        dimensions: 2,
    };
    options.action = Action::Topics;
    let category::Attempt::Rejected(error) = category::attempt(
        data(),
        None,
        &options,
        Some(&batch),
        None,
        &work,
        Code::Deadline,
    ) else {
        panic!("retained batch must be admitted before preparation")
    };
    let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
    assert_eq!(error["error"]["code"], "analysis_budget");
}
