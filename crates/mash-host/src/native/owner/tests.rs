use super::super::tests::{Service, until};
use super::*;

#[tokio::test]
async fn historical_writer_blocks_replacement_until_it_has_exited() {
    let service = Service::new();
    let mut process = tokio::process::Command::new("sleep")
        .arg("30")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let plan = service.plan_of(vec![(Child::Server, "touch replacement".to_owned())]);
    let mut previous = State::new("earlier", plan.ports, &[Child::Insights]);
    previous.children[0].pid = process.id();
    previous.write(&service.layout).unwrap();
    let before = std::fs::read(service.layout.state()).unwrap();
    let error = run(plan, Policy::default(), std::future::pending())
        .await
        .unwrap_err();
    assert!(
        error
            .error
            .message
            .contains(&process.id().unwrap().to_string())
    );
    assert!(error.error.message.contains("No replacement was started"));
    assert_eq!(std::fs::read(service.layout.state()).unwrap(), before);
    assert!(!service.root.path().join("replacement").exists());
    assert!(process.try_wait().unwrap().is_none());
    process.kill().await.unwrap();
    process.wait().await.unwrap();
    let plan = service.plan_of(Vec::new());
    run(plan, Policy::default(), std::future::ready(()))
        .await
        .unwrap();
    assert_ne!(std::fs::read(service.layout.state()).unwrap(), before);
}

#[tokio::test]
async fn shutdown_records_failed_children_as_stopped_without_losing_their_error() {
    let refusal = serde_json::to_string(&AppError::schema("unsupported fixture schema")).unwrap();
    for body in ["exit 1".to_owned(), format!("echo '{refusal}' >&2\nexit 7")] {
        let service = Service::new();
        let plan = service.plan_of(vec![(Child::Server, body)]);
        let (stop, owner) = super::super::tests::run(plan, super::super::tests::QUICK);
        until("the server is given up on", || {
            service.phase(Child::Server) == Some(Phase::Failed)
        })
        .await;
        let failed = State::read(&service.layout).unwrap();
        let failed = failed.child(Child::Server).unwrap();
        assert!(failed.last_error.is_some());
        stop.send(()).unwrap();
        owner.await.unwrap().unwrap();
        let stopped = State::read(&service.layout).unwrap();
        let stopped = stopped.child(Child::Server).unwrap();
        assert_eq!((stopped.phase, stopped.pid), (Phase::Stopped, None));
        assert_eq!(stopped.last_error, failed.last_error);
        assert_eq!(stopped.restarts, failed.restarts);
    }
}

async fn child(body: &str, grace: Duration) -> (Service, Launch, tokio::process::Child) {
    let service = Service::new();
    let mut plan = service.plan_of(vec![(Child::Postgres, body.to_owned())]);
    let mut launch = plan.launches.pop().unwrap();
    launch.grace = grace;
    let process = spawn(&launch, &[], &service.layout).unwrap();
    until("the child installed its signal handler", || {
        service.root.path().join("ready").exists()
    })
    .await;
    (service, launch, process)
}

#[tokio::test]
async fn shutdown_waits_for_a_slow_child_to_finish_before_its_bound() {
    let (service, launch, mut process) = child(
        "trap 'sleep 0.1; touch finished; exit 0' INT\ntouch ready\nwhile :; do sleep 0.02; done",
        Duration::from_secs(5),
    )
    .await;
    stop(&mut process, &launch).await;
    assert!(process.wait().await.unwrap().success());
    assert!(service.root.path().join("finished").exists());
}

#[tokio::test]
async fn shutdown_ends_a_child_that_ignores_its_stop_signal_at_the_bound() {
    let (_service, mut launch, mut process) = child(
        "trap '' INT\ntouch ready\nwhile :; do sleep 0.02; done",
        Duration::from_millis(100),
    )
    .await;
    launch.child = Child::Server;
    tokio::time::timeout(Duration::from_secs(5), stop(&mut process, &launch))
        .await
        .unwrap();
    assert!(!process.wait().await.unwrap().success());
}

#[tokio::test]
async fn shutdown_preserves_postgres_past_the_observation_bound() {
    let (service, launch, mut process) = child(
        "trap 'while [ ! -e finish-checkpoint ]; do sleep 0.02; done; touch finished; exit 0' INT\ntouch ready\nwhile :; do sleep 0.02; done",
        Duration::from_millis(50),
    ).await;
    let mut stopped = Box::pin(stop(&mut process, &launch));
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut stopped)
            .await
            .is_err()
    );
    assert!(!service.root.path().join("finished").exists());
    std::fs::write(service.root.path().join("finish-checkpoint"), "").unwrap();
    tokio::time::timeout(Duration::from_secs(5), stopped)
        .await
        .unwrap();
    assert!(process.wait().await.unwrap().success());
    assert!(service.root.path().join("finished").exists());
}

#[tokio::test]
async fn shutdown_refuses_to_replace_a_leftover_postgres_still_checkpointing() {
    let (service, mut launch, mut process) = child(
        "trap 'while [ ! -e finish-checkpoint ]; do sleep 0.02; done; exit 0' INT\ntouch ready\nwhile :; do sleep 0.02; done",
        Duration::from_millis(50),
    ).await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    launch.port = listener.local_addr().unwrap().port();
    std::fs::create_dir_all(service.layout.postgres()).unwrap();
    std::fs::write(
        service.layout.postgres().join("postmaster.pid"),
        process.id().unwrap().to_string(),
    )
    .unwrap();
    let mut plan = service.plan_of(Vec::new());
    plan.launches.push(launch);
    let result = stop_leftovers(&plan, None).await;
    assert!(
        result
            .unwrap_err()
            .error
            .message
            .contains("no replacement was started")
    );
    assert!(process.try_wait().unwrap().is_none());
    std::fs::write(service.root.path().join("finish-checkpoint"), "").unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), process.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}
