//! Generated chats: chapters always partition the chat within the caps.
use super::tests::Chat;
use super::{Unit, detect};
use proptest::prelude::*;

/// One generated turn: its subject, whether it has vectors, whether the
/// person only confirmed, how long they were away before it, and whether a
/// notification followed it.
type Step = (usize, bool, bool, i64, bool);

fn chat(steps: &[Step]) -> Chat {
    let mut chat = Chat::default();
    for &(subject, vectors, confirmation, away, notified) in steps {
        chat.wait(away * 60 * 60 * 1000);
        let request = if confirmation {
            "yes"
        } else {
            "please change this part of it"
        };
        chat.turn(request, vectors.then_some(subject));
        if notified {
            chat.notification();
        }
    }
    chat
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn chapters_partition_the_chat_within_the_caps(
        steps in proptest::collection::vec((0..4_usize, any::<bool>(), proptest::bool::weighted(0.2), 0..6_i64, proptest::bool::weighted(0.2)), 0..60)
    ) {
        let chat = chat(&steps);
        let outline = detect(&chat.messages);
        prop_assert_eq!(&outline, &detect(&chat.messages), "the same chat gets the same chapters");
        if outline.chapters.is_empty() {
            return Ok(());
        }
        prop_assert_eq!(outline.unit, Unit::Turns);
        prop_assert!(steps.len() >= 12);
        prop_assert!(outline.chapters.len() >= 2);
        prop_assert!(outline.chapters.len() <= (steps.len() / 4).min(20));
        let mut next = 0;
        let mut turns = 0;
        for chapter in &outline.chapters {
            prop_assert_eq!(chapter.first, next);
            prop_assert!(chapter.last >= chapter.first);
            let held = chapter.turns.unwrap_or_default();
            prop_assert!(held >= 2);
            turns += held;
            if let Some(opening) = chapter.opening {
                prop_assert!(opening >= chapter.first && opening <= chapter.last);
            }
            next = chapter.last + 1;
        }
        prop_assert_eq!(next, chat.messages.len());
        prop_assert_eq!(turns, steps.len());
    }
}
