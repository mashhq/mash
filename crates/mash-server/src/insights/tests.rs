use super::*;
use axum::{Router, routing::post};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

async fn worker(State(seen): State<Seen>, headers: HeaderMap, body: String) -> Response {
    let header = |name: &str| headers[name].to_str().unwrap().to_owned();
    // A worker that asks for a token, as one on a loopback port does.
    if body == "guarded" {
        let given = headers
            .get("authorization")
            .map(|value| value.to_str().unwrap());
        if given != Some("Bearer worker-token") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    seen.lock().unwrap().push((
        header("x-mash-reports"),
        header(RUNTIME_TIMEOUT_HEADER),
        body.clone(),
    ));
    if body == "refuse" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if body.contains("reflection_forget") {
        return r#"{"ok":true,"result":{"kind":"reflection_forget_result","removed":2}}"#
            .into_response();
    }
    r#"{"ok":true,"result":1}"#.into_response()
}

async fn served() -> (Runtime, Seen, tokio::task::JoinHandle<()>) {
    let seen = Seen::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let runtime = Runtime::new(format!("http://{}", listener.local_addr().unwrap()), None).unwrap();
    let app = Router::new()
        .route("/run", post(worker))
        .with_state(seen.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (runtime, seen, task)
}

#[tokio::test]
async fn insights_request_reaches_the_worker_unread_with_its_groups_reports() {
    let (runtime, seen, task) = served().await;
    let answer = runtime
        .forward("personal", 31_000, "request".into())
        .await
        .ok()
        .unwrap();
    assert_eq!(answer, br#"{"ok":true,"result":1}"#);
    let other = runtime.forward("work", 1, "request".into()).await;
    assert!(other.is_ok());
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].1, "31000");
    assert_eq!(seen[0].2, "request");
    // The name is the group's hash: the same for one group, never a path,
    // and another group's is another directory.
    assert_eq!(seen[0].0, blake3::hash(b"personal").to_hex().as_str());
    assert_ne!(seen[0].0, seen[1].0);
    task.abort();
}

#[tokio::test]
async fn insights_worker_that_refuses_or_is_absent_is_told_apart() {
    let (runtime, _seen, task) = served().await;
    let Err(refused) = runtime.forward("personal", 1000, "refuse".into()).await else {
        panic!("a refused request has no answer")
    };
    assert_ne!(refused.1.error.kind, mash_model::ErrorKind::Configuration);
    task.abort();
    let _ = task.await;
    let Err(absent) = runtime.forward("personal", 1000, "request".into()).await else {
        panic!("an absent worker has no answer")
    };
    assert_eq!(absent.0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(absent.1.error.kind, mash_model::ErrorKind::Configuration);
}

#[tokio::test]
async fn insights_token_is_sent_when_the_server_has_one() {
    let (mut runtime, _seen, task) = served().await;
    // Without the token the worker refuses, and the client is not told
    // the runtime is missing.
    let Err(refused) = runtime.forward("personal", 1000, "guarded".into()).await else {
        panic!("a request without the token has no answer")
    };
    assert_ne!(refused.1.error.kind, mash_model::ErrorKind::Configuration);
    runtime.token = Some("wrong".to_owned());
    assert!(
        runtime
            .forward("personal", 1000, "guarded".into())
            .await
            .is_err()
    );
    runtime.token = Some("worker-token".to_owned());
    let answer = runtime.forward("personal", 1000, "guarded".into()).await;
    assert_eq!(answer.ok().unwrap(), br#"{"ok":true,"result":1}"#);
    task.abort();
}

#[tokio::test]
async fn insights_forget_asks_the_groups_runtime_and_survives_its_absence() {
    let (runtime, seen, task) = served().await;
    assert_eq!(
        runtime
            .forget_reflections("personal", Forgot::Chat("chat-1"))
            .await,
        Some(2)
    );
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, blake3::hash(b"personal").to_hex().as_str());
        assert_eq!(
            seen[0].2.as_bytes(),
            mash_protocol::insights::forget::encoded(Forgot::Chat("chat-1")).unwrap()
        );
    }
    // A forgotten memory record is named the same way.
    let record = Forgot::Record("record-1");
    assert_eq!(
        runtime.forget_reflections("personal", record).await,
        Some(2)
    );
    assert_eq!(
        seen.lock().unwrap()[1].2,
        r#"{"operation":"reflection_forget","record_ids":["record-1"]}"#
    );
    task.abort();
    let _ = task.await;
    assert_eq!(
        runtime
            .forget_reflections("personal", Forgot::Chat("chat-1"))
            .await,
        None
    );
}

#[test]
fn insights_deadline_is_bounded() {
    let with = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(RUNTIME_TIMEOUT_HEADER, value.parse().unwrap());
        timeout(&headers).ok()
    };
    assert_eq!(timeout(&HeaderMap::new()).ok(), Some(DEFAULT_TIMEOUT_MS));
    assert_eq!(with("150000"), Some(150_000));
    for invalid in ["0", "150001", "-1", "soon", ""] {
        assert_eq!(with(invalid), None, "{invalid}");
    }
}
