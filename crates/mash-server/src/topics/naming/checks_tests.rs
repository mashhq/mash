//! The checks of naming and grouping replies, on made-up topics.
use super::super::{DraftGroup, DraftName};
use super::*;

fn ids(count: usize, prefix: char) -> Vec<String> {
    (1..=count).map(|i| format!("{prefix}{i}")).collect()
}

fn asked(count: usize) -> Vec<ToName> {
    ids(count, 'g')
        .into_iter()
        .map(|id| ToName {
            id,
            phrases: Vec::new(),
            nearby: Vec::new(),
            loose: false,
        })
        .collect()
}

fn named(id: &str, title: &str) -> DraftName {
    DraftName {
        id: id.into(),
        title: title.into(),
        description: "The chats worked on this part of the product.".into(),
    }
}

#[test]
fn names_must_cover_every_group_once_with_distinct_plain_titles() {
    let ok = check_names(
        &NamingDraft {
            topics: vec![
                named("g1", "Delta ingestion."),
                named("g2", "Fleet deploys"),
            ],
        },
        &asked(2),
    )
    .unwrap();
    assert_eq!(ok["g1"].title, "Delta ingestion");
    let problems = check_names(
        &NamingDraft {
            topics: vec![
                named("g1", "Fleet deploys"),
                named("g1", "fleet deploys"),
                named("g9", "See ~/secrets"),
            ],
        },
        &asked(2),
    )
    .unwrap_err();
    for expected in ["named twice", "not a group", "name group g2"] {
        assert!(problems.contains(expected), "{problems}");
    }
}

#[test]
fn groups_must_place_every_topic_once_within_bounds() {
    let group = |title: &str, members: &[&str]| DraftGroup {
        title: title.into(),
        description: "The chats worked on this part of the product.".into(),
        members: members.iter().map(|m| (*m).to_owned()).collect(),
        same: Vec::new(),
    };
    let ok = check_groups(
        &GroupingDraft {
            groups: vec![group("Search", &["t1", "t2"]), group("Fleet", &["t3"])],
        },
        (&ids(3, 't'), &[]),
        2,
    )
    .unwrap();
    assert_eq!(ok.len(), 2);
    let problems = check_groups(
        &GroupingDraft {
            groups: vec![
                group("Search", &["t1", "t2"]),
                group("Search engines", &["t2", "t7"]),
            ],
        },
        (&ids(3, 't'), &[]),
        1,
    )
    .unwrap_err();
    for expected in ["already in", "not a topic"] {
        assert!(problems.contains(expected), "{problems}");
    }
    // A topic left out of every group stands alone.
    let alone = check_groups(
        &GroupingDraft {
            groups: vec![group("Search", &["t1", "t2"])],
        },
        (&ids(3, 't'), &[]),
        1,
    )
    .unwrap();
    assert_eq!(alone.len(), 2);
    assert_eq!(alone[1].members, ["t3"]);
    let problems = check_groups(
        &GroupingDraft {
            groups: vec![group("Search", &["t1"]), group("search", &["t2", "t3"])],
        },
        (&ids(3, 't'), &[]),
        10,
    )
    .unwrap_err();
    for expected in ["make between 3 and 3", "used twice"] {
        assert!(problems.contains(expected), "{problems}");
    }
    // A group of several named as one of them is refused.
    let titles = [
        "Search".to_owned(),
        "Fleet".to_owned(),
        "Ranking".to_owned(),
    ];
    let problems = check_groups(
        &GroupingDraft {
            groups: vec![group("search", &["t1", "t2"]), group("Fleet", &["t3"])],
        },
        (&ids(3, 't'), &titles),
        2,
    )
    .unwrap_err();
    assert!(problems.contains("groups[0].title"), "{problems}");
    assert!(!problems.contains("groups[1]"), "{problems}");
    assert_eq!(bounds(10, 40), (5, 15));
    assert_eq!(bounds(3, 2), (2, 2));
}

#[test]
fn a_translation_is_cut_off_and_an_unfinished_or_foreign_name_refused() {
    let described = |id: &str, title: &str, description: &str| DraftName {
        id: id.into(),
        title: title.into(),
        description: description.into(),
    };
    let ok = check_names(
        &NamingDraft {
            topics: vec![
                described(
                    "g1",
                    "Compose memory limits",
                    "Configured memory limits for Docker Compose services.\u{ff0c}\u{4e3a}Docker Compose\u{670d}\u{52a1}\u{914d}\u{7f6e}\u{5185}\u{5b58}\u{9650}\u{5236}\u{3002}",
                ),
                described("g2", "Fleet deploys", "The chats rolled deploys across the fleet"),
            ],
        },
        &asked(2),
    )
    .unwrap();
    assert_eq!(
        ok["g1"].description,
        "Configured memory limits for Docker Compose services."
    );
    assert_eq!(
        ok["g2"].description,
        "The chats rolled deploys across the fleet."
    );
    let problems = check_names(
        &NamingDraft {
            topics: vec![
                described(
                    "g1",
                    "Export versioning",
                    "The group examined how versions of the.",
                ),
                described(
                    "g2",
                    "\u{8c03}\u{4f18}\u{7d22}\u{5f15}",
                    "She tuned the vector index parameters.",
                ),
            ],
        },
        &asked(2),
    )
    .unwrap_err();
    for expected in [
        "topics[0].description: write a whole sentence",
        "topics[1].title: write it in English alone",
        "topics[1].description: call the person",
    ] {
        assert!(problems.contains(expected), "{problems}");
    }
}

#[test]
fn two_subjects_in_a_title_are_refused_only_where_the_phrases_are_loose() {
    let mut topics = asked(2);
    topics[1].loose = true;
    let draft = NamingDraft {
        topics: vec![
            named("g1", "Search and ranking"),
            named("g2", "Secret files and notarization"),
        ],
    };
    let problems = check_names(&draft, &topics).unwrap_err();
    assert!(
        problems.contains("topics[1].title: its phrases share"),
        "{problems}"
    );
    assert!(!problems.contains("topics[0]"), "{problems}");
    topics[1].loose = false;
    assert!(check_names(&draft, &topics).is_ok());
}

#[test]
fn duplicates_are_named_among_a_groups_own_members() {
    let group = |members: &[&str], same: &[&[&str]]| DraftGroup {
        title: "Credential handling".into(),
        description: "The chats worked on keeping credentials safe.".into(),
        members: members.iter().map(|m| (*m).to_owned()).collect(),
        same: same
            .iter()
            .map(|set| set.iter().map(|m| (*m).to_owned()).collect())
            .collect(),
    };
    let ok = check_groups(
        &GroupingDraft {
            groups: vec![group(&["t1", "t2", "t3"], &[&["t1", "t3"]])],
        },
        (&ids(3, 't'), &[]),
        1,
    )
    .unwrap();
    assert_eq!(ok[0].same, [["t1".to_owned(), "t3".to_owned()]]);
    let problems = check_groups(
        &GroupingDraft {
            groups: vec![group(&["t1", "t2", "t3"], &[&["t1", "t4"], &["t2"]])],
        },
        (&ids(3, 't'), &[]),
        1,
    )
    .unwrap_err();
    assert_eq!(problems.matches("groups[0].same").count(), 2, "{problems}");
}
