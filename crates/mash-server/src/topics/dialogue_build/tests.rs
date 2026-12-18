use super::*;
use mash_history::history::{DialogueCertificate, DialogueInput};

fn fixture() -> DialogueSnapshot {
    let mut inputs = Vec::new();
    for kind in 0..3 {
        for index in 0..24 {
            let mut vector = vec![0.0; 3];
            vector[kind] = 1.0;
            inputs.push(DialogueInput {
                node_id: "machine".into(),
                chat_id: format!("chat-{kind}-{index}"),
                turn_id: format!("turn-{kind}-{index}"),
                revision: "revision".into(),
                message_ids: vec![format!("message-{kind}-{index}")],
                text: match kind {
                    0 => "postgres migration database",
                    1 => "svelte dashboard component",
                    _ => "rust compiler cargo",
                }
                .into(),
                fingerprint: format!("fingerprint-{kind}-{index}"),
                vector,
                previous: None,
            });
        }
    }
    DialogueSnapshot {
        certificate: DialogueCertificate {
            sources: Vec::new(),
            canonical: "fixture".into(),
            recipe: "fixture".into(),
            generation: 0,
        },
        inputs,
        topics: Vec::new(),
        previous_chats: Vec::new(),
        previous_members: Vec::new(),
    }
}

#[test]
fn keyless_topics_use_real_turn_membership_and_repeat_stable_ids() {
    let cancel = AtomicBool::new(false);
    let built = build("fixture", fixture(), 1, &cancel).unwrap();
    assert_eq!(built.topics.len(), 3);
    assert!(
        built
            .topics
            .iter()
            .all(|topic| topic.title.is_some() && topic.description.is_some())
    );
    assert!(built.members.iter().all(|member| member.topic_id.is_some()));
    let mut next = fixture();
    next.certificate.generation = 1;
    next.topics = built.topics.clone();
    next.previous_members = built
        .members
        .iter()
        .map(|member| {
            (
                member.input.node_id.clone(),
                member.input.chat_id.clone(),
                member.input.turn_id.clone(),
                member.topic_id.clone().unwrap(),
            )
        })
        .collect();
    let again = build("fixture", next, 2, &cancel).unwrap();
    let before: BTreeSet<_> = built.topics.iter().map(|topic| &topic.id).collect();
    let after: BTreeSet<_> = again.topics.iter().map(|topic| &topic.id).collect();
    assert_eq!(before, after);
    assert!(
        again
            .mappings
            .iter()
            .all(|mapping| mapping.disposition == MappingDisposition::Exact)
    );
}

#[test]
fn cancelled_or_missing_embedding_inputs_never_produce_a_partial_model() {
    assert!(build("fixture", fixture(), 1, &AtomicBool::new(true)).is_err());
    let mut invalid = fixture();
    invalid.inputs[4].vector.clear();
    assert!(build("fixture", invalid, 1, &AtomicBool::new(false)).is_err());
    let mut empty = fixture();
    empty.inputs.clear();
    let built = build("fixture", empty, 1, &AtomicBool::new(false)).unwrap();
    assert_eq!(built.topics.len(), 0);
    assert!(built.members.is_empty());
}

#[test]
fn transition_matches_chat_sets_without_inventing_phrase_spans() {
    let mut snapshot = fixture();
    let id = "0000000000000001";
    snapshot.topics.push(TopicRow {
        id: id.into(),
        level: 0,
        parent_id: None,
        title: Some("old name".into()),
        description: Some("old description".into()),
        centroid: vec![1.0, 0.0, 0.0],
        named_from: Vec::new(),
        written_at: 0,
    });
    snapshot.previous_chats = (0..24)
        .map(|index| ("machine".into(), format!("chat-0-{index}"), id.into()))
        .collect();
    let built = build("fixture", snapshot, 1, &AtomicBool::new(false)).unwrap();
    assert!(
        built
            .topics
            .iter()
            .any(|topic| topic.id == id && topic.title.as_deref() != Some("old name"))
    );
    assert!(built.mappings.iter().any(|mapping| mapping.previous == id
        && mapping.current.as_deref() == Some(id)
        && mapping.disposition == MappingDisposition::Exact));
}

#[test]
fn upper_centroids_are_weighted_by_underlying_turns_and_lone_children_are_carried() {
    // More than ten orthogonal semantic groups exercises actual upper levels.
    let mut snapshot = fixture();
    snapshot.inputs.clear();
    for kind in 0..14 {
        for index in 0..24 {
            let mut vector = vec![0.0; 14];
            vector[kind] = 1.0;
            snapshot.inputs.push(DialogueInput {
                node_id: "machine".into(),
                chat_id: format!("chat-{kind}-{index}"),
                turn_id: format!("turn-{kind}-{index}"),
                revision: "v1".into(),
                message_ids: vec![format!("m-{kind}-{index}")],
                text: format!("topic{kind} subject{kind}"),
                fingerprint: "fixture".into(),
                vector,
                previous: None,
            });
        }
    }
    let built = build("fixture", snapshot, 1, &AtomicBool::new(false)).unwrap();
    assert!(built.topics.iter().any(|topic| topic.level > 0));
    for parent in built.topics.iter().filter(|topic| topic.level > 0) {
        assert!(
            built
                .topics
                .iter()
                .filter(|topic| topic.parent_id.as_deref() == Some(&parent.id))
                .count()
                > 1
        );
        let members = built.members.iter().filter(|member| {
            let id = member.topic_id.as_deref().unwrap();
            built
                .topics
                .iter()
                .any(|topic| topic.id == id && topic.parent_id.as_deref() == Some(&parent.id))
        });
        let mean = cluster::mean(members.map(|member| member.input.vector.as_slice())).unwrap();
        assert!(cluster::dot(&mean, &parent.centroid) > 0.999);
    }
}
