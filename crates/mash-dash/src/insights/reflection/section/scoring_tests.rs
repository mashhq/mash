//! Scoped scoring through a fake decision service, with no paid requests.
use super::{Fixture, Mode, Server, fixture, page};
use axum::{Json, http::StatusCode};
use mash_app::core::insights::{documents::ReportSectionKind, reflection};
use serde_json::{Value, json};
use std::io::Write;

pub(super) fn answer(
    server: &Server,
    path: &str,
    request: &Value,
) -> Option<(StatusCode, Json<Value>)> {
    let mut read = server.read.lock().unwrap();
    let mut data = read.clone().unwrap_or_else(|| page().data);
    let result = match path {
        "/v1/analytics/revision" => {
            json!({"source_revision":data.context.source_revision,"sources":[]})
        }
        "/decide" => {
            if matches!(server.mode, Mode::Fails) {
                return Some((StatusCode::PAYMENT_REQUIRED, Json(json!({}))));
            }
            json!({"model":"jev-latest","answers":{"person_pushes_back_on_agent":{"noul":0.9}},"usage":{"input_tokens":20,"output_tokens":3}})
        }
        _ if request["operation"] == "reflection_prompts" => {
            let reused = data
                .context
                .friction
                .as_ref()
                .is_some_and(|facts| facts.scorer == request["scorer"]);
            json!({"ok":true,"result":{"kind":"reflection_prompts_result","prompts":1,"reused":u8::from(reused),"dropped":0,
                "candidates": if reused {json!([])} else {json!([{"ref":{"source_id":"source-a","chat_id":"chat-a","message_id":"prompt-a"},"agent_said":"Done","person_wrote":"No, fix this","input":"input-a"}])}
            }})
        }
        _ if request["operation"] == "reflection" => {
            let pushback = &request["pushback"];
            data.context.friction = Some(serde_json::from_value(json!({
                "service":pushback["service"],"model":pushback["model"],"scorer":pushback["scorer"],"threshold":pushback["threshold"],
                "prompts_scored":1,"input_tokens":pushback["input_tokens"],"pushback":{"prompts":1,"chats":1},"sample":[]
            })).unwrap());
            data.context.friction_unmeasured = None;
            *read = Some(data.clone());
            json!({"ok":true,"result":{"kind":"reflection_result","context":data.context,"writeup":null,"writeup_state":"none"}})
        }
        _ => return None,
    };
    Some((StatusCode::OK, Json(result)))
}

fn configure(fixture: &Fixture) -> (crate::insights::documents::Page, String) {
    let path = fixture.dash.paths.config.as_ref().unwrap();
    std::fs::OpenOptions::new().append(true).open(path).unwrap().write_all(
        b"\n[decisions]\nservice='typesafe'\nmodel='jev-latest'\ntoken_env='MASH_TEST_API_TOKEN'\nmax_prompts_per_month=100\n"
    ).unwrap();
    let config = mash_app::config::load(Some(path)).unwrap();
    let endpoint = format!("{}/decide", config.shared.unwrap().api_url);
    let mut page = page();
    page.data.context.source_revision = "snapshot".into();
    page.data.context.friction = None;
    page.data.context.friction_unmeasured = Some(reflection::FrictionUnmeasured::NotScored);
    let scope = &mut page.prepared.report.definition.scope;
    scope.exporters = Some(vec!["hermes-engineer".into()]);
    scope.sources = Some(vec!["source-a".into()]);
    scope.exclude_subagents = false;
    *fixture.server.read.lock().unwrap() = Some(page.data.clone());
    (page, endpoint)
}

#[tokio::test]
async fn concurrent_sections_reuse_paid_scoring_and_keep_the_report_scope() {
    let fixture = fixture(Mode::Writes).await;
    let (page, endpoint) = configure(&fixture);
    let results = super::super::super::decisions::TEST_ENDPOINT
        .scope(endpoint, async {
            tokio::join!(
                Box::pin(super::super::write(
                    &fixture.dash,
                    &page,
                    ReportSectionKind::Summary
                )),
                Box::pin(super::super::write(
                    &fixture.dash,
                    &page,
                    ReportSectionKind::Summary
                )),
            )
        })
        .await;
    results.0.unwrap();
    results.1.unwrap();
    let requests = fixture.server.requests.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/decide")
            .count(),
        1
    );
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/chat/completions")
            .count(),
        2
    );
    for (path, request) in &*requests {
        if path == "/v1/analytics/source" {
            assert_eq!(request["nodes"], json!(["daikon"]));
            assert_eq!(request["selection"]["projects"], json!(["mash"]));
            assert_eq!(
                request["selection"]["exporters"],
                json!(["hermes-engineer"])
            );
            assert_eq!(request["selection"]["sources"], json!(["source-a"]));
            assert_eq!(request["selection"]["exclude_subagents"], false);
        }
        if matches!(
            request["operation"].as_str(),
            Some("reflection" | "reflection_prompts")
        ) {
            assert_eq!(
                request["scope"],
                serde_json::to_value(&page.prepared.report.definition.scope).unwrap()
            );
            assert_eq!(request["nodes"], json!(["daikon"]));
            assert_eq!(
                request["period"],
                serde_json::to_value(&page.prepared.period).unwrap()
            );
        }
        if path == "/chat/completions" {
            // The report's context, then the section asked for, which the
            // client sends as two parts of one user message.
            let user = &request["messages"][1]["content"];
            let context = user[0]["text"].as_str().unwrap_or_default();
            assert!(
                user[1]["text"]
                    .as_str()
                    .unwrap()
                    .starts_with("The requested section")
            );
            let context: Value = serde_json::from_str(context).unwrap();
            assert_eq!(context["friction"]["prompts_scored"], 1);
        }
    }
}

#[tokio::test]
async fn a_fresh_conversation_reuses_the_scored_opening() {
    let fixture = fixture(Mode::NeedsFreshConversation).await;
    let (page, endpoint) = configure(&fixture);
    let mut fresh = super::super::FreshConversation::default();
    super::super::super::decisions::TEST_ENDPOINT
        .scope(
            endpoint,
            super::super::write_bounded(
                &fixture.dash,
                &page,
                ReportSectionKind::Summary,
                8_000,
                0,
                Some(&mut fresh),
            ),
        )
        .await
        .unwrap();
    assert!(matches!(fresh, super::super::FreshConversation::Used));
    let requests = fixture.server.requests.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/decide")
            .count(),
        1
    );
    let calls: Vec<_> = requests
        .iter()
        .filter(|(path, _)| path == "/chat/completions")
        .collect();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[2].1["messages"], calls[0].1["messages"]);
}

#[tokio::test]
async fn refused_scoring_or_changed_evidence_never_starts_section_writing() {
    for changed in [false, true] {
        let fixture = fixture(Mode::Fails).await;
        let (page, endpoint) = configure(&fixture);
        if changed {
            fixture
                .server
                .read
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .memory_fingerprint = Some("changed".into());
        }
        let result = super::super::super::decisions::TEST_ENDPOINT
            .scope(
                endpoint,
                super::super::write(&fixture.dash, &page, ReportSectionKind::Summary),
            )
            .await;
        assert!(result.is_err());
        let requests = fixture.server.requests.lock().unwrap();
        assert!(!requests.iter().any(|(path, _)| path == "/chat/completions"));
        assert_eq!(
            requests
                .iter()
                .filter(|(path, _)| path == "/decide")
                .count(),
            usize::from(!changed)
        );
    }
}
