//! The route that changes projects: revision-bound, typed, and accepted only
//! where settings are.
use super::record_fixture;
use super::review::dashboard;
use serde_json::{Value, json};

fn join(revision: &str) -> Value {
    json!({
        "revision": revision,
        "change": {
            "action": "join",
            "identifier": {"kind": "folder", "node_id": "local", "path": "/home/sam/tmp-atlas"},
            "project": {"kind": "repository", "address": "github.com/acme/atlas"},
        },
    })
}

fn relocate(revision: &str, confirm: Option<&str>) -> Value {
    let mut request = json!({
        "from": {"kind": "repository", "identity": "github.com/acme/atlas"},
        "to": {"kind": "personal"},
    });
    if let Some(confirm) = confirm {
        request["confirm"] = json!(confirm);
    }
    json!({"revision": revision, "move": request})
}

#[tokio::test]
async fn project_changes_are_revision_bound_and_accepted_only_where_settings_are() {
    let (_directory, paths, _) = record_fixture().await;
    let private = dashboard(paths.clone(), true, None).await;
    let open = dashboard(paths, false, None).await;
    let client = reqwest::Client::new();
    let url = |address: std::net::SocketAddr, path: &str| format!("http://{address}{path}");
    let send = |address, body: Value| {
        let request = client
            .post(url(address, "/api/projects/change"))
            .json(&body);
        async move { request.send().await.unwrap() }
    };

    let read: Value = client
        .get(url(private, "/api/projects"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(read["editable"], true);
    assert_eq!(read["projects"][0]["aliases"][1]["source"], "confirmed");
    let revision = read["revision"].as_str().unwrap().to_owned();
    assert_eq!(revision.len(), 32);

    // Indexing changes counts, not what a change depends on.
    let mut counted: crate::projects::Listing =
        serde_json::from_value(super::service::projects()).unwrap();
    counted.projects[0].chats += 5;
    assert_eq!(crate::project_changes::revision(&counted), revision);
    counted.projects[0].name = "Renamed".into();
    assert_ne!(crate::project_changes::revision(&counted), revision);

    // A dashboard other machines can reach, without the services opt-in,
    // shows the projects but takes no change.
    let shown: Value = client
        .get(url(open, "/api/projects"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(shown["editable"], false);
    assert_eq!(
        send(open, join(&revision)).await.status(),
        reqwest::StatusCode::FORBIDDEN
    );
    // Another site cannot change projects through the reader's browser.
    let foreign = client
        .post(url(private, "/api/projects/change"))
        .header("Origin", "http://evil.invalid")
        .json(&join(&revision));
    assert_eq!(
        foreign.send().await.unwrap().status(),
        reqwest::StatusCode::FORBIDDEN
    );

    // The change the page made reaches the service.
    let joined = send(private, join(&revision)).await;
    assert_eq!(joined.status(), reqwest::StatusCode::OK);
    let joined: Value = joined.json().await.unwrap();
    assert_eq!(joined["changed"]["changed"], true);

    // A page that read earlier projects is told so; nothing is sent.
    let stale = send(private, join("earlier")).await;
    assert_eq!(stale.status(), reqwest::StatusCode::CONFLICT);
    let error: Value = stale.json().await.unwrap();
    assert_eq!(error["error"]["kind"], "conflict");

    // A move is previewed, then confirmed against the preview; a preview
    // reads, so it needs no revision, and a confirm naming another selection
    // is the service's conflict.
    let preview: Value = send(private, relocate("any", None))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        (&preview["moved"]["moved"], &preview["moved"]["revision"]),
        (&json!(false), &json!("preview-1"))
    );
    assert_eq!(
        send(private, relocate("earlier", Some("preview-1")))
            .await
            .status(),
        reqwest::StatusCode::CONFLICT
    );
    let moved: Value = send(private, relocate(&revision, Some("preview-1")))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(moved["moved"]["moved"], true);
    let changed = send(private, relocate(&revision, Some("preview-0"))).await;
    assert_eq!(changed.status(), reqwest::StatusCode::CONFLICT);
    let error: Value = changed.json().await.unwrap();
    assert_eq!(
        (&error["error"]["kind"], &error["error"]["retryable"]),
        (&json!("conflict"), &json!(false))
    );

    // One change or one move, typed, and nothing else.
    for body in [
        json!({"revision": revision}),
        json!({"revision": revision, "change": join(&revision)["change"], "move": relocate(&revision, None)["move"]}),
        json!({"revision": revision, "change": {"action": "rename_folder", "path": "/"}}),
        json!({"revision": revision, "command": "rm -rf /"}),
    ] {
        assert_eq!(
            send(private, body).await.status(),
            reqwest::StatusCode::BAD_REQUEST
        );
    }
}
