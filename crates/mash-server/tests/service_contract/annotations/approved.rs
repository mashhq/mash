//! A run the person started never spends past what they approved: a model
//! service whose replies run far longer than estimated stops the run at the
//! estimate plus the group's margin, in tokens or, where the estimate had a
//! price, in dollars, with what was written kept and the rest offered in a
//! new estimate.
use super::{fake, finished, seed, selection, start, table};
use mash_protocol::shared::protocol::annotations::{Estimate, RunState};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_stops_a_run_at_its_approved_estimate_and_offers_the_rest() {
    // Each reply says it read 60,000 tokens: far more than the estimate.
    let model = fake::fake(Duration::from_millis(30), None, 60_000).await;
    let service = super::Service::with_table(&table(&model.base, 1, None));
    let names: Vec<String> = (0..6).map(|n| format!("long{n}")).collect();
    let chats: Vec<(&str, &str)> = names.iter().map(|chat| (chat.as_str(), "")).collect();
    seed(&service, &chats).await;
    let (estimate, _) = start(&service, &chats).await;
    let approved = (estimate.input_tokens + estimate.output_tokens) * 120 / 100;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Stopped, "{run:?}");
    assert!(run.over_estimate);
    assert!(
        run.message
            .as_deref()
            .unwrap()
            .contains("what you approved")
    );
    assert!(run.done < 6, "{}", run.done);
    // No request went out once the approved spend was passed: at most the
    // one that crossed it, with the chat in flight.
    let spent = run.input_tokens + run.output_tokens;
    let per_request = 60_000 + 200;
    assert!(
        spent < approved + 2 * per_request,
        "{spent} against {approved}"
    );
    let requests = model.counts.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), requests);
    // What it wrote is kept; a new estimate covers only the rest.
    let again: Estimate = service
        .json("annotations/estimate", super::FIRST, &selection(&chats))
        .await;
    assert_eq!(again.current, run.done);
    assert_eq!(again.to_annotate, 6 - run.done - run.failed);
    service.cleanup().await;
}

/// A run whose replies, nearly all reasoning, take their whole allowance:
/// each costs more than the estimate counted on, and the dollars stop the
/// run before they pass what the person approved, though its tokens fit.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_stops_on_its_approved_dollars_before_passing_them() {
    let prices = fake::Prices {
        prompt: 0.000_001,
        completion: 0.000_01,
    };
    let model = fake::priced(Duration::from_millis(20), 300, prices).await;
    let service = super::Service::with_table(&table(&model.base, 2, None));
    let names: Vec<String> = (0..8).map(|n| format!("dear{n}")).collect();
    let chats: Vec<(&str, &str)> = names.iter().map(|chat| (chat.as_str(), "")).collect();
    seed(&service, &chats).await;
    let (estimate, _) = start(&service, &chats).await;
    let estimated = estimate
        .cost_usd
        .expect("the listed prices price the estimate");
    let approved = estimated * 1.2;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Stopped, "{run:?}");
    assert!(run.over_estimate);
    let said = run.message.clone().unwrap();
    assert!(said.contains("what you approved: $"), "{said}");
    assert!(said.contains(&format!("${approved:.4}")), "{said}");
    // Charged, never past what was approved, and stopped near it: within
    // what the requests that could be in flight at once would cost.
    let charged = run.charged_cost_usd.unwrap();
    assert!(!run.cost_estimated);
    assert!(charged <= approved + 1e-9, "{charged} against {approved}");
    let most = 300.0 * prices.prompt + 4_000.0 * prices.completion;
    assert!(
        charged > approved - 3.0 * most,
        "{charged} against {approved}"
    );
    // Its tokens were within what was approved: dollars stopped it.
    let tokens = (estimate.input_tokens + estimate.output_tokens) * 120 / 100;
    assert!(run.input_tokens + run.output_tokens <= tokens);
    // Every request asked for its reply's room alone, reasoning off by
    // default, and nothing went out after the run stopped.
    let asked = model.counts.asked.lock().unwrap().clone();
    assert!(!asked.is_empty());
    for request in &asked {
        let allowance = request.max_tokens.unwrap();
        assert!((1_500..=4_000).contains(&allowance), "{request:?}");
        assert_eq!(request.reasoning_effort.as_deref(), Some("none"));
    }
    let requests = model.counts.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), requests);
    let again: Estimate = service
        .json("annotations/estimate", super::FIRST, &selection(&chats))
        .await;
    assert_eq!(again.to_annotate, 8 - run.done - run.failed);
    service.cleanup().await;
}
