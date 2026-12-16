//! Background annotation through the production server against disposable
//! PostgreSQL and Qdrant and a made-up model service: nothing is sent
//! before the person approves the version, only quiet chats are annotated
//! and each once, exclusions are never sent, a rate limit pauses it with
//! the reason, the daily limit stops it, its dollar limit holds with every
//! request's worst case held before it is sent, a pause and a forget win, a
//! service stopped in the middle never sends those chats again, and a new
//! model waits for a new approval.
use super::annotations::fake;
use super::*;
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Origin, SourceField, Timestamps},
    ingestion::Chat,
};
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};
use mash_protocol::shared::protocol::annotations::background::{
    Change, Estimate, Exclusion, ExclusionKind, PausedBy, Request, State, Status,
};
use mash_protocol::shared::protocol::annotations::{ChatAnnotation, ChatRequest};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const MINUTE: i64 = 60_000;

/// The last upload number each service's group took, so seeds made one
/// after another continue it.
static SEQUENCE: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> =
    std::sync::Mutex::new(None);

fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// A chat of eight turns that ended `ago` milliseconds ago, in two
/// chapters a long pause apart; `marker` is in its person's first line.
fn conversation(chat: &str, marker: &str, ago: i64) -> Vec<NormalizedMessage> {
    let mut clock = now() - ago - 8 * 3 * MINUTE - 5 * 60 * MINUTE;
    let mut messages = Vec::new();
    for turn in 0..8 {
        clock += if turn == 4 {
            5 * 60 * MINUTE
        } else {
            2 * MINUTE
        };
        let ordinal = i64::try_from(messages.len()).unwrap();
        let asked = if turn == 0 {
            format!("please repair the fixture parser {marker}")
        } else {
            format!("now look at part {turn} of the fixture parser")
        };
        for (offset, role, text) in [
            (0, Role::User, asked),
            (
                1,
                Role::Assistant,
                format!("Part {turn} of the fixture parser is done."),
            ),
        ] {
            messages.push(NormalizedMessage {
                source: None,
                id: format!("{chat}-{}", ordinal + offset),
                ordinal: ordinal + offset,
                role,
                context: MessageContext::Linear,
                content: text.clone(),
                dialogue_text: Some(text),
                created_at: Some(clock + offset * MINUTE),
                attachments: Vec::new(),
                tools: Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            });
        }
    }
    messages
}

/// Seed chats: (id, provider, marker, how long ago it ended). Uploads are
/// numbered on from the last a test sent to the same service.
async fn seed(service: &Service, chats: &[(&str, Provider, &str, i64)]) {
    let group = service.group().to_owned();
    let mut sequence = SEQUENCE
        .lock()
        .unwrap()
        .get_or_insert_default()
        .get(&group)
        .copied()
        .unwrap_or(0);
    for (chat, provider, marker, ago) in chats {
        super::native::seed_chat(
            service,
            *provider,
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
            conversation(chat, marker, *ago),
            &mut sequence,
        )
        .await;
    }
    SEQUENCE
        .lock()
        .unwrap()
        .get_or_insert_default()
        .insert(group, sequence);
}

fn table(base: &str, concurrency: u32, daily: u64) -> String {
    format!(
        "\n[annotation]\nbase_url={base:?}\ntoken_env='MASH_TEST_ANNOTATION_KEY'\nmodel='fixture/model'\n\
         [annotation.groups.\"GROUP\"]\nconcurrency={concurrency}\n\
         [annotation.groups.\"GROUP\".background]\ndaily_token_limit={daily}\nmonthly_token_limit=100000000\nidle_minutes=30\n"
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_background_annotation_counts_charged_dollars_and_stops_at_its_dollar_limit() {
    let model = fake::fake(Duration::from_millis(30), None, 1_000).await;
    let limit = fake::CHARGED * 1.5;
    let service = Service::with_table(&format!(
        "{}daily_cost_limit_usd={limit}\n",
        table(&model.base, 1, 10_000_000)
    ));
    seed(
        &service,
        &[
            ("one", Provider::Codex, "", 3 * 60 * MINUTE),
            ("two", Provider::Codex, "", 4 * 60 * MINUTE),
        ],
    )
    .await;
    approve(&service).await;
    let limited = until(&service, |now| now.state == State::Limited).await;
    let today = limited.today.unwrap();
    // What the service said it charged, not an estimate from listed prices.
    assert!(!today.cost_estimated);
    let charged = today.cost_usd.unwrap();
    let sent = model.counts.requests.load(Ordering::SeqCst);
    assert!(
        (charged - fake::CHARGED * f64::from(sent)).abs() < 1e-9,
        "{charged} for {sent}"
    );
    assert_eq!(sent, 2, "the second request passed the dollar limit");
    let run = limited.run.unwrap();
    assert_eq!(run.requests, 2);
    assert_eq!(run.reasoning_tokens, 240);
    assert!(!run.cost_estimated);
    assert_eq!(run.charged_cost_usd, run.cost_usd);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    service.cleanup().await;
}

/// With listed prices, each request's worst case is held in dollars before
/// it is sent: replies that take their whole allowance never carry the
/// day's spend past its dollar limit.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_background_annotation_never_passes_its_dollar_limit_with_long_replies() {
    let prices = fake::Prices {
        prompt: 0.000_001,
        completion: 0.000_01,
    };
    let model = fake::priced(Duration::from_millis(30), 300, prices).await;
    // About three requests' worth: each charges about $0.035.
    let limit = 0.1;
    let service = Service::with_table(&format!(
        "{}daily_cost_limit_usd={limit}\n",
        table(&model.base, 2, 10_000_000)
    ));
    seed(
        &service,
        &[
            ("one", Provider::Codex, "", 3 * 60 * MINUTE),
            ("two", Provider::Codex, "", 4 * 60 * MINUTE),
            ("three", Provider::Codex, "", 5 * 60 * MINUTE),
        ],
    )
    .await;
    approve(&service).await;
    let limited = until(&service, |now| now.state == State::Limited).await;
    let today = limited.today.unwrap();
    assert!(!today.cost_estimated);
    let charged = today.cost_usd.unwrap();
    assert!(charged <= limit, "{charged} against {limit}");
    assert!(charged > 0.0);
    let sent = model.counts.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    service.cleanup().await;
}

async fn status(service: &Service) -> Status {
    service
        .json("annotations/background", FIRST, &Request::default())
        .await
}

async fn change(service: &Service, change: &Change) -> Status {
    service
        .json("annotations/background/change", FIRST, change)
        .await
}

async fn approve(service: &Service) -> Estimate {
    let estimate: Estimate = service
        .json(
            "annotations/background/estimate",
            FIRST,
            &Request::default(),
        )
        .await;
    change(
        service,
        &Change::Approve {
            token: estimate.token.clone(),
        },
    )
    .await;
    estimate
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

/// Wait until `done` holds of the status, for at most two minutes.
async fn until(service: &Service, done: impl Fn(&Status) -> bool) -> Status {
    let began = Instant::now();
    loop {
        let now = status(service).await;
        if done(&now) {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_mins(2),
            "background annotation did not get there: {now:?}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn chat(value: &str) -> Exclusion {
    Exclusion {
        kind: ExclusionKind::Chat,
        node_id: "first".into(),
        value: value.into(),
        label: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_background_annotation_waits_for_approval_and_annotates_quiet_chats_once() {
    let model = fake::fake(Duration::from_millis(30), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 2, 10_000_000));
    seed(
        &service,
        &[
            ("quiet", Provider::Codex, "", 3 * 60 * MINUTE),
            ("busy", Provider::Codex, "", MINUTE),
            ("private", Provider::Codex, "", 3 * 60 * MINUTE),
            ("claude", Provider::ClaudeCode, "", 3 * 60 * MINUTE),
        ],
    )
    .await;
    // Opted in, it sends nothing until the person approves its estimate.
    let first = status(&service).await;
    assert_eq!(first.state, State::Unapproved);
    assert_eq!((first.ready, first.active), (3, 1));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), 0);
    // Left out by chat and by agent, they are never sent.
    change(
        &service,
        &Change::Exclude {
            exclusion: chat("private"),
        },
    )
    .await;
    let left = change(
        &service,
        &Change::Exclude {
            exclusion: Exclusion {
                kind: ExclusionKind::Agent,
                node_id: String::new(),
                value: "claude-code".into(),
                label: None,
            },
        },
    )
    .await;
    assert_eq!(left.exclusions.len(), 2);
    assert_eq!(left.ready, 1);
    // A stale token is refused; the estimate's is taken.
    let refused = service
        .post(
            "annotations/background/change",
            FIRST,
            &Change::Approve {
                token: "stale".into(),
            },
        )
        .await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    let estimate = approve(&service).await;
    assert_eq!(estimate.chats, 2);
    assert!(estimate.input_tokens > 0 && estimate.days >= 1);
    // The quiet chat is annotated; the busy one waits to go quiet.
    let settled = until(&service, |now| now.state == State::Waiting).await;
    assert_eq!((settled.ready, settled.active), (0, 1));
    assert!(settled.today.as_ref().unwrap().input_tokens > 0);
    let run = settled.run.unwrap();
    assert!(run.background);
    assert_eq!(run.done, 1);
    assert_eq!(
        notes(&service, "quiet").await.annotation.unwrap().state,
        mash_protocol::shared::protocol::annotations::State::Current
    );
    for left_out in ["busy", "private", "claude"] {
        assert!(
            notes(&service, left_out).await.annotation.is_none(),
            "{left_out}"
        );
    }
    // Annotated once: nothing more is sent while nothing changes.
    let sent = model.counts.requests.load(Ordering::SeqCst);
    assert_eq!(
        model.counts.chats.load(Ordering::SeqCst),
        1,
        "one chat's pass"
    );
    assert_eq!(
        sent,
        model.counts.chapters.load(Ordering::SeqCst) + 1,
        "its chapters' notes and the chat"
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    // Taken back, the chat is annotated like any other.
    change(
        &service,
        &Change::Include {
            exclusion: chat("private"),
        },
    )
    .await;
    // Once it is neither ready nor being sent, and the work is idle.
    until(&service, |now| {
        now.exclusions.len() == 1
            && now.ready == 0
            && now.sending.is_empty()
            && now.state == State::Waiting
    })
    .await;
    assert!(notes(&service, "private").await.annotation.is_some());
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_background_annotation_pauses_for_a_rate_limit_and_stops_at_its_daily_limit() {
    // A rate limit pauses it with the reason, after one request.
    let model = fake::fake(Duration::from_millis(30), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 1, 10_000_000));
    seed(
        &service,
        &[
            ("limited", Provider::Codex, "FAIL-LIMIT", 3 * 60 * MINUTE),
            ("after", Provider::Codex, "", 4 * 60 * MINUTE),
        ],
    )
    .await;
    approve(&service).await;
    let paused = until(&service, |now| now.state == State::Paused).await;
    let pause = paused.paused.unwrap();
    assert_eq!(pause.by, PausedBy::Service);
    assert!(pause.reason.is_some());
    // The limited chat's one request was its last; the other was noted
    // before it, as runs send chats in order of their IDs.
    let sent = model.counts.requests.load(Ordering::SeqCst);
    assert_eq!(model.counts.chats.load(Ordering::SeqCst), 1);
    assert!(notes(&service, "limited").await.annotation.is_none());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        model.counts.requests.load(Ordering::SeqCst),
        sent,
        "a paused worker sends nothing, and the refused request is not retried"
    );
    service.cleanup().await;

    // The day's limit: a service that spends far more than estimated stops
    // it after the first chat, until the next day.
    let model = fake::fake(Duration::from_millis(30), None, 50_000).await;
    let probe = Service::with_table(&table(&model.base, 1, 10_000_000));
    let chats = [
        ("one", Provider::Codex, "", 3 * 60 * MINUTE),
        ("two", Provider::Codex, "", 4 * 60 * MINUTE),
        ("three", Provider::Codex, "", 5 * 60 * MINUTE),
    ];
    seed(&probe, &chats).await;
    let estimate: Estimate = probe
        .json(
            "annotations/background/estimate",
            FIRST,
            &Request::default(),
        )
        .await;
    probe.cleanup().await;
    drop(probe);
    let each = (estimate.input_tokens + estimate.output_tokens) / 3;
    let service = Service::with_table(&table(&model.base, 1, (each * 3 / 2).max(1_000)));
    seed(&service, &chats).await;
    approve(&service).await;
    let limited = until(&service, |now| now.state == State::Limited).await;
    assert!(limited.resumes_at.unwrap() > now());
    let today = limited.today.unwrap();
    assert!(today.used() >= today.limit);
    // The first chat's first request passed the day's limit, so nothing
    // more was admitted, not even that chat's own next pass: its chapter
    // note is kept for the next day.
    assert_eq!(limited.ready, 3);
    let sent = model.counts.requests.load(Ordering::SeqCst);
    assert_eq!(sent, 1, "one request, then the limit");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_background_annotation_yields_to_pause_forget_restart_and_a_new_model() {
    let model = fake::fake(Duration::from_millis(700), None, 1_000).await;
    let mut service = Service::with_table(&table(&model.base, 1, 10_000_000));
    let names: Vec<String> = (0..6).map(|n| format!("slow{n}")).collect();
    let chats: Vec<(&str, Provider, &str, i64)> = names
        .iter()
        .enumerate()
        .map(|(n, chat)| {
            (
                chat.as_str(),
                Provider::Codex,
                "",
                (3 + i64::try_from(n).unwrap()) * 60 * MINUTE,
            )
        })
        .collect();
    seed(&service, &chats).await;
    approve(&service).await;
    // Forgotten while its requests are in flight: nothing of it is kept.
    let sending = until(&service, |now| !now.sending.is_empty()).await;
    let forgotten = sending.sending[0].chat_id.clone();
    let result: protocol::ForgetResult = service
        .json(
            "forget",
            FIRST,
            &protocol::Forget {
                id: forgotten.clone(),
                node_id: None,
            },
        )
        .await;
    assert!(result.forgotten);
    // Paused: the chat in flight finishes, nothing more is admitted.
    let paused = change(&service, &Change::Pause {}).await;
    assert_eq!(paused.state, State::Paused);
    until(&service, |now| now.sending.is_empty()).await;
    let sent = model.counts.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    let forgotten_notes = service
        .post(
            "annotations/chat",
            FIRST,
            &ChatRequest {
                node_id: "first".into(),
                chat_id: forgotten.clone(),
            },
        )
        .await;
    if forgotten_notes.status().is_success() {
        let read: ChatAnnotation = forgotten_notes.json().await.unwrap();
        assert!(read.annotation.is_none() && read.chapters.is_empty());
    }
    // Resumed, then the service is killed with a chat being sent: that chat
    // is recorded as failed when it starts again and never sent again.
    change(&service, &Change::Resume {}).await;
    let caught = until(&service, |now| !now.sending.is_empty()).await;
    let interrupted = caught.sending[0].chat_id.clone();
    while model.counts.in_flight.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    service.restart();
    let settled = until(&service, |now| {
        now.state == State::Waiting && now.sending.is_empty()
    })
    .await;
    assert_eq!(settled.ready, 0);
    let read = notes(&service, &interrupted).await.annotation.unwrap();
    assert_eq!(
        read.state,
        mash_protocol::shared::protocol::annotations::State::Failed
    );
    assert!(read.reason.unwrap().contains("not sent again"));
    // A new model is a new version: nothing is sent until it is approved.
    let path = service.configuration_path();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("fixture/model", "fixture/other")).unwrap();
    service.restart();
    seed(&service, &[("later", Provider::Codex, "", 3 * 60 * MINUTE)]).await;
    let waiting = status(&service).await;
    assert_eq!(waiting.state, State::Unapproved);
    assert_eq!(
        waiting.approved.unwrap().model,
        "fixture/model",
        "the earlier approval is kept, and is not this version's"
    );
    let sent = model.counts.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(model.counts.requests.load(Ordering::SeqCst), sent);
    service.cleanup().await;
}

/// Seed `count` new chats one at a time and answer each upload's time.
async fn uploads(service: &Service, prefix: &str, count: usize) -> Vec<Duration> {
    let mut times = Vec::with_capacity(count);
    for n in 0..count {
        let id = format!("{prefix}{n}");
        let began = Instant::now();
        seed(service, &[(id.as_str(), Provider::Codex, "", MINUTE)]).await;
        times.push(began.elapsed());
    }
    times.sort();
    times
}

fn summary(times: &[Duration]) -> String {
    format!(
        "median {:.0} ms, slowest {:.0} ms",
        times[times.len() / 2].as_secs_f64() * 1000.0,
        times[times.len() - 1].as_secs_f64() * 1000.0
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement: ingestion while background annotation sends 60 chats"]
async fn http_background_annotation_measures_its_load_on_ingestion() {
    if std::env::var_os("MASH_MEASURE_BACKGROUND").is_none() {
        eprintln!(
            "set MASH_MEASURE_BACKGROUND=1 to measure ingestion beside background annotation"
        );
        return;
    }
    let model = fake::fake(Duration::from_millis(300), None, 1_000).await;
    let service = Service::with_table(&table(&model.base, 4, 100_000_000));
    let names: Vec<String> = (0..60).map(|n| format!("measured{n}")).collect();
    let chats: Vec<(&str, Provider, &str, i64)> = names
        .iter()
        .map(|chat| (chat.as_str(), Provider::Codex, "", 3 * 60 * MINUTE))
        .collect();
    seed(&service, &chats).await;
    let alone = uploads(&service, "alone", 30).await;
    approve(&service).await;
    until(&service, |now| now.sending.len() >= 2).await;
    let beside = uploads(&service, "beside", 30).await;
    let busy = model.counts.in_flight.load(Ordering::SeqCst);
    let began = Instant::now();
    let done = until(&service, |now| now.state == State::Waiting).await;
    eprintln!(
        "uploads alone: {}; beside background annotation ({busy} requests in flight): {}; the rest of the 60 chats took {:.0} s more ({} requests)",
        summary(&alone),
        summary(&beside),
        began.elapsed().as_secs_f64(),
        model.counts.requests.load(Ordering::SeqCst)
    );
    assert_eq!(done.ready, 0);
    service.cleanup().await;
}
