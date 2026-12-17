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
        cached_input_tokens: input / 2,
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
            ModelSpend::default()
        );
        store
            .record_model_request(&first, &request(100, 20, Some(0.25)))
            .await
            .unwrap();
        let charged = store.model_spend("spend").await.unwrap().totals;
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
        let spend = store.model_spend("spend").await.unwrap();
        assert_eq!(spend.cached_input_tokens, 200);
        let month = spend.totals;
        assert_eq!((month.input_tokens, month.output_tokens), (400, 100));
        assert_eq!(month.cost_usd, Some(0.75));
        assert!(month.cost_estimated);
        let cached: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT input_tokens,cached_input_tokens FROM mash.model_requests
             WHERE group_id='spend' ORDER BY input_tokens",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert_eq!(cached, [(100, 50), (300, 150)]);
        // More cached tokens than input is never stored.
        let mut over = request(10, 0, None);
        over.cached_input_tokens = 50;
        let lone = identity("cached", "first");
        store.admit(&lone).await.unwrap();
        store.record_model_request(&lone, &over).await.unwrap();
        let (stored,): (i64,) = sqlx::query_as(
            "SELECT cached_input_tokens FROM mash.model_requests WHERE input_tokens=10",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(stored, 10);
        store.retire(&second).await.unwrap();
        let left = store.model_spend("spend").await.unwrap().totals;
        assert_eq!((left.input_tokens, left.output_tokens), (100, 20));
        assert_eq!(
            store
                .model_spend("elsewhere")
                .await
                .unwrap()
                .totals
                .input_tokens,
            9_000
        );
        store.pool.close().await;
    })
    .await;
}
