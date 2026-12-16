//! Four HTTP readers observe whole committed states while ordinary writes run.
//!
//! `SourceIngestion`, `IngestionForgetting`, `Records` and `AnalyticsAuthorization`
//! already describe these transaction and snapshot boundaries. This regression
//! changes no protocol semantics. Client request intervals establish overlap,
//! while PostgreSQL execution overlap remains unobserved by this fixture.
use super::{FIRST, SECOND, Service};
use mash_history::history::analytics::{self, Limits, Query, ResultSet, Scalar};
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

#[path = "concurrent_analytics_writes.rs"]
mod writes;

const READERS: usize = 4;
const SQL: &str = "SELECT
    (SELECT count(*) FROM chats) AS chats,
    (SELECT count(*) FROM messages) AS messages,
    (SELECT count(*) FROM turns) AS turns,
    (SELECT count(*) FROM tool_calls) AS tools,
    (SELECT coalesce(sum(duration_ms),0)::bigint FROM tool_calls) AS duration,
    (SELECT count(*) FROM tool_calls WHERE call_message_id='answer'
        AND result_message_id='follow-up' AND pairing_status='paired') AS paired,
    (SELECT count(*) FROM messages m JOIN turns t
        ON (t.source_id,t.id,t.chat_id)=(m.source_id,m.turn_id,m.chat_id)) AS linked_turns,
    (SELECT count(*) FROM memories) AS memories,
    (SELECT coalesce(max(revision),0) FROM memories) AS memory_revision,
    (SELECT count(*) FROM evidence) AS evidence,
    (SELECT coalesce(max(revision),0) FROM evidence) AS evidence_revision,
    (SELECT count(*) FROM evidence e JOIN memories r
        ON (r.source_id,r.id,r.revision)=(e.source_id,e.record_id,e.revision)
        JOIN messages m ON (m.source_id,m.id,m.chat_id)=(e.source_id,e.message_id,e.chat_id)
        WHERE e.quote=m.content) AS linked_evidence,
    (SELECT coalesce(string_agg(id,',' ORDER BY id),'') FROM messages) AS message_ids,
    (SELECT coalesce(max(content),'') FROM messages WHERE id='follow-up') AS result_text,
    (SELECT coalesce(max(title),'') FROM chats) AS title,
    (SELECT coalesce(max(body),'') FROM memories) AS memory_body,
    (SELECT revision FROM sources WHERE node='first') AS history_revision,
    (SELECT record_revision FROM sources WHERE node='first') AS record_revision";

fn query() -> Query {
    Query {
        nodes: Some(vec!["first".into()]),
        selection: None,
        sql: SQL.into(),
        parameters: BTreeMap::new(),
        limits: Limits {
            max_rows: 1,
            max_bytes: 16_384,
            timeout_ms: 10_000,
        },
    }
}

#[derive(Clone)]
struct State {
    messages: i64,
    turns: i64,
    duration: i64,
    result: &'static str,
    title: &'static str,
    memory_revision: i64,
    statement: String,
}

impl State {
    fn initial() -> Self {
        Self {
            messages: 3,
            turns: 1,
            duration: 20,
            result: "initial result",
            title: "Version 1",
            memory_revision: 0,
            statement: String::new(),
        }
    }

    fn forgotten() -> Self {
        Self {
            messages: 0,
            turns: 0,
            duration: 0,
            result: "",
            title: "",
            memory_revision: 0,
            statement: String::new(),
        }
    }

    fn row(&self, revision: &analytics::Revision) -> Vec<Scalar> {
        assert_eq!(revision.sources.len(), 1);
        let source = &revision.sources[0];
        assert_eq!(source.node, "first");
        let present = i64::from(self.messages > 0);
        let memory = i64::from(self.memory_revision > 0);
        let mut row = [
            present,
            self.messages,
            self.turns,
            present,
            self.duration,
            present,
            self.messages - present, // The tool result has no dialogue turn.
            memory,
            self.memory_revision,
            memory,
            self.memory_revision,
            memory,
        ]
        .into_iter()
        .map(Scalar::Integer)
        .collect::<Vec<_>>();
        let ids = match self.messages {
            0 => "",
            3 => "answer,follow-up,question",
            4 => "answer,follow-up,next,question",
            _ => panic!("fixture message count"),
        };
        row.extend([ids, self.result, self.title].map(|s| Scalar::Text(s.into())));
        row.push(Scalar::Text(self.statement.clone()));
        row.push(Scalar::Integer(source.revision));
        row.push(Scalar::Text(source.record_revision.clone()));
        row
    }
}

struct Expected {
    revision: analytics::Revision,
    row: Vec<Scalar>,
}

struct Interval {
    started: Instant,
    finished: Instant,
}

struct Sample {
    phase: usize,
    interval: Interval,
    result: ResultSet,
}

async fn checkpoint(
    service: &Service,
    state: &State,
    expected: &mut Vec<Expected>,
    phase: &watch::Sender<Option<usize>>,
    observed: &mut mpsc::Receiver<(usize, usize)>,
) {
    // The writer pauses between operations while each reader issues a request
    // after this acknowledged state. Earlier in-flight requests may finish too.
    let revision: analytics::Revision = service
        .json(
            "analytics/revision",
            FIRST,
            &analytics::RevisionQuery {
                nodes: Some(vec!["first".into()]),
            },
        )
        .await;
    let row = state.row(&revision);
    let index = expected.len();
    expected.push(Expected { revision, row });
    phase.send(Some(index)).unwrap();
    let mut readers = [false; READERS];
    for _ in 0..READERS {
        let (reader, seen) = observed.recv().await.unwrap();
        assert_eq!(seen, index);
        assert!(!readers[reader]);
        readers[reader] = true;
    }
}

async fn read_loop(
    service: &Service,
    reader: usize,
    phase: watch::Receiver<Option<usize>>,
    observed: mpsc::Sender<(usize, usize)>,
) -> Vec<Sample> {
    let mut samples = Vec::new();
    let mut acknowledged = None;
    loop {
        let Some(index) = *phase.borrow() else { break };
        assert!(samples.len() < 4096, "reader sample bound");
        let started = Instant::now();
        let result = service.json("analytics/query", SECOND, &query()).await;
        samples.push(Sample {
            phase: index,
            interval: Interval {
                started,
                finished: Instant::now(),
            },
            result,
        });
        if acknowledged != Some(index) {
            observed.send((reader, index)).await.unwrap();
            acknowledged = Some(index);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    samples
}

fn verify(samples: &[Sample], expected: &[Expected], writes: &[Interval]) {
    let names = [
        "chats",
        "messages",
        "turns",
        "tools",
        "duration",
        "paired",
        "linked_turns",
        "memories",
        "memory_revision",
        "evidence",
        "evidence_revision",
        "linked_evidence",
        "message_ids",
        "result_text",
        "title",
        "memory_body",
        "history_revision",
        "record_revision",
    ];
    for sample in samples {
        let result = &sample.result;
        let committed = expected[sample.phase..]
            .iter()
            .find(|state| state.revision.source_revision == result.provenance.source_revision)
            .expect("result belongs to an acknowledged or subsequent whole state");
        assert_eq!(result.rows, vec![committed.row.clone()]);
        assert_eq!(
            serde_json::to_value(&result.provenance.sources).unwrap(),
            serde_json::to_value(&committed.revision.sources).unwrap()
        );
        assert_eq!(
            result
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect::<Vec<_>>(),
            names
        );
        for (index, column) in result.columns.iter().enumerate() {
            assert_eq!(
                column.kind,
                if (12..=15).contains(&index) || index == 17 {
                    "TEXT"
                } else {
                    "INT8"
                }
            );
        }
        assert!(!result.truncated);
        assert_eq!(result.warnings, [] as [String; 0]);
        assert_eq!(result.provenance.excluded_undated_messages, 0);
        assert!(result.provenance.scope.is_none());
        assert!(result.provenance.parameters.is_empty());
        assert_eq!(result.provenance.sql, SQL);
    }
    let overlaps = samples
        .iter()
        .filter(|sample| {
            writes.iter().any(|write| {
                sample.interval.started < write.finished && write.started < sample.interval.finished
            })
        })
        .count();
    assert!(overlaps > 0, "reader must overlap an actual HTTP mutation");
    eprintln!(
        "concurrent analytics reader observed {} snapshots, {overlaps} overlapping HTTP mutations",
        samples.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_four_analytics_readers_observe_committed_ingestion_memory_and_forget() {
    let service = Service::start();
    let sequence = writes::seed(&service).await;
    let (phase, receiver) = watch::channel(Some(0));
    let (observed, observations) = mpsc::channel(READERS);
    let run = async {
        tokio::join!(
            writes::exercise(&service, sequence, phase, observations),
            read_loop(&service, 0, receiver.clone(), observed.clone()),
            read_loop(&service, 1, receiver.clone(), observed.clone()),
            read_loop(&service, 2, receiver.clone(), observed.clone()),
            read_loop(&service, 3, receiver, observed),
        )
    };
    let ((expected, writes), first, second, third, fourth) =
        tokio::time::timeout(Duration::from_secs(90), run)
            .await
            .expect("bounded concurrent HTTP fixture");
    let readers = [first, second, third, fourth];
    let mut events = Vec::new();
    for samples in &readers {
        verify(samples, &expected, &writes);
        for sample in samples {
            events.push((sample.interval.started, 1));
            events.push((sample.interval.finished, -1));
        }
    }
    events.sort_unstable();
    let mut active = 0;
    let mut peak = 0;
    for (_, change) in events {
        active += change;
        peak = peak.max(active);
    }
    assert_eq!(peak, 4, "four overlapping client analytical requests");
    assert_eq!(active, 0);
    service.cleanup().await;
}
