//! What a save is told: the current records on any machine that it may
//! conflict with, and none that agree, are unrelated or no longer hold.
use super::{OTHER_PORT, PORT, create, expected, links};
use crate::history::records::queue_tests::{candidate, change, machine, store};
use crate::history::records::records::{self, Body, Change, Scope};
use crate::history::records::tests::{body, citation};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one group's saves cover a conflict, a replay and each kind of record that is not one"
)]
async fn postgres_a_save_is_told_what_it_may_conflict_with_on_any_machine() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let first = create(&store, &laptop, "port", Scope::Personal, body(PORT)).await;
    assert_eq!(first.may_conflict, []);

    // The same subject with another value, saved on another machine.
    let second = create(
        &store,
        &desktop,
        "other port",
        Scope::Personal,
        body(OTHER_PORT),
    )
    .await;
    let [suggested] = second.may_conflict.as_slice() else {
        panic!("{second:?}");
    };
    assert_eq!(
        (
            suggested.node_id.as_str(),
            suggested.id.as_str(),
            suggested.revision
        ),
        ("laptop", first.record_id.as_str(), 1)
    );
    assert_eq!(suggested.statement, PORT);
    assert_eq!(suggested.overlap_percent, 66);
    assert!(
        suggested
            .note
            .starts_with(&format!("This may conflict with \"{PORT}\" (20"))
            && suggested.note.ends_with(", laptop)."),
        "{}",
        suggested.note
    );

    // A retry answers the same, and the stored receipt keeps no other
    // record's words.
    let again = create(
        &store,
        &desktop,
        "other port",
        Scope::Personal,
        body(OTHER_PORT),
    )
    .await;
    assert_eq!(again.may_conflict, second.may_conflict);
    let stored: String = sqlx::query_scalar("SELECT result::text FROM mash.record_operations WHERE group_id=$1 AND node_id='desktop' AND operation_id='other port'")
        .bind(&group).fetch_one(&store.pool).await.unwrap();
    assert!(
        !stored.contains("may_conflict") && !stored.contains("8790"),
        "{stored}"
    );

    // An agreement that only adds words, an unrelated record, another scope
    // and another kind are not suggested; a candidate's save is told too.
    let more = create(
        &store,
        &desktop,
        "more",
        Scope::Personal,
        body(&format!("{PORT} on Xenia")),
    )
    .await;
    assert!(
        more.may_conflict
            .iter()
            .all(|other| other.id != first.record_id),
        "{more:?}"
    );
    let unrelated = create(
        &store,
        &desktop,
        "unrelated",
        Scope::Personal,
        body("Answer briefly in British English"),
    )
    .await;
    assert_eq!(unrelated.may_conflict, []);
    let chat = Scope::Chat { id: "chat".into() };
    let elsewhere = create(
        &store,
        &desktop,
        "chat",
        chat,
        body("The dev API listens on port 8792"),
    )
    .await;
    assert_eq!(elsewhere.may_conflict, []);
    let preference = create(
        &store,
        &desktop,
        "preference",
        Scope::Personal,
        candidate("The dev API listens on port 8793"),
    )
    .await;
    assert_eq!(preference.may_conflict, []);
    // An agent's candidate is told about the person's established record.
    let established = Body {
        review: records::Review::Established,
        ..candidate("Prefer pnpm for the dashboard packages")
    };
    let pnpm = create(&store, &laptop, "pnpm", Scope::Personal, established).await;
    let unsure = create(
        &store,
        &desktop,
        "npm",
        Scope::Personal,
        candidate("Prefer npm for the dashboard packages"),
    )
    .await;
    assert_eq!(
        unsure
            .may_conflict
            .iter()
            .map(|other| other.id.as_str())
            .collect::<Vec<_>>(),
        [pnpm.record_id.as_str()]
    );

    // A record that no longer holds is not suggested.
    let withdrawn = Change::Revise {
        scope: None,
        expected: expected(&first),
        body: Body {
            details: records::Details::Note {
                state: records::NoteState::Withdrawn,
            },
            ..body(PORT)
        },
        evidence: vec![citation("person")],
    };
    change(&store, &laptop, "withdraw", withdrawn).await;
    let third = create(
        &store,
        &desktop,
        "third",
        Scope::Personal,
        body("The dev API listens on port 8795"),
    )
    .await;
    assert!(
        third
            .may_conflict
            .iter()
            .all(|other| other.id != first.record_id),
        "{third:?}"
    );
    assert_eq!(links(&store, &group).await, 0);
}
