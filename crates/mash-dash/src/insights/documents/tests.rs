use super::{ReadRequest, documents, prepare, read};
use crate::insights::reflection::section::tests::{Mode, fixture, page};

#[tokio::test]
async fn monthly_preset_uses_common_read_without_writes_and_binds_followup_identity() {
    let fixture = fixture(Mode::Writes).await;
    let expected = page().prepared;
    let request = || ReadRequest {
        id: expected.report.id.clone(),
        expected_revision: expected.report.revision,
        preset: Some(documents::MonthPreset {
            month: "2026-11-01".into(),
            time_zone: "America/New_York".into(),
        }),
    };
    let result = read(&fixture.dash, request()).await.unwrap();
    assert_eq!(result.prepared.report.id, expected.report.id);
    assert_eq!(result.prepared.preset.unwrap().month, "2026-11-01");
    let mut wrong_id = request();
    wrong_id.id = "another-report".into();
    assert!(prepare(&fixture.dash, wrong_id).await.is_err());
    let mut wrong_revision = request();
    wrong_revision.expected_revision += 1;
    assert!(prepare(&fixture.dash, wrong_revision).await.is_err());
    let requests = fixture.server.requests.lock().unwrap();
    let definitions: Vec<_> = requests
        .iter()
        .filter(|(_, body)| body["operation"] == "document")
        .collect();
    assert_eq!(definitions.len(), 3);
    for (_, body) in definitions {
        assert_eq!(body["request"]["action"], "month");
        assert_eq!(body["request"]["preset"]["month"], "2026-11-01");
        assert_eq!(body["request"]["preset"]["time_zone"], "America/New_York");
    }
    assert_eq!(
        requests
            .iter()
            .filter(|(_, body)| body["operation"] == "document_read")
            .count(),
        1
    );
    assert!(!requests.iter().any(|(path, _)| path == "/chat/completions"));
}
