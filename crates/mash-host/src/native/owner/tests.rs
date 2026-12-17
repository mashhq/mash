use super::super::tests::{Service, until};
use super::*;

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
