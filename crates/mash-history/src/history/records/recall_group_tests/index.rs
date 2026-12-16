//! The session-start index: which records it lists, in what order, and what
//! its budget leaves out.
use super::{body, machine, preference, recall, repository, request, save, store};
use crate::records::recall::{Format, Request, index};
use crate::records::{Review, Scope};

fn index_of(scope: Scope) -> Request {
    Request {
        format: Format::Index,
        include_personal: true,
        ..request(scope)
    }
}

/// Saves are ordered by when they were recorded, in milliseconds.
async fn tick() {
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_index_lists_established_records_project_first_then_newest() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let saves = [
        (&laptop, Scope::Personal, body("Prefers short answers")),
        (&laptop, repository(), body("Use stock PostgreSQL")),
        (&desktop, repository(), body("Use stock PostgreSQL")),
        (
            &laptop,
            repository(),
            preference("Maybe use tabs", Review::Candidate),
        ),
        (&desktop, repository(), body("Keep files under 500 lines")),
        (&desktop, Scope::Personal, body("Works in Lisbon")),
    ];
    for (number, (identity, scope, body)) in saves.into_iter().enumerate() {
        save(&store, identity, &format!("save-{number}"), scope, body)
            .await
            .unwrap();
        tick().await;
    }

    let response = recall(&store, &laptop, &index_of(repository())).await;
    assert!(response.records.is_empty());
    let listed = response.index.unwrap();
    let lines: Vec<_> = listed
        .lines
        .iter()
        .map(|line| (line.statement.as_str(), line.node_id.as_deref()))
        .collect();
    // The project's before personal ones, each newest first; the laptop's own
    // copy of a statement stands for the desktop's, where that one ranked.
    assert_eq!(
        lines,
        [
            ("Keep files under 500 lines", Some("desktop")),
            ("Use stock PostgreSQL", None),
            ("Works in Lisbon", Some("desktop")),
            ("Prefers short answers", None),
        ]
    );
    assert_eq!((listed.omitted, listed.needs_review), (0, 1));
    assert!(listed.lines.iter().all(|line| line.valid_from.is_some()));
    let shown: usize = index::render(&listed.lines)
        .iter()
        .map(|text| text.len() + 1)
        .sum();
    assert_eq!((listed.bytes, listed.budget), (shown, index::BYTES));
    assert!(!response.truncated && !response.scan_limited);

    // Without personal records, and from this machine alone.
    let mut own = index_of(repository());
    own.include_personal = false;
    own.machines = crate::records::recall::Machines::This;
    let listed = recall(&store, &laptop, &own).await.index.unwrap();
    let statements: Vec<_> = listed.lines.iter().map(|line| &line.statement).collect();
    assert_eq!(statements, ["Use stock PostgreSQL"]);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_index_keeps_the_newest_lines_within_its_budget() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let filler = "é".repeat(150);
    for number in 0..30 {
        let statement = format!("Rule {number:02} {filler}");
        save(
            &store,
            &laptop,
            &format!("rule-{number}"),
            repository(),
            body(&statement),
        )
        .await
        .unwrap();
        tick().await;
    }

    let response = recall(&store, &laptop, &index_of(repository())).await;
    let listed = response.index.unwrap();
    assert!(response.truncated);
    assert!(listed.bytes <= listed.budget && listed.lines.len() < index::LINES);
    assert_eq!(listed.lines.len() + listed.omitted, 30);
    // Each statement is cut on a character boundary, and the newest are kept.
    for (line, number) in listed.lines.iter().zip((0..30).rev()) {
        assert!(line.statement.starts_with(&format!("Rule {number:02} é")));
        assert_eq!(line.statement.chars().count(), index::STATEMENT);
        assert!(line.statement.ends_with('…'));
    }

    let mut two = index_of(repository());
    two.limit = Some(2);
    let listed = recall(&store, &laptop, &two).await.index.unwrap();
    assert_eq!((listed.lines.len(), listed.omitted), (2, 28));

    let refused = [
        Request {
            limit: Some(61),
            ..index_of(repository())
        },
        Request {
            byte_budget: Some(8193),
            ..index_of(repository())
        },
        Request {
            query: Some("rule".into()),
            ..index_of(repository())
        },
    ];
    for request in refused {
        let error = store
            .recall_records(&laptop, &request, crate::redaction::Policy::ON)
            .await
            .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Usage);
    }
}
