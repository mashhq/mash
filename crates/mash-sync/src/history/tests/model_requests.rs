//! The gateway's requests: a group's month adds up what each reported,
//! another group's requests are its own, and removing a machine removes its.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::urls;

fn identity(group: &str, node: &str) -> Identity {
    Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    }
}

fn request(input: u64, output: u64, charged: Option<f64>) -> ModelRequest<'static> {
    ModelRequest {
        model: "fixture/model",
        input_tokens: input,
        output_tokens: output,
        reasoning_tokens: 3,
        charged_cost_usd: charged,
        cost_usd: charged.or(Some(0.5)),
        cost_estimated: charged.is_none(),
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_model_requests_add_up_by_group_and_go_with_their_machine() {
    let (url, admin) = urls();
    Scratch::run("model_requests", &url, &admin, async |scratch| {
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let first = identity("spend", "first");
        let second = identity("spend", "second");
        let other = identity("elsewhere", "first");
        for machine in [&first, &second, &other] {
            store.admit(machine).await.unwrap();
        }
        assert_eq!(
            store.model_spend("spend").await.unwrap(),
            RunTotals::default()
        );
        store
            .record_model_request(&first, &request(100, 20, Some(0.25)))
            .await
            .unwrap();
        let charged = store.model_spend("spend").await.unwrap();
        assert_eq!((charged.input_tokens, charged.output_tokens), (100, 20));
        assert_eq!(charged.cost_usd, Some(0.25));
        assert!(!charged.cost_estimated);
        store
            .record_model_request(&second, &request(300, 80, None))
            .await
            .unwrap();
        store
            .record_model_request(&other, &request(9_000, 9_000, None))
            .await
            .unwrap();
        let month = store.model_spend("spend").await.unwrap();
        assert_eq!((month.input_tokens, month.output_tokens), (400, 100));
        assert_eq!(month.cost_usd, Some(0.75));
        assert!(month.cost_estimated);
        store.retire(&second).await.unwrap();
        let left = store.model_spend("spend").await.unwrap();
        assert_eq!((left.input_tokens, left.output_tokens), (100, 20));
        assert_eq!(
            store.model_spend("elsewhere").await.unwrap().input_tokens,
            9_000
        );
        store.pool.close().await;
    })
    .await;
}
