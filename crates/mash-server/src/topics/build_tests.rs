//! Building topics over planted phrases with fake steps: base topics
//! recover the planted ones, broader levels group them, and a rebuild over
//! the same phrases keeps every id and name without a request.
use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;

/// A planted phrase's vector: its area's axis, its subtopic's, and a little
/// of its own.
fn vector(area: usize, subtopic: usize, own: usize) -> Vec<f32> {
    let mut vector = vec![0.0; 64];
    vector[area] = 1.0;
    vector[8 + area * 6 + subtopic] = 1.6;
    vector[56 + own % 8] = 0.15;
    assert!(cluster::normalize(&mut vector));
    vector
}

fn planted(areas: usize, subtopics: usize, each: usize) -> Vec<Phrase> {
    let mut phrases = Vec::new();
    for area in 0..areas {
        for subtopic in 0..subtopics {
            for own in 0..each {
                phrases.push(Phrase {
                    key: PhraseKey {
                        node_id: "node".into(),
                        chat_id: format!("chat-{area}-{subtopic}-{own}"),
                        phrase: format!("area{area} subtopic{subtopic} phrase{own}"),
                    },
                    vector: vector(area, subtopic, own),
                    previous: None,
                });
            }
        }
    }
    phrases
}

fn planted_subtopic(phrase: &str) -> String {
    phrase
        .rsplit_once(' ')
        .map_or_default(|(head, _)| head.to_owned())
}

/// Steps that name a topic after its most typical phrase's subtopic and
/// group topics by their area, counting requests.
struct Fake {
    names: Cell<usize>,
    groups: Cell<usize>,
}

impl Fake {
    fn new() -> Self {
        Self {
            names: Cell::new(0),
            groups: Cell::new(0),
        }
    }
}

async fn run(fake: &Fake, phrases: &[Phrase], previous: &[TopicRow]) -> Built {
    let steps = Steps {
        embed: |texts: Vec<String>| async move {
            Ok(texts
                .iter()
                .map(|text| {
                    let area: usize = text[4..5].parse().unwrap_or(0);
                    let mut vector = vec![0.0; 64];
                    vector[area] = 1.0;
                    vector[60] = 0.1;
                    // A subtopic's name is its own: siblings are not alike.
                    if let Some(at) = text.find("subtopic") {
                        let subtopic: usize = text[at + 8..at + 9].parse().unwrap_or(0);
                        vector[8 + area * 6 + subtopic] = 1.0;
                    }
                    cluster::normalize(&mut vector);
                    vector
                })
                .collect())
        },
        name: |tasks: Vec<ToName>| {
            fake.names.set(fake.names.get() + 1);
            async move {
                Ok(tasks
                    .into_iter()
                    .map(|task| {
                        let title = planted_subtopic(&task.phrases[0]);
                        (
                            task.id,
                            Name {
                                description: format!("Chats about {title}."),
                                title,
                            },
                        )
                    })
                    .collect())
            }
        },
        group: |topics: Vec<ToGroup>, _want: usize| {
            fake.groups.set(fake.groups.get() + 1);
            async move {
                let mut by_area: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for topic in topics {
                    by_area
                        .entry(topic.title[..5].to_owned())
                        .or_default()
                        .push(topic.id);
                }
                Ok(by_area
                    .into_iter()
                    .map(|(area, members)| Group {
                        name: Name {
                            title: format!("{area} work"),
                            description: format!("Chats about {area}."),
                        },
                        members,
                        same: Vec::new(),
                    })
                    .collect())
            }
        },
    };
    build("group", phrases, previous, 7, &steps).await.unwrap()
}

#[tokio::test]
async fn planted_topics_are_recovered_and_kept_across_rebuilds() {
    // Three areas of four subtopics, twelve phrases each: 144 phrases,
    // twelve base topics, one level of about ten above.
    let phrases = planted(3, 4, 12);
    let fake = Fake::new();
    let built = run(&fake, &phrases, &[]).await;
    let base: Vec<&TopicRow> = built.topics.iter().filter(|t| t.level == 0).collect();
    assert_eq!(base.len(), 12);
    let titles: BTreeSet<&str> = base.iter().filter_map(|t| t.title.as_deref()).collect();
    assert_eq!(
        titles.len(),
        12,
        "every planted subtopic is its own base topic"
    );
    for (key, topic, _) in &built.placements {
        let title = base
            .iter()
            .find(|t| &t.id == topic)
            .and_then(|t| t.title.clone());
        assert_eq!(
            title.as_deref(),
            Some(planted_subtopic(&key.phrase).as_str())
        );
    }
    let top: Vec<&TopicRow> = built.topics.iter().filter(|t| t.level == 1).collect();
    assert_eq!(top.len(), 3, "{top:?}");
    for topic in &base {
        let parent = top
            .iter()
            .find(|t| Some(&t.id) == topic.parent_id.as_ref())
            .unwrap();
        assert_eq!(
            parent.title.as_deref().unwrap()[..5],
            topic.title.as_deref().unwrap()[..5]
        );
        assert!(
            topic
                .named_from
                .iter()
                .all(|chat| parent.named_from.contains(chat))
        );
    }

    // Again over the same phrases, placed as they were: nothing is named
    // again and every id stays.
    let placed: Vec<Phrase> = phrases
        .iter()
        .map(|phrase| Phrase {
            previous: built
                .placements
                .iter()
                .find(|(key, ..)| *key == phrase.key)
                .map(|(_, topic, _)| topic.clone()),
            ..phrase.clone()
        })
        .collect();
    let again_fake = Fake::new();
    let again = run(&again_fake, &placed, &built.topics).await;
    assert_eq!(again_fake.names.get(), 0);
    let ids = |topics: &[TopicRow]| topics.iter().map(|t| t.id.clone()).collect::<BTreeSet<_>>();
    assert_eq!(ids(&again.topics), ids(&built.topics));

    // A new subtopic's phrases make a topic of their own; the others keep
    // their ids and names, and only the new one is named.
    let mut grown = placed.clone();
    grown.extend(
        planted(3, 5, 12)
            .into_iter()
            .filter(|p| p.key.phrase.contains("subtopic4")),
    );
    let grown_fake = Fake::new();
    let rebuilt = run(&grown_fake, &grown, &built.topics).await;
    let kept = ids(&rebuilt.topics);
    let old_base: BTreeSet<String> = base.iter().map(|t| t.id.clone()).collect();
    assert!(old_base.is_subset(&kept));
    assert_eq!(rebuilt.topics.iter().filter(|t| t.level == 0).count(), 15);
    assert_eq!(kept.len(), rebuilt.topics.len(), "ids are unique");
    assert_eq!(
        grown_fake.names.get(),
        1,
        "one request names the three new topics"
    );
}

#[test]
fn levels_follow_the_number_of_base_topics() {
    assert_eq!(targets(8), Vec::<usize>::new());
    assert_eq!(targets(30), [TOP]);
    assert_eq!(targets(1000), [100, TOP]);
}

#[tokio::test]
async fn a_lone_member_is_carried_up_and_a_phrase_no_subject_fits_is_left_out() {
    let mut phrases = planted(3, 4, 12);
    // A fourth area of one subtopic: its broader topic would hold it alone.
    phrases.extend(
        planted(4, 1, 12)
            .into_iter()
            .filter(|phrase| phrase.key.phrase.starts_with("area3")),
    );
    // A phrase of its own, named by one chat.
    let mut odd = vec![0.0; 64];
    odd[63] = 1.0;
    phrases.push(Phrase {
        key: PhraseKey {
            node_id: "node".into(),
            chat_id: "chat-odd".into(),
            phrase: "area9 subtopic9 phrase0".into(),
        },
        vector: odd,
        previous: None,
    });
    let fake = Fake::new();
    let built = run(&fake, &phrases, &[]).await;
    assert!(
        built
            .placements
            .iter()
            .all(|(key, ..)| key.chat_id != "chat-odd"),
        "the odd phrase is in no topic"
    );
    assert_eq!(built.placements.len(), phrases.len() - 1);
    let lone = built
        .topics
        .iter()
        .find(|t| t.title.as_deref() == Some("area3 subtopic0"))
        .unwrap();
    assert_eq!(lone.level, 0);
    assert_eq!(lone.parent_id, None, "carried up, it is a topic of its own");
    assert!(
        built
            .topics
            .iter()
            .all(|t| t.title.as_deref() != Some("area3 work")),
        "no broader topic keeps a copy of its one member"
    );
    let top = built.topics.iter().filter(|t| t.level == 1).count();
    assert_eq!(top, 3);
}

fn node(id: &str, centroid: &[f32], children: &[usize], carried: bool) -> Node {
    let mut centroid = centroid.to_vec();
    cluster::normalize(&mut centroid);
    Node {
        id: id.into(),
        name: Some(Name {
            title: id.into(),
            description: format!("Chats about {id}."),
        }),
        centroid,
        named_from: BTreeSet::from([format!("chat-{id}")]),
        children: children.to_vec(),
        carried,
    }
}

#[test]
fn a_stray_at_the_top_joins_the_broader_topic_it_is_alike_to() {
    let below = vec![
        node("search ranking", &[1.0, 0.1, 0.0], &[0], false),
        node("search parsing", &[1.0, -0.1, 0.0], &[1], false),
        node("search reranking", &[1.0, 0.05, 0.0], &[2], false),
        node("release notes", &[0.0, 0.0, 1.0], &[3], false),
    ];
    let top = vec![
        node("Search", &[1.0, 0.0, 0.0], &[0, 1], false),
        // Carried up alone, though alike to Search: it joins it.
        Node {
            carried: true,
            children: vec![2],
            ..below[2].clone()
        },
        // Alike to nothing at the top: it stays a topic of its own.
        Node {
            carried: true,
            children: vec![3],
            ..below[3].clone()
        },
    ];
    let mut levels = vec![below, top];
    levels::attach_strays(&mut levels);
    let top = &levels[1];
    assert_eq!(top.len(), 2);
    assert_eq!(top[0].children, [0, 1, 2]);
    assert_eq!(top[1].id, "release notes");
}

#[test]
fn siblings_named_as_one_subject_join_where_their_names_are_alike() {
    let mut below = vec![
        node(
            "API keys from the environment",
            &[1.0, 0.0, 0.0],
            &[0, 1, 2],
            false,
        ),
        node(
            "Keys kept out of configuration",
            &[0.9, 0.2, 0.0],
            &[3, 4],
            false,
        ),
        node(
            "Machine credential storage",
            &[0.0, 1.0, 0.0],
            &[5, 6],
            false,
        ),
        node("Release notes", &[0.0, 0.0, 1.0], &[7, 8], false),
    ];
    let vectors: Vec<Vec<f32>> = below.iter().map(|n| n.centroid.clone()).collect();
    let name = |title: &str| Name {
        title: title.into(),
        description: format!("Chats about {title}."),
    };
    let proposed = vec![
        (name("Credentials"), vec![0, 1, 2]),
        (name("Releases"), vec![3]),
    ];
    // The keys are one subject; storage is named with them but is not alike.
    let same = vec![vec![0, 1, 2]];
    let joined = siblings::joined(&mut below, proposed, &same, &vectors);
    assert_eq!(below.len(), 3);
    assert_eq!(below[0].id, "API keys from the environment");
    assert_eq!(below[0].children, [0, 1, 2, 3, 4]);
    assert!(
        below[0]
            .named_from
            .contains("chat-Keys kept out of configuration")
    );
    assert_eq!(joined[0].1, [0, 1]);
    assert_eq!(joined[1].1, [2]);
    assert_eq!(below[2].id, "Release notes");
}
