//! A run the person started never spends much past what they approved: a
//! model service whose replies run far longer than estimated stops the run
//! at the estimate plus the group's margin, with what was written kept and
//! the rest offered in a new estimate.
use super::{fake, finished, seed, selection, start, table};
use mash_app::shared::protocol::annotations::{Estimate, RunState};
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
