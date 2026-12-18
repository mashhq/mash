use super::{Allowance, FreshConversation, Turn, write};
use crate::Message;
use mash_model::AppError;
use std::{collections::VecDeque, sync::Mutex};

struct Script {
    replies: Mutex<VecDeque<&'static str>>,
    sent: Mutex<Vec<(usize, u32, bool)>>,
    first_save: &'static str,
}

async fn run(
    replies: &[&'static str],
    first_save: &'static str,
    fresh: Option<&mut FreshConversation>,
) -> (AppError, Vec<(usize, u32, bool)>) {
    let script = Script {
        replies: replies.iter().copied().collect::<VecDeque<_>>().into(),
        sent: Mutex::default(),
        first_save,
    };
    let opening = vec![
        Message::text("system", "Write a report.".into()),
        Message::text("user", "Report data.".into()),
        Message::text("user", "Write the summary.".into()),
    ];
    let result = write(
        &script,
        opening,
        Allowance {
            tokens: 24_000,
            lookups: 0,
            fresh,
        },
        |script, messages, tokens, look| {
            Box::pin(async move {
                script
                    .sent
                    .lock()
                    .unwrap()
                    .push((messages.len(), tokens, look));
                let reply = script
                    .replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("the writer used more replies than the scenario permits");
                if reply == "transport failed" {
                    return Err(AppError::configuration("fixture transport failure"));
                }
                Ok(Turn {
                    text: Some(reply.into()),
                    calls: Vec::new(),
                })
            })
        },
        |_, _| Box::pin(async { panic!("no lookups are allowed") }),
        |script, text| {
            Box::pin(async move {
                let reason = match text {
                    "first" => script.first_save,
                    "finished" => "fixture reached the final save",
                    _ => "Section draft: invalid correction",
                };
                Err(AppError::usage(reason))
            })
        },
    )
    .await
    .unwrap_err();
    (result, script.sent.into_inner().unwrap())
}

#[tokio::test]
async fn only_an_automatic_non_draft_correction_restarts_within_the_original_allowance() {
    let mut fresh = FreshConversation::default();
    let (result, sent) = run(
        &["first", "no draft", "finished"],
        "Section draft: invalid opening reply",
        Some(&mut fresh),
    )
    .await;
    assert_eq!(result.error.message, "fixture reached the final save");
    assert_eq!(
        sent,
        [(3, 12_000, false), (5, 6_000, false), (3, 6_000, false)]
    );
    assert!(matches!(fresh, FreshConversation::Used));
}

#[tokio::test]
async fn manual_shaped_evidence_and_transport_failures_do_not_start_a_fresh_conversation() {
    let mut fresh = FreshConversation::default();
    let (_, manual) = run(
        &["first", "no draft"],
        "Section draft: invalid opening reply",
        None,
    )
    .await;
    assert_eq!(manual.len(), 2);
    for (correction, initial) in [
        (
            r#"{"kind":"summary"}"#,
            "Section draft: invalid opening reply",
        ),
        ("no draft", "invalid_writeup: missing evidence"),
    ] {
        let (_, sent) = run(&["first", correction], initial, Some(&mut fresh)).await;
        assert_eq!(sent.len(), 2);
        assert!(matches!(fresh, FreshConversation::Available));
    }
    let (result, sent) = run(&["transport failed"], "", Some(&mut fresh)).await;
    assert_eq!(result.error.message, "fixture transport failure");
    assert_eq!(sent.len(), 1);
    assert!(matches!(fresh, FreshConversation::Available));
}
