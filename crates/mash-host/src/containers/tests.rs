use crate::test_support::Fixture;

#[tokio::test]
async fn both_writers_stop_before_report_handoff_and_start() {
    let fixture = Fixture::new(&["docker"], "never");
    crate::start(&fixture.host).await.unwrap();
    let calls = fixture.calls();
    let stop = calls
        .iter()
        .position(|call| call.ends_with(" stop mash insights"))
        .unwrap();
    let handoff = calls
        .iter()
        .position(|call| {
            call.ends_with(" --profile maintenance run --rm --no-deps insights-ownership")
        })
        .unwrap();
    let up = calls
        .iter()
        .position(|call| call.contains(" up --detach"))
        .unwrap();
    assert!(stop < handoff && handoff < up);
}

#[tokio::test]
async fn failed_stop_or_handoff_never_starts_either_writer() {
    for pattern in [
        "*' stop mash insights'",
        "*' run --rm --no-deps insights-ownership'",
    ] {
        let fixture = Fixture::new(&["docker"], pattern);
        let error = crate::start(&fixture.host).await.unwrap_err();
        assert!(error.error.message.contains("have not been restarted"));
        assert!(
            !fixture
                .calls()
                .iter()
                .any(|call| call.contains(" up --detach"))
        );
        assert!(!fixture.calls().iter().any(|call| call.contains("down")));
    }
}
