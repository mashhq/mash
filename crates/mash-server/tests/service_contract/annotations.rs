//! Annotation runs through the production server against disposable
//! PostgreSQL and Qdrant and a made-up model service: both passes over each
//! chat's chapters as the service finds them (`found_chapters`), a chat's
//! own failure that leaves the run going, a refusal that stops it, chats
//! sent a few at a time, cancellation with requests in flight, the monthly
//! limit with chats in flight held back, and a restart in the middle of a
//! run whose written chapter notes the next run keeps.
use super::*;
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Origin, SourceField, Timestamps},
    ingestion::Chat,
};
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};
use mash_protocol::shared::protocol::annotations::{
    ChatAnnotation, ChatRef, ChatRequest, Estimate, RunRequest, RunState, RunStatus, Selection,
    Start,
};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod approved;
pub(super) mod fake;
mod topics;

const HOUR: i64 = 3_600_000;

fn message(chat: &str, ordinal: i64, role: Role, text: &str, at: i64) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: format!("{chat}-{ordinal}"),
        ordinal,
        role,
        context: MessageContext::Linear,
        content: text.into(),
        dialogue_text: Some(text.into()),
        created_at: Some(at),
        attachments: Vec::new(),
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

/// A chat of fourteen turns in two chapters, a long pause apart; `marker`
/// is in its person's first line.
fn conversation(chat: &str, marker: &str) -> Vec<NormalizedMessage> {
    let mut clock = 1_800_000_000_000;
    let mut messages = Vec::new();
    for turn in 0..14 {
        clock += if turn == 7 { 5 * HOUR } else { 120_000 };
        let ordinal = i64::try_from(messages.len()).unwrap();
        let asked = if turn == 0 {
            format!("please repair the fixture parser {marker}")
        } else {
            format!("now look at part {turn} of the fixture parser")
        };
        messages.push(message(chat, ordinal, Role::User, &asked, clock));
        messages.push(message(
            chat,
            ordinal + 1,
            Role::Assistant,
            &format!("Part {turn} of the fixture parser is done."),
            clock + 60_000,
        ));
    }
    messages
}

async fn seed(service: &Service, chats: &[(&str, &str)]) {
    let mut sequence = 0;
    for (chat, marker) in chats {
        super::native::seed_chat(
            service,
            Provider::Codex,
            Chat {
                delivery: None,
                id: (*chat).into(),
                source_session: None,
                title: Some(format!("{chat} title")),
                project: Some("/work/fixture".into()),
                main_project: None,
                repository: None,
                created_at: None,
                updated_at: None,
                subagent: None,
                ssh_copy: false,
                started: mash_model::chat_start::ChatStart::default(),
                enrichment: Evidence {
                    version: 1,
                    title: Some(Origin::Unknown),
                    project: Some(Origin::SourceMetadata {
                        field: SourceField::Cwd,
                    }),
                    repository: None,
                    timestamps: Some(Timestamps {
                        created_at: None,
                        updated_at: None,
                    }),
                },
            },
            conversation(chat, marker),
            &mut sequence,
        )
        .await;
    }
}

fn table(base: &str, concurrency: u32, limit: Option<u64>) -> String {
    let limit = limit.map_or_else(String::new, |limit| {
        format!("monthly_token_limit={limit}\n")
    });
    format!(
        "\n[annotation]\nbase_url={base:?}\ntoken_env='MASH_TEST_ANNOTATION_KEY'\nmodel='fixture/model'\n\
         [annotation.groups.\"GROUP\"]\nconcurrency={concurrency}\n{limit}"
    )
}

fn selection(chats: &[(&str, &str)]) -> Selection {
    Selection {
        chats: Some(
            chats
                .iter()
                .map(|(chat, _)| ChatRef {
                    node_id: "first".into(),
                    chat_id: (*chat).into(),
                })
                .collect(),
        ),
        ..Selection::default()
    }
}

async fn start(service: &Service, chats: &[(&str, &str)]) -> (Estimate, RunStatus) {
    let selection = selection(chats);
    let estimate: Estimate = service
        .json("annotations/estimate", FIRST, &selection)
        .await;
    let started: RunStatus = service
        .json(
            "annotations/runs",
            FIRST,
            &Start {
                selection,
                token: estimate.token.clone(),
                requested_by: mash_protocol::shared::protocol::annotations::Requester::Person,
            },
        )
        .await;
    (estimate, started)
}

async fn status(service: &Service) -> RunStatus {
    service
        .json("annotations/runs/status", FIRST, &RunRequest::default())
        .await
}

async fn finished(service: &Service) -> RunStatus {
    let began = Instant::now();
    loop {
        let now = status(service).await;
        if now
            .run
            .as_ref()
            .is_some_and(|run| run.state != RunState::Running)
        {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_mins(15),
            "the run did not end"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn notes(service: &Service, chat: &str) -> ChatAnnotation {
    service
        .json(
            "annotations/chat",
            FIRST,
            &ChatRequest {
                node_id: "first".into(),
                chat_id: chat.into(),
            },
        )
        .await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_runs_both_passes_over_found_chapters_and_goes_on_past_a_chat_of_its_own() {
    let model = fake::fake(Duration::from_millis(50), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 2, None));
    let chats = [("one", ""), ("broken", "FAIL-LOCAL"), ("two", "")];
    seed(&service, &chats).await;
    let (estimate, _) = start(&service, &chats).await;
    assert_eq!((estimate.to_annotate, estimate.chapters), (3, 6));
    assert!(estimate.note_input_tokens > 0 && estimate.input_tokens > estimate.note_input_tokens);
    let run = finished(&service).await.run.unwrap();
    // The broken chat failed on its own; the run went on and finished.
    assert_eq!(run.state, RunState::Finished, "{:?}", run.message);
    assert_eq!((run.done, run.failed), (2, 1));
    assert_eq!(run.chapters_done, 4);
    let read = notes(&service, "one").await;
    let annotation = read.annotation.unwrap();
    assert_eq!(annotation.annotator_version, 7);
    let topics = annotation
        .facts
        .iter()
        .filter(|fact| fact.claim.facet() == "topic")
        .count();
    assert_eq!(topics, 2);
    assert!(annotation.facts.iter().all(|fact| !fact.sources.is_empty()));
    assert_eq!(read.chapters.len(), 2);
    // Titles and the summary come from the same pass, for the chat's chapters.
    let chapters: mash_protocol::shared::protocol::chapters::ChatChapters = service
        .json(
            "chapters",
            FIRST,
            &mash_protocol::shared::protocol::chapters::Chapters {
                node_id: "first".into(),
                chat_id: "one".into(),
            },
        )
        .await;
    assert_eq!(
        chapters.chapters[1].title.as_deref(),
        Some("Fixture work part 2")
    );
    assert!(chapters.summary.is_some());
    // The summary is cited sentence by sentence, on the chapters' notes.
    let read = notes(&service, "one").await;
    assert_eq!(read.summary.len(), 1);
    assert_eq!(read.summary[0].sources.len(), 2);
    assert!(read.summary[0].sources.iter().all(|source| {
        read.chapters
            .iter()
            .any(|note| source.starts_with(&format!("{}#", note.message_id)))
    }));
    assert_eq!(
        notes(&service, "broken").await.annotation.unwrap().state,
        mash_protocol::shared::protocol::annotations::State::Failed
    );
    // Again: everything kept is current, and only the failed chat is offered.
    let again: Estimate = service
        .json("annotations/estimate", FIRST, &selection(&chats))
        .await;
    assert_eq!(
        (again.current, again.failed_before, again.to_annotate),
        (2, 1, 0)
    );
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_stops_for_the_service_and_sends_at_most_its_concurrency() {
    // Missing credit stops the run.
    let model = fake::fake(Duration::from_millis(50), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 1, None));
    let chats = [("credit", "FAIL-CREDIT"), ("later", "")];
    seed(&service, &chats).await;
    start(&service, &chats).await;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    assert!(run.message.unwrap().contains("credits"));
    assert_eq!(
        model.counts.requests.load(Ordering::SeqCst),
        1,
        "nothing is retried or sent after"
    );
    service.cleanup().await;

    // A refused key stops it too; chats are sent two at a time, never more.
    let model = fake::fake(Duration::from_millis(400), Some(8), 1_000).await;
    let service = Service::with_table(&table(&model.base, 2, None));
    let chats: Vec<(String, &str)> = (0..8).map(|n| (format!("chat{n}"), "")).collect();
    let chats: Vec<(&str, &str)> = chats
        .iter()
        .map(|(chat, marker)| (chat.as_str(), *marker))
        .collect();
    seed(&service, &chats).await;
    start(&service, &chats).await;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(model.counts.most.load(Ordering::SeqCst), 2);
    assert_eq!(run.state, RunState::Stopped);
    assert!(run.message.unwrap().contains("refused the key"));
    assert!(run.done >= 2 && run.done < 8, "{}", run.done);
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_cancels_with_requests_in_flight_and_holds_back_the_monthly_limit() {
    let model = fake::fake(Duration::from_millis(800), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 2, None));
    let names: Vec<String> = (0..6).map(|n| format!("cancel{n}")).collect();
    let chats: Vec<(&str, &str)> = names.iter().map(|chat| (chat.as_str(), "")).collect();
    seed(&service, &chats).await;
    let (_, started) = start(&service, &chats).await;
    let id = started.run.unwrap().id;
    while model.counts.in_flight.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _: RunStatus = service
        .json(
            "annotations/runs/cancel",
            FIRST,
            &mash_protocol::shared::protocol::annotations::Cancel { id },
        )
        .await;
    let sent = model.counts.requests.load(Ordering::SeqCst);
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Cancelled);
    // The requests in flight finished; no chat was admitted after.
    assert!(model.counts.requests.load(Ordering::SeqCst) <= sent + 2 * 2);
    assert!(run.done < 6);
    service.cleanup().await;

    // Under a limit the estimate fits, a model service that spends far
    // more than estimated stops the run once the month's spend reaches it:
    // no request is sent after, though chats were admitted together.
    let model = fake::fake(Duration::from_millis(100), None, 50_000).await;
    let probe = Service::with_table(&table(&model.base, 4, None));
    let chats = [("a", ""), ("b", ""), ("c", "")];
    seed(&probe, &chats).await;
    let estimate: Estimate = probe
        .json("annotations/estimate", FIRST, &selection(&chats))
        .await;
    probe.cleanup().await;
    drop(probe);
    let limit = estimate.input_tokens + estimate.output_tokens;
    let service = Service::with_table(&table(&model.base, 4, Some(limit)));
    seed(&service, &chats).await;
    start(&service, &chats).await;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Stopped, "{run:?} under {limit}");
    assert!(run.message.unwrap().contains("monthly token limit"));
    assert!(run.done < 3);
    let sent = model.counts.requests.load(Ordering::SeqCst);
    assert!(sent <= 4 + 3, "{sent}");
    // Over the limit as a whole, the next start is refused before anything is sent.
    let selection = selection(&chats);
    let estimate: Estimate = service
        .json("annotations/estimate", FIRST, &selection)
        .await;
    let refused = service
        .post(
            "annotations/runs",
            FIRST,
            &Start {
                selection,
                token: estimate.token,
                requested_by: mash_protocol::shared::protocol::annotations::Requester::Person,
            },
        )
        .await;
    assert_eq!(refused.status(), reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_annotation_restart_interrupts_a_run_and_the_next_keeps_its_notes() {
    let model = fake::fake(Duration::from_millis(600), None, 1_000).await;
    let mut service = Service::with_table(&table(&model.base, 1, None));
    let chats = [("first", ""), ("second", ""), ("third", "")];
    seed(&service, &chats).await;
    start(&service, &chats).await;
    // Once a chapter note was kept, the server is killed.
    while model.counts.chapters.load(Ordering::SeqCst) < 2 {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    service.restart();
    let run = status(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Interrupted);
    let estimate: Estimate = service
        .json("annotations/estimate", FIRST, &selection(&chats))
        .await;
    assert!(estimate.chapters_kept >= 1, "{estimate:?}");
    assert!(estimate.chapters < 6);
    start(&service, &chats).await;
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Finished);
    assert_eq!(run.done + estimate.current, 3);
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement: 200 chats against a model service that answers after 5 s"]
async fn http_annotation_measures_a_real_sized_run() {
    // It takes about thirteen minutes, so it runs only when asked for by
    // name, never in a run of every ignored test such as CI's.
    if std::env::var_os("MASH_MEASURE_ANNOTATION").is_none() {
        eprintln!("set MASH_MEASURE_ANNOTATION=1 to measure a 200-chat annotation run");
        return;
    }
    let model = fake::fake(Duration::from_secs(5), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 4, None));
    let names: Vec<String> = (0..200).map(|n| format!("measured{n}")).collect();
    let chats: Vec<(&str, &str)> = names.iter().map(|chat| (chat.as_str(), "")).collect();
    seed(&service, &chats).await;
    let began = Instant::now();
    start(&service, &chats).await;
    let run = finished(&service).await.run.unwrap();
    eprintln!(
        "annotated {} chats ({} chapters, {} requests) in {:.0} s at concurrency 4",
        run.done,
        run.chapters_done,
        model.counts.requests.load(Ordering::SeqCst),
        began.elapsed().as_secs_f64()
    );
    assert_eq!(run.done, 200);
    service.cleanup().await;
}
