//! Merging spellings with a fake service that merges by a planted label:
//! one spelling however written, one request per neighbourhood with more
//! than one spelling, groups named alike merged, and a rebuild over the same
//! mentions keeping every id and name.
use super::*;
use mash_app::topic_history::PhraseKey;
use std::cell::Cell;

/// The planted thing a spelling names: the part before its first space.
fn planted(text: &str) -> String {
    spelling(text)
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn mention(chat: usize, text: &str, axis: usize) -> Phrase {
    let mut vector = vec![0.0; 8];
    vector[axis] = 1.0;
    vector[7] = 0.05 * f32::from(u8::try_from(chat % 4).unwrap());
    assert!(cluster::normalize(&mut vector));
    Phrase {
        key: PhraseKey {
            node_id: "node".into(),
            chat_id: format!("chat-{chat}"),
            phrase: text.into(),
        },
        vector,
        previous: None,
    }
}

async fn run(asked: &Cell<usize>, phrases: &[Phrase], previous: &[TopicRow]) -> Built {
    build("group", phrases, previous, 3, |spellings: Vec<ToMerge>| {
        asked.set(asked.get() + 1);
        async move {
            let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for spelling in spellings {
                by.entry(planted(&spelling.text))
                    .or_default()
                    .push(spelling.id);
            }
            Ok(by
                .into_iter()
                .map(|(title, members)| Merged {
                    description: format!("The thing called {title}."),
                    title,
                    members,
                })
                .collect())
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn spellings_merge_and_keep_their_subject_across_rebuilds() {
    let phrases = vec![
        mention(0, "pg one", 0),
        mention(1, "PG one", 0),
        mention(2, "pg  two.", 0),
        mention(3, "redis one", 1),
        mention(4, "redis two", 1),
    ];
    let asked = Cell::new(0);
    let built = run(&asked, &phrases, &[]).await;
    assert_eq!(asked.get(), 1, "one neighbourhood, one request");
    let titles: Vec<&str> = built
        .topics
        .iter()
        .filter_map(|t| t.title.as_deref())
        .collect();
    assert_eq!(titles, ["pg", "redis"]);
    let subject_of = |built: &Built, chat: &str| {
        built
            .placements
            .iter()
            .find(|(key, ..)| key.chat_id == chat)
            .map(|(_, id, _)| id.clone())
            .unwrap()
    };
    assert_eq!(subject_of(&built, "chat-0"), subject_of(&built, "chat-2"));
    assert_ne!(subject_of(&built, "chat-0"), subject_of(&built, "chat-3"));
    assert!(
        built
            .topics
            .iter()
            .all(|t| t.level == 0 && t.parent_id.is_none())
    );

    let placed: Vec<Phrase> = phrases
        .iter()
        .map(|phrase| Phrase {
            previous: Some(subject_of(&built, &phrase.key.chat_id)),
            ..phrase.clone()
        })
        .collect();
    let again = run(&Cell::new(0), &placed, &built.topics).await;
    let ids = |built: &Built| {
        built
            .topics
            .iter()
            .map(|t| t.id.clone())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(ids(&again), ids(&built));

    // A spelling alone is its own subject, named as written, unasked.
    let alone = Cell::new(0);
    let single = run(&alone, &[mention(9, "SQLite", 2)], &[]).await;
    assert_eq!(alone.get(), 0);
    assert_eq!(single.topics[0].title.as_deref(), Some("SQLite"));
}
