//! The one history route that changes anything: a review of a queued memory.
use super::{allowed_hosts, record_fixture};
use serde_json::{Value, json};

/// A dashboard over the stand-in service, bound to loopback or as one other
/// machines can reach, without a services configuration.
pub(super) async fn dashboard(
    paths: crate::core::Paths,
    loopback: bool,
    token: Option<&str>,
) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = crate::router(std::sync::Arc::new(crate::Dash {
        console: crate::mcp::console::Console::new(crate::core::Paths::default()),
        paths,
        hosts: allowed_hosts(address),
        loopback,
        access: crate::access::Access::new(token),
        model_work: std::sync::Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
    }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

fn keep(revision: i64, queue_revision: &str) -> Value {
    json!({
        "operation_id": "click-1",
        "record": {"node_id": "local", "id": "fixture-record", "revision": revision},
        "action": "keep",
        "queue_revision": queue_revision,
    })
}

#[tokio::test]
async fn dashboard_review_is_revision_bound_and_accepted_only_where_settings_are() {
    let (_directory, paths, id) = record_fixture().await;
    let private = dashboard(paths.clone(), true, None).await;
    let open = dashboard(paths.clone(), false, None).await;
    let locked = dashboard(paths, true, Some("fixture-access-token")).await;
    let client = reqwest::Client::new();
    let url = |address: std::net::SocketAddr| format!("http://{address}/api/records/review");
    let send = |address, body: Value| {
        let request = client.post(url(address)).json(&body);
        async move { request.send().await.unwrap() }
    };

    // Behind the same sign-in as every route that reads history.
    let unsigned = send(locked, keep(1, "fixture")).await;
    assert_eq!(unsigned.status(), reqwest::StatusCode::UNAUTHORIZED);
    let signed = client
        .post(url(locked))
        .bearer_auth("fixture-access-token")
        .json(&keep(1, "fixture"));
    assert_eq!(
        signed.send().await.unwrap().status(),
        reqwest::StatusCode::OK
    );
    let taken: Value = client
        .get(format!("http://{private}/api/records/queue"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(taken["reviewable"], true);

    // A dashboard other machines can reach, without the services opt-in,
    // shows the queue but takes no review.
    let shown: Value = client
        .get(format!("http://{open}/api/records/queue"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (&shown["total"], &shown["reviewable"]),
        (&1.into(), &false.into())
    );
    let refused = send(open, keep(1, "fixture")).await;
    assert_eq!(refused.status(), reqwest::StatusCode::FORBIDDEN);
    // Another site cannot review through the reader's browser, and the route
    // only takes a POST.
    let foreign = client
        .post(url(private))
        .header("Origin", "http://evil.invalid")
        .json(&keep(1, "fixture"));
    assert_eq!(
        foreign.send().await.unwrap().status(),
        reqwest::StatusCode::FORBIDDEN
    );
    let read = client.get(url(private)).send().await.unwrap();
    assert_eq!(read.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);

    // The decision reaches the service as the dashboard's, and the same
    // operation sent again answers the same.
    let own = client
        .post(url(private))
        .header("Origin", format!("http://{private}"))
        .json(&keep(1, "fixture"));
    let accepted = own.send().await.unwrap();
    assert_eq!(accepted.status(), reqwest::StatusCode::OK);
    assert_eq!(accepted.headers()["cache-control"], "no-store");
    let receipt: Value = accepted.json().await.unwrap();
    assert_eq!(
        (&receipt["record_id"], &receipt["revision"]),
        (&id.into(), &1.into())
    );
    let again: Value = send(private, keep(1, "fixture"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(again, receipt);

    // A page that read an earlier queue, or an earlier revision of the
    // record, is told so and nothing is sent again.
    let stale = send(private, keep(1, "earlier")).await;
    assert_eq!(stale.status(), reqwest::StatusCode::CONFLICT);
    let moved = send(private, keep(2, "fixture")).await;
    assert_eq!(moved.status(), reqwest::StatusCode::CONFLICT);
    let error: Value = moved.json().await.unwrap();
    assert_eq!(error["error"]["kind"], "conflict");

    // Only the typed decision is taken: no text, evidence or origin from the
    // browser.
    for (field, value) in [
        ("via", json!("agent")),
        (
            "evidence",
            json!([{"message_id": "source", "quote": "port 8080"}]),
        ),
        ("statement", json!("Something else")),
    ] {
        let mut extra = keep(1, "fixture");
        extra[field] = value;
        let rejected = send(private, extra).await;
        assert_eq!(
            rejected.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
    let mut unknown = keep(1, "fixture");
    unknown["action"] = json!("forget");
    let rejected = send(private, unknown).await;
    assert_eq!(rejected.status(), reqwest::StatusCode::BAD_REQUEST);
}
