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
    let (_service, launch, mut process) = child(
        "trap '' INT\ntouch ready\nwhile :; do sleep 0.02; done",
        Duration::from_millis(100),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), stop(&mut process, &launch))
        .await
        .unwrap();
    assert!(!process.wait().await.unwrap().success());
}
