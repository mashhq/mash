use mash_model::{
    role::Role,
    tools::{Activity, Execution, ExecutionStatus, ToolResult},
};
use mash_protocol::analytics::{
    ResultSet, Scalar,
    project_tools::{Comparison, Failures, FollowThrough, Period, Project, Request},
};
use std::{fs::OpenOptions, path::Path};

const START: i64 = 1_700_000_000_000;
const DAY: i64 = 86_400_000;
const CHATS: i64 = 96;
const ROUNDS: i64 = 32;

#[tokio::test]
#[ignore = "explicit project-tool latency measurement with a disposable history database"]
async fn project_tools_volume() {
    mash_search::observability::initialize();
    let dir = tempfile::tempdir().unwrap();
    let service = crate::test_support::Service::start_analytics_with_assistant(
        dir.path(),
        "http://127.0.0.1:9/v1",
    )
    .await;
    seed(&service).await;
    let period = |after, before| Period {
        after_ms: START + after * DAY,
        before_ms: START + before * DAY,
    };
    let scope = || Project {
        project: Some("fixture-0".into()),
        nodes: None,
        period: Some(period(0, 4)),
    };
    let requests = [
        ("brief", Request::Brief(scope())),
        (
            "follow_through",
            Request::FollowThrough(FollowThrough {
                scope: scope(),
                subject: "port 8080".into(),
            }),
        ),
        (
            "failures",
            Request::Failures(Failures {
                scope: scope(),
                tool: None,
            }),
        ),
        (
            "compare_periods",
            Request::Comparison(Comparison {
                project: None,
                nodes: None,
                baseline: period(0, 2),
                current: period(2, 4),
            }),
        ),
    ];
    let client = crate::test_support::client();
    let token = std::env::var("MASH_TEST_API_TOKEN").unwrap();
    let queries =
        requests.map(|(name, request)| (name, request.plan(START + 4 * DAY).unwrap().query));
    for (name, query) in &queries {
        let mut times = Vec::new();
        for _ in 0..7 {
            let started = std::time::Instant::now();
            let response = client
                .post(format!("{}/v1/analytics/query", service.url))
                .bearer_auth(&token)
                .header("x-mash-group", &service.identity.group_id)
                .header("x-mash-node", &service.identity.node_id)
                .json(query)
                .send()
                .await
                .unwrap();
            let status = response.status();
            let body = response.bytes().await.unwrap();
            assert!(
                status.is_success(),
                "{name}: {status}: {}",
                String::from_utf8_lossy(&body)
            );
            let result: ResultSet = serde_json::from_slice(&body).unwrap();
            times.push(started.elapsed().as_millis());
            check_report(name, &result);
        }
        let cold = times[0];
        times[1..].sort_unstable();
        println!(
            "project_tool_volume tool={name} chats={CHATS} messages={} first_ms={cold} warmed_ms={:?}",
            CHATS * ROUNDS * 4,
            &times[1..]
        );
    }
    if let Some(directory) =
        std::env::var_os("MASH_PROJECT_REPORT_PLANS").filter(|directory| !directory.is_empty())
    {
        let directory = Path::new(&directory);
        std::fs::create_dir_all(directory).unwrap();
        for (name, query) in &queries {
            let plan = service
                .store
                .history()
                .explain_for_test(&service.identity, query)
                .await
                .unwrap();
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join(format!("{name}.json")))
                .unwrap();
            serde_json::to_writer_pretty(file, &plan).unwrap();
        }
    }
}

async fn seed(service: &crate::test_support::Service) {
    for index in 0..CHATS {
        service.seed_history(&chat(index)).await;
    }
    for index in [0, 4] {
        let saved = service.store.history().mutate_record(&service.identity, &serde_json::from_value(serde_json::json!({
            "operation_id":format!("volume-decision-{index}"),
            "change":{"action":"create","scope":{"kind":"chat","id":format!("volume-{index:04}")},
                "body":{"statement":"Use port 8080.","rationale":"It matches the fixture router.",
                    "review":"established","details":{"kind":"decision","state":"accepted","decided_by":"user"},"recorded_by":"test"},
                "evidence":[{"message_id":format!("{index}-0-0"),"quote":"The fixture uses port 8080.","purpose":"endorsement"}]}
        })).unwrap()).await.unwrap();
        if index == 0 {
            service.store.history().mutate_record(&service.identity, &serde_json::from_value(serde_json::json!({
                "operation_id":"volume-replacement",
                "change":{"action":"supersede","expected":{"id":saved.record_id,"revision":saved.revision},
                    "body":{"statement":"Use port 9090.","review":"established",
                        "details":{"kind":"decision","state":"accepted","decided_by":"user"},"recorded_by":"test"},
                    "evidence":[{"message_id":"0-1-0","quote":"Switch the fixture to port 9090.","purpose":"endorsement"}]}
            })).unwrap()).await.unwrap();
        }
    }
}

fn check_report(name: &str, result: &ResultSet) {
    assert!(!result.rows.is_empty(), "{name}");
    assert!(!result.truncated, "{name}");
    let column = |name| {
        result
            .columns
            .iter()
            .position(|column| column.name == name)
            .unwrap()
    };
    if name == "brief" {
        let kind = column("kind");
        let coverage = result
            .rows
            .iter()
            .find(|row| row[kind] == Scalar::Text("coverage".into()))
            .unwrap();
        assert_eq!(coverage[column("chats")], Scalar::Integer(CHATS / 4));
        for row in &result.rows {
            if let Scalar::Text(chat_id) = &row[column("chat_id")] {
                let index: i64 = chat_id.strip_prefix("volume-").unwrap().parse().unwrap();
                assert_eq!(index % 4, 0, "project brief included {chat_id}");
            }
        }
    }
    if name == "follow_through" {
        assert!(
            result
                .rows
                .iter()
                .flatten()
                .any(|cell| cell == &Scalar::Text("recorded_supersession".into()))
        );
    }
    if name == "compare_periods" {
        let messages = column("messages");
        let failures = column("recorded_failures");
        let scope = column("scope");
        assert_eq!(result.rows.len(), 10);
        let overall: Vec<_> = result
            .rows
            .iter()
            .filter(|row| row[scope] == Scalar::Text("overall".into()))
            .collect();
        assert_eq!(overall.len(), 2);
        for row in overall {
            assert_eq!(row[messages], Scalar::Integer(CHATS * ROUNDS * 2));
            assert_eq!(row[failures], Scalar::Integer(CHATS * 11 / 2));
        }
    }
    if name == "failures" {
        assert_eq!(result.rows.len(), 1);
        let row = &result.rows[0];
        assert_eq!(row[column("failures")], Scalar::Integer(CHATS / 4 * 11));
        assert_eq!(row[column("chats")], Scalar::Integer(CHATS / 4));
        assert_eq!(
            row[column("chats_with_later_success")],
            Scalar::Integer(CHATS / 4)
        );
        assert!(matches!(row[column("later_success_id")], Scalar::Text(_)));
    }
}

fn chat(index: i64) -> mash_ingest::Chat {
    let mut chat = super::super::chat();
    chat.id = format!("volume-{index:04}");
    chat.source = mash_ingest::SourceIdentity::file(chat.id.clone());
    chat.project = Some(format!("/work/fixture-{}", index % 4));
    chat.repository = Some(format!("https://github.com/example/fixture-{}", index % 4));
    let first = START + (index / 4) % 4 * DAY + index * 1000;
    let mut messages = Vec::new();
    for round in 0..ROUNDS {
        for (part, template) in chat.messages.inline().iter().enumerate() {
            let mut message = template.clone();
            let key = format!("{index}-{round}");
            message.id = format!("{key}-{part}");
            message.ordinal = i64::try_from(messages.len()).unwrap();
            message.created_at = Some(first + message.ordinal * 100);
            if message.role == Role::Assistant && part == 1 {
                message.tools = Activity::call(Some("fixture_tool"), Some(&key), None);
            }
            if index == 0 && round == 1 && part == 0 {
                message.content = "Switch the fixture to port 9090.".into();
            }
            if message.role == Role::Tool {
                let failed = round % 3 == 0;
                message.tools.tool_results = vec![ToolResult {
                    execution: Some(Execution {
                        status: Some(if failed {
                            ExecutionStatus::Failed
                        } else {
                            ExecutionStatus::Completed
                        }),
                        ..Execution::default()
                    }),
                    call_id: Some(key),
                    is_error: Some(failed),
                }];
            }
            messages.push(message);
        }
    }
    chat.created_at = Some(first);
    chat.updated_at = messages.last().and_then(|message| message.created_at);
    chat.messages = messages.into();
    chat
}
