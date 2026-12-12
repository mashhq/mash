//! The session-start index's order: what agents asked for and what the
//! person affirmed lately comes before the newest, grouped by kind; and a
//! line's key reads its record.
use super::{body, machine, preference, recall, repository, request, save, store};
use crate::history::{HistoryStore, Identity};
use crate::records::recall::{Format, Request, index};
use crate::records::{Get, Review, Scope};

const DAY: i64 = 24 * 60 * 60 * 1000;

fn index_of(scope: Scope) -> Request {
    Request {
        format: Format::Index,
        include_personal: true,
        ..request(scope)
    }
}

/// One answered read in the usage log `days` ago that named `record`.
async fn read(store: &HistoryStore, identity: &Identity, days: i64, caller: &str, record: &str) {
    let client = if caller == "hook" {
        "mash-session-hook"
    } else {
        "claude-code"
    };
    sqlx::query("INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,client,outcome,results,latency_ms) VALUES($1,$2,$3,'recall_records',$4,$5,'ok',$6,1)")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(super::super::now().unwrap() - days * DAY)
        .bind(caller)
        .bind(client)
        .bind(serde_json::json!([{"node": identity.node_id, "record": record}]))
        .execute(&store.pool)
        .await
        .unwrap();
}

/// The person's review that `record` still holds, `days` ago.
async fn still_holds(store: &HistoryStore, identity: &Identity, days: i64, record: &str) {
    sqlx::query("INSERT INTO mash.record_reviews(group_id,node_id,record_id,revision,action,reviewed_at,reviewer_node,via,operation_id) VALUES($1,$2,$3,1,'still_holds',$4,$2,'dashboard',$5)")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(record)
        .bind(super::super::now().unwrap() - days * DAY)
        .bind(format!("review-{record}"))
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_index_ranks_asked_then_affirmed_then_newest_grouped_by_kind() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let saves = [
        ("Asked last week", repository(), body("Asked last week")),
        ("Asked long ago", repository(), body("Asked long ago")),
        ("Shown by the hook", repository(), body("Shown by the hook")),
        ("On the dashboard", repository(), body("On the dashboard")),
        ("Reviewed", repository(), body("Reviewed")),
        ("Reviewed long ago", repository(), body("Reviewed long ago")),
        ("Personal", Scope::Personal, body("Personal")),
        ("Newest", repository(), body("Newest")),
        (
            "A preference",
            repository(),
            preference("A preference", Review::Established),
        ),
    ];
    let mut ids = std::collections::HashMap::new();
    for (name, scope, body) in saves {
        let receipt = save(&store, &laptop, name, scope, body).await.unwrap();
        ids.insert(name, receipt.record_id);
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    }
    read(&store, &laptop, 7, "mcp", &ids["Asked last week"]).await;
    read(&store, &laptop, 120, "mcp", &ids["Asked long ago"]).await;
    read(&store, &laptop, 1, "hook", &ids["Shown by the hook"]).await;
    read(&store, &laptop, 1, "dashboard", &ids["On the dashboard"]).await;
    read(&store, &laptop, 1, "mcp", &ids["Personal"]).await;
    still_holds(&store, &laptop, 2, &ids["Reviewed"]).await;
    still_holds(&store, &laptop, 120, &ids["Reviewed long ago"]).await;

    let listed = recall(&store, &laptop, &index_of(repository()))
        .await
        .index
        .unwrap();
    let statements: Vec<_> = listed
        .lines
        .iter()
        .map(|line| line.statement.as_str())
        .collect();
    // Within each kind: the project's asked, then reviewed lately, then the
    // newest; personal records last. Reads by hooks, by the dashboard or
    // older than 90 days and old reviews do not move a record.
    assert_eq!(
        statements,
        [
            "A preference",
            "Asked last week",
            "Reviewed",
            "Newest",
            "Reviewed long ago",
            "On the dashboard",
            "Shown by the hook",
            "Asked long ago",
            "Personal",
        ]
    );
    let shown = index::render(&listed.lines);
    assert_eq!(
        (shown[0].as_str(), shown[2].as_str()),
        ("Preferences:", "Notes:")
    );
    let bytes: usize = shown.iter().map(|text| text.len() + 1).sum();
    assert_eq!(listed.bytes, bytes);

    // A tight budget keeps the most asked-for, not the newest.
    let mut one = index_of(repository());
    one.limit = Some(1);
    let listed = recall(&store, &laptop, &one).await.index.unwrap();
    assert_eq!(listed.lines[0].statement, "Asked last week");
    assert_eq!(listed.omitted, 8);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_get_record_reads_a_record_by_its_index_key() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    save(&store, &laptop, "here", repository(), body("Saved here"))
        .await
        .unwrap();
    save(&store, &desktop, "there", repository(), body("Saved there"))
        .await
        .unwrap();

    let listed = recall(&store, &laptop, &index_of(repository()))
        .await
        .index
        .unwrap();
    for line in &listed.lines {
        let key = line.key.clone().unwrap();
        assert_eq!(key.len(), index::KEY);
        assert!(line.id.rsplit('/').next().unwrap().starts_with(&key));
        let owner = Identity {
            node_id: line.node_id.clone().unwrap_or_else(|| "laptop".into()),
            ..laptop.clone()
        };
        let get = Get {
            id: key,
            ..Get::default()
        };
        let record = store.get_record(&owner, &get).await.unwrap();
        assert_eq!(record.id, line.id);
    }
    // A key names a record only on its own machine, and an unknown one is
    // refused as any unknown ID is.
    let there = listed
        .lines
        .iter()
        .find(|line| line.node_id.is_some())
        .unwrap();
    for id in [there.key.clone().unwrap(), "0123456789ab".into()] {
        let get = Get {
            id,
            ..Get::default()
        };
        assert!(store.get_record(&laptop, &get).await.is_err());
    }
}
