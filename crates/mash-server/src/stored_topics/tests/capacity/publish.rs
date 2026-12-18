use super::super::{DialogueMember, Service, TopicRow};

pub(super) fn id(family: usize) -> String {
    format!("{:016x}", family + 1)
}

pub(super) async fn snapshot(
    fixture: &Service,
    turns: usize,
) -> mash_history::history::DialogueSnapshot {
    let history = fixture.store.history();
    let snapshot = history
        .dialogue_topics_snapshot(
            &fixture.identity.group_id,
            std::slice::from_ref(&fixture.identity.node_id),
            &crate::topics::maintenance::recipe(),
        )
        .await
        .unwrap();
    assert_eq!(snapshot.inputs.len(), turns);
    assert_eq!(snapshot.certificate.generation, 0);
    let text_range = (
        snapshot
            .inputs
            .iter()
            .map(|input| input.text.len())
            .min()
            .unwrap(),
        snapshot
            .inputs
            .iter()
            .map(|input| input.text.len())
            .max()
            .unwrap(),
    );
    let bytes: usize = snapshot
        .inputs
        .iter()
        .map(|input| input.text.len() + input.message_ids.iter().map(String::len).sum::<usize>())
        .sum();
    let messages: usize = snapshot
        .inputs
        .iter()
        .map(|input| input.message_ids.len())
        .sum();
    println!(
        "capacity snapshot turns={turns} messages={messages} input_bytes={bytes} text_range={text_range:?} generation={}",
        snapshot.certificate.generation
    );
    assert_eq!(text_range, (1300, 1300));
    assert!(snapshot.inputs.iter().all(|input| input.vector.is_empty()));
    assert!(
        snapshot
            .inputs
            .iter()
            .flat_map(|input| &input.message_ids)
            .all(|id| id.len() == 24)
    );
    snapshot
}

pub(super) async fn publish(fixture: &Service, turns: usize) -> String {
    let history = fixture.store.history();
    let snapshot = snapshot(fixture, turns).await;
    let source = snapshot.certificate.sources[0].source_id.clone().unwrap();
    let members: Vec<_> = snapshot
        .inputs
        .into_iter()
        .map(|mut input| {
            let family = input
                .chat_id
                .strip_prefix("capacity-")
                .unwrap()
                .parse::<usize>()
                .unwrap()
                % 8;
            input.vector = vec![0.0; 384];
            input.vector[family] = 1.0;
            let terms = input
                .text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            DialogueMember {
                input,
                topic_id: Some(id(family)),
                similarity: Some(1.0),
                terms,
            }
        })
        .collect();
    let named_from = members
        .iter()
        .map(|member| format!("{}\u{1f}{}", member.input.node_id, member.input.chat_id))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let topics: Vec<_> = (0..9)
        .map(|family| {
            let mut centroid = vec![0.0; 384];
            if family == 8 {
                centroid[..8].fill(1.0 / 8.0_f32.sqrt());
            } else {
                centroid[family] = 1.0;
            }
            TopicRow {
                id: id(family),
                level: i16::from(family == 8),
                parent_id: (family != 8).then(|| id(8)),
                title: Some("excludedsecret global title".into()),
                description: Some("Excluded global description.".into()),
                centroid,
                named_from: named_from.clone(),
                written_at: 1,
            }
        })
        .collect();
    assert!(
        history
            .publish_dialogue_topics(
                &fixture.identity.group_id,
                &snapshot.certificate,
                &topics,
                &members,
                &[],
                1
            )
            .await
            .unwrap()
    );
    source
}
