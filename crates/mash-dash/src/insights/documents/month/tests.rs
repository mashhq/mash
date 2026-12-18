use super::{key, start, writing, written};
use crate::insights::reflection::section::tests::{Mode, fixture, page};
use mash_app::core::insights::documents::{
    MonthPreset, ReportSection, ReportSectionKind, ReportSectionWidth,
};

fn prepared() -> mash_app::core::insights::documents::PreparedDocument {
    let mut prepared = page().prepared;
    prepared.preset = Some(MonthPreset {
        month: "2026-11-01".into(),
        time_zone: "America/New_York".into(),
    });
    prepared.report.definition.sections = [
        ReportSectionKind::Summary,
        ReportSectionKind::Topics,
        ReportSectionKind::Priorities,
        ReportSectionKind::Observations,
        ReportSectionKind::Projects,
        ReportSectionKind::Friction,
        ReportSectionKind::Automations,
        ReportSectionKind::Questions,
        ReportSectionKind::TimePattern,
    ]
    .into_iter()
    .map(|kind| ReportSection::Builtin {
        id: format!("{kind:?}"),
        kind,
        enabled: true,
        width: ReportSectionWidth::Normal,
    })
    .collect();
    prepared
}

#[tokio::test]
async fn automatic_month_keeps_successes_and_does_not_retry_failed_sections() {
    let fixture = fixture(Mode::Writes).await;
    let prepared = prepared();
    let group = key(&prepared);
    let started = start(fixture.dash.clone(), prepared.clone()).await.unwrap();
    assert!(matches!(started, writing::Status::Writing { .. }));
    let finished = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let status = fixture.dash.reflections.reports.status(&group);
            if !matches!(status, writing::Status::Writing { .. }) {
                break status;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    // The fake model writes Summary correctly, then returns that wrong shape
    // for the other eight kinds. All still get their own bounded attempt.
    assert!(matches!(finished, writing::Status::Failed { .. }));
    assert!(matches!(
        fixture
            .dash
            .reflections
            .reports
            .status(&writing::key(&prepared, ReportSectionKind::Summary)),
        writing::Status::Complete { .. }
    ));
    for kind in written(&prepared).into_iter().skip(1) {
        assert!(matches!(
            fixture
                .dash
                .reflections
                .reports
                .status(&writing::key(&prepared, kind)),
            writing::Status::Failed { .. }
        ));
    }
    assert_eq!(
        start(fixture.dash.clone(), prepared).await.unwrap(),
        finished
    );
    let requests = fixture.server.requests.lock().unwrap();
    let calls: Vec<_> = requests
        .iter()
        .filter(|(path, _)| path == "/chat/completions")
        .collect();
    assert_eq!(calls.len(), 17);
    assert!(
        calls
            .iter()
            .map(|(_, request)| request["max_tokens"].as_u64().unwrap())
            .sum::<u64>()
            <= 100_000
    );
    assert_eq!(fixture.dash.questions.available_permits(), 2);
}

#[tokio::test]
async fn saved_reports_cannot_start_automatic_writing() {
    let fixture = fixture(Mode::Writes).await;
    assert!(start(fixture.dash.clone(), page().prepared).await.is_err());
    assert!(fixture.server.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_automatic_month_has_one_fresh_conversation_after_a_non_draft_correction() {
    let fixture = fixture(Mode::NeedsFreshConversation).await;
    let page = super::Page {
        prepared: prepared(),
        data: page().data,
    };
    assert!(
        super::write_all(&fixture.dash, &page, &written(&page.prepared), 100_000)
            .await
            .is_err()
    );
    let requests = fixture.server.requests.lock().unwrap();
    let calls: Vec<_> = requests
        .iter()
        .filter(|(path, _)| path == "/chat/completions")
        .collect();
    assert_eq!(calls.len(), 19);
    assert_eq!(calls[2].1["messages"], calls[0].1["messages"]);
    assert_ne!(calls[2].1["messages"], calls[1].1["messages"]);
    assert!(
        calls
            .iter()
            .map(|(_, request)| request["max_tokens"].as_u64().unwrap())
            .sum::<u64>()
            <= 100_000
    );
    assert_eq!(
        requests
            .iter()
            .filter(|(_, request)| request["operation"] == "document_section")
            .count(),
        1
    );
}

#[tokio::test]
async fn credit_failure_stops_the_batch_without_more_model_requests() {
    let fixture = fixture(Mode::Fails).await;
    let page = super::Page {
        prepared: prepared(),
        data: page().data,
    };
    assert!(
        super::write_all(&fixture.dash, &page, &written(&page.prepared), 100_000)
            .await
            .is_err()
    );
    for kind in written(&page.prepared) {
        assert!(matches!(
            fixture
                .dash
                .reflections
                .reports
                .status(&writing::key(&page.prepared, kind)),
            writing::Status::Failed { .. }
        ));
    }
    assert_eq!(
        fixture
            .server
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(path, _)| path == "/chat/completions")
            .count(),
        1
    );
}

#[test]
fn monthly_batch_uses_only_enabled_written_sections() {
    let mut prepared = prepared();
    if let ReportSection::Builtin { enabled, .. } = &mut prepared.report.definition.sections[0] {
        *enabled = false;
    }
    prepared
        .report
        .definition
        .sections
        .push(ReportSection::Builtin {
            id: "numbers".into(),
            kind: ReportSectionKind::Numbers,
            enabled: true,
            width: ReportSectionWidth::Normal,
        });
    let kinds = written(&prepared);
    assert_eq!(kinds.len(), 8);
    assert!(!kinds.contains(&ReportSectionKind::Summary));
    assert!(!kinds.contains(&ReportSectionKind::Numbers));
}

#[tokio::test]
async fn empty_current_and_stale_months_never_start_automatic_generation() {
    use mash_app::core::insights::document_sections::{SectionRead, State};
    for state in [None, Some(State::Current), Some(State::Stale)] {
        let fixture = fixture(Mode::Writes).await;
        let mut shown = page().data;
        if let Some(state) = state {
            let mut saved = crate::insights::reflection::section::write(
                &fixture.dash,
                &page(),
                ReportSectionKind::Summary,
            )
            .await
            .unwrap();
            saved.state = state;
            shown.sections.push(SectionRead {
                id: "Summary".into(),
                kind: ReportSectionKind::Summary,
                result: Some(saved),
            });
        } else {
            shown.context.chats.clear();
        }
        *fixture.server.read.lock().unwrap() = Some(shown);
        let calls = || {
            fixture
                .server
                .requests
                .lock()
                .unwrap()
                .iter()
                .filter(|(path, _)| path == "/chat/completions")
                .count()
        };
        let before = calls();
        assert_eq!(
            start(fixture.dash.clone(), prepared()).await.unwrap(),
            writing::Status::Idle
        );
        assert_eq!(calls(), before);
        assert_eq!(fixture.dash.questions.available_permits(), 2);
    }
}
