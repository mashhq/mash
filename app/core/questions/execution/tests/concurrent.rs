use super::*;
use crate::analytics::{Provenance, Query, ResultSet};
use axum::{Json, Router, extract::State, routing::post};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

type Arrived = mpsc::UnboundedSender<oneshot::Sender<()>>;

async fn query(State(arrived): State<Arrived>, Json(input): Json<Query>) -> Json<ResultSet> {
    let (release, wait) = oneshot::channel();
    arrived.send(release).unwrap();
    wait.await.unwrap();
    Json(ResultSet {
        columns: vec![],
        rows: vec![],
        truncated: false,
        warnings: vec![],
        provenance: Provenance {
            source_revision: "test-revision".into(),
            sources: vec![],
            sql: input.sql,
            parameters: BTreeMap::new(),
            executed_at: "2026-01-01T00:00:00Z".into(),
            scope: None,
            excluded_undated_messages: 0,
            coverage: vec![],
        },
    })
}

async fn next(receiver: &mut mpsc::UnboundedReceiver<oneshot::Sender<()>>) -> oneshot::Sender<()> {
    tokio::time::timeout(Duration::from_secs(5), receiver.recv())
        .await
        .expect("ready independent lookups must overlap")
        .expect("query reached the service")
}

#[tokio::test]
async fn ready_lookups_overlap_and_a_free_slot_starts_work_before_the_wave_finishes() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (arrived, mut arrivals) = mpsc::unbounded_channel();
    let app = Router::new()
        .route("/v1/analytics/query", post(query))
        .with_state(arrived);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let mut run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    let (progress, snapshots) = crate::core::questions::progress::Progress::channel();
    run.progress = progress;
    let mut steps: Vec<Step> = (0..6)
        .map(|index| Step {
            id: format!("step{index}"),
            need: "a count".into(),
            proxy: None,
            method: Method::Sql {
                sql: format!("SELECT {index} AS count"),
            },
        })
        .collect();
    let mut duplicate = steps[0].clone();
    duplicate.id = "reused".into();
    steps.push(duplicate);
    let mut plan = plan("[]");
    plan.steps = steps;
    plan.validate().unwrap();
    run.progress.plan(&plan);
    let ask = ask(&plan);
    let mut ran = Ran::default();
    let drive = async {
        use crate::core::questions::progress::State;
        let mut held = Vec::new();
        // The shared analytics client admits two HTTP requests at once.
        for _ in 0..2 {
            held.push(next(&mut arrivals).await);
        }
        let current = snapshots.borrow().clone();
        assert!(
            current
                .steps
                .iter()
                .filter(|step| step.state == State::Running)
                .count()
                >= 2
        );
        assert_eq!(current.steps.last().unwrap().state, State::Queued);
        held.pop().unwrap().send(()).unwrap();
        // Keep the first request blocked through all remaining arrivals. A
        // four-step wave cannot start the fifth; a serial runner cannot even
        // reach the second. The duplicate must need no seventh HTTP request.
        for _ in 2..6 {
            next(&mut arrivals).await.send(()).unwrap();
        }
        for request in held {
            request.send(()).unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            super::super::run(&run, &ask, &mut ran, Pass::Lookups),
            drive
        );
    })
    .await
    .expect("all six unique queries finish without retrying the duplicate");
    assert_eq!(ran.steps.len(), 7);
    assert!(ran.steps.iter().all(|step| step.state == StepState::Done));
    assert!(snapshots.borrow().steps.iter().all(|step| {
        step.state
            == crate::core::questions::progress::State::Finished {
                result: StepState::Done,
            }
    }));
    assert!(
        arrivals.try_recv().is_err(),
        "the duplicate must not make another request"
    );
    server.abort();
}
