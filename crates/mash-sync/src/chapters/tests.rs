//! The tuned rules on made-up chats.
use super::{Boundary, Message, Outline, Unit, detect, quote, substantive};
use crate::role::Role;

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;

/// A made-up chat written turn by turn.
#[derive(Default)]
pub(super) struct Chat {
    pub messages: Vec<Message>,
    turns: usize,
    clock: i64,
}

/// A direction for subject `topic`, nudged a little by `seed` so no two
/// turns are identical.
pub(super) fn topic(topic: usize, seed: usize) -> Vec<f64> {
    let mut vector = vec![0.05; 6];
    vector[topic % 6] = 1.0;
    #[expect(clippy::cast_precision_loss, reason = "small test seeds")]
    let nudge = (seed % 7) as f64 * 0.01;
    vector[(topic + 1) % 6] += nudge;
    vector
}

impl Chat {
    fn push(&mut self, role: Role, person: bool, text: &str, vector: Option<Vec<f64>>) {
        self.clock += MINUTE;
        let ordinal = i64::try_from(self.messages.len()).unwrap();
        self.messages.push(Message {
            id: format!("m{ordinal}"),
            ordinal,
            role,
            person,
            dialogue: true,
            text: if person {
                text.to_owned()
            } else {
                String::new()
            },
            created_at: Some(self.clock),
            turn: Some(format!("t{}", self.turns)),
            parent: None,
            vector,
        });
    }

    /// A turn the person started, answered once, on subject `subject`.
    pub fn turn(&mut self, request: &str, subject: Option<usize>) -> &mut Self {
        self.turns += 1;
        let seed = self.turns;
        self.push(Role::User, true, request, subject.map(|s| topic(s, seed)));
        self.push(
            Role::Assistant,
            false,
            "",
            subject.map(|s| topic(s, seed + 3)),
        );
        self
    }

    /// A turn nobody typed: a background task reporting back.
    pub fn notification(&mut self) -> &mut Self {
        self.turns += 1;
        self.push(Role::User, false, "", None);
        self.push(Role::Assistant, false, "", None);
        self
    }

    pub fn wait(&mut self, millis: i64) -> &mut Self {
        self.clock += millis;
        self
    }

    /// `count` turns on `subject`, each asking something substantive.
    pub fn subject(&mut self, subject: usize, count: usize) -> &mut Self {
        for index in 0..count {
            self.turn(
                &format!("please look at part {index} of subject {subject}"),
                Some(subject),
            );
        }
        self
    }
}

fn starts(outline: &Outline) -> Vec<usize> {
    outline
        .chapters
        .iter()
        .map(|chapter| chapter.first)
        .collect()
}

#[test]
fn a_chat_under_twelve_turns_has_no_chapters() {
    let mut chat = Chat::default();
    chat.subject(0, 5).subject(1, 6);
    let outline = detect(&chat.messages);
    assert!(!outline.eligible && outline.chapters.is_empty());
}

#[test]
fn a_change_of_subject_starts_a_chapter_quoting_its_first_request() {
    let mut chat = Chat::default();
    chat.subject(0, 8)
        .turn("now set up the release workflow for tags", Some(1))
        .subject(1, 7);
    let outline = detect(&chat.messages);
    assert_eq!(outline.unit, Unit::Turns);
    assert_eq!(starts(&outline), vec![0, 16]);
    let second = &outline.chapters[1];
    assert_eq!(second.boundary, Boundary::Shift);
    assert_eq!(second.turns, Some(8));
    assert_eq!(second.opening, Some(16));
    assert_eq!(outline.chapters[0].last, 15);
    assert_eq!(second.last, chat.messages.len() - 1);
}

#[test]
fn without_vectors_only_long_pauses_divide_a_chat() {
    let mut chat = Chat::default();
    for index in 0..7 {
        chat.turn(&format!("first stretch request number {index}"), None);
    }
    chat.wait(5 * HOUR);
    for index in 0..7 {
        chat.turn(&format!("second stretch request number {index}"), None);
    }
    let outline = detect(&chat.messages);
    assert_eq!(starts(&outline), vec![0, 14]);
    assert_eq!(outline.chapters[1].boundary, Boundary::Pause);
}

#[test]
fn a_pause_under_four_hours_is_not_a_break_on_its_own() {
    let mut chat = Chat::default();
    for index in 0..7 {
        chat.turn(&format!("first stretch request number {index}"), None);
    }
    chat.wait(3 * HOUR);
    for index in 0..7 {
        chat.turn(&format!("second stretch request number {index}"), None);
    }
    assert_eq!(detect(&chat.messages).chapters, vec![]);
}

#[test]
fn turns_nobody_typed_fold_into_the_turn_before_and_cannot_hide_a_pause() {
    let mut chat = Chat::default();
    for index in 0..7 {
        chat.turn(&format!("first stretch request number {index}"), None);
    }
    // Notifications arrive every hour while the person is away.
    for _ in 0..5 {
        chat.wait(HOUR).notification();
    }
    for index in 0..7 {
        chat.turn(&format!("second stretch request number {index}"), None);
    }
    let outline = detect(&chat.messages);
    assert_eq!(outline.chapters.len(), 2);
    assert_eq!(outline.chapters[1].boundary, Boundary::Pause);
    // The notifications stay in the first chapter's last turn.
    assert_eq!(outline.chapters[0].turns, Some(7));
    assert_eq!(outline.chapters[1].first, 24);
}

#[test]
fn folded_turns_do_not_count_towards_the_twelve() {
    let mut chat = Chat::default();
    for index in 0..8 {
        chat.turn(&format!("request number {index} about the thing"), None);
        chat.notification();
    }
    chat.wait(6 * HOUR).subject(0, 3);
    assert_eq!(detect(&chat.messages).chapters, vec![]);
}

#[test]
fn a_confirmation_never_starts_a_chapter_by_a_dip() {
    let mut chat = Chat::default();
    chat.subject(0, 8).turn("yes", Some(1)).subject(1, 7);
    let found = starts(&detect(&chat.messages));
    // The subject changes at the "yes", but the chapter starts a turn later.
    assert!(found.contains(&18) && !found.contains(&16), "{found:?}");
    // A pause may still start one there.
    let mut chat = Chat::default();
    for index in 0..8 {
        chat.turn(&format!("first stretch request number {index}"), None);
    }
    chat.wait(5 * HOUR).turn("ok", None);
    for index in 0..7 {
        chat.turn(&format!("second stretch request number {index}"), None);
    }
    let outline = detect(&chat.messages);
    assert_eq!(starts(&outline), vec![0, 16]);
    assert_eq!(outline.chapters[1].boundary, Boundary::Pause);
    assert_eq!(
        outline.chapters[1].opening,
        Some(18),
        "the quote skips the confirmation"
    );
}

#[test]
fn chapters_are_capped_at_one_per_four_turns_and_hold_two_turns_each() {
    let mut chat = Chat::default();
    for subject in 0..16 {
        chat.turn(
            &format!("tell me about the {subject} subject now"),
            Some(subject),
        );
    }
    let outline = detect(&chat.messages);
    assert!(outline.chapters.len() <= 4, "{:?}", starts(&outline));
    assert!(
        outline
            .chapters
            .iter()
            .all(|chapter| chapter.turns >= Some(2))
    );
}

#[test]
fn the_cap_keeps_the_longest_pauses() {
    let mut chat = Chat::default();
    // Twelve turns allow three chapters: two breaks among three pauses.
    for (index, pause) in [0, 0, 0, 5, 0, 0, 7, 0, 0, 6, 0, 0].into_iter().enumerate() {
        chat.wait(pause * HOUR)
            .turn(&format!("request number {index} about it"), None);
    }
    let outline = detect(&chat.messages);
    assert_eq!(starts(&outline), vec![0, 12, 18]);
}

#[test]
fn equal_pauses_are_kept_in_chat_order() {
    let mut chat = Chat::default();
    for (index, pause) in [0, 0, 0, 5, 0, 0, 5, 0, 0, 5, 0, 0].into_iter().enumerate() {
        chat.wait(pause * HOUR)
            .turn(&format!("request number {index} about it"), None);
    }
    // Twelve turns allow two breaks: the first two of three equal pauses.
    assert_eq!(starts(&detect(&chat.messages)), vec![0, 6, 12]);
}

#[test]
fn one_long_agent_run_is_divided_by_its_messages_without_names() {
    let mut chat = Chat::default();
    chat.turn("migrate the parser and keep the tests green", Some(0));
    for index in 0..40 {
        let subject = usize::from(index >= 20) + 2;
        chat.push(Role::Assistant, false, "", Some(topic(subject, index)));
    }
    let outline = detect(&chat.messages);
    assert_eq!(outline.unit, Unit::Messages);
    // At most one chapter per fifteen messages.
    assert_eq!(starts(&outline), vec![0, 22]);
    assert!(
        outline
            .chapters
            .iter()
            .all(|chapter| chapter.opening.is_none() && chapter.turns.is_none())
    );
}

#[test]
fn a_long_run_without_vectors_has_no_chapters() {
    let mut chat = Chat::default();
    chat.turn("migrate the parser and keep the tests green", None);
    for _ in 0..40 {
        chat.push(Role::Assistant, false, "", None);
    }
    let outline = detect(&chat.messages);
    assert_eq!(
        (outline.unit, outline.eligible, outline.chapters),
        (Unit::Messages, true, vec![])
    );
}

#[test]
fn the_same_chat_always_gets_the_same_chapters() {
    let mut chat = Chat::default();
    for index in 0..30 {
        chat.turn(
            &format!("tell me about the {index} subject now"),
            Some(index % 3),
        );
    }
    assert_eq!(detect(&chat.messages), detect(&chat.messages));
}

#[test]
fn confirmations_and_echoes_are_not_substantive() {
    for text in [
        "yes",
        "Yes, add icons",
        "ok sounds good thanks",
        "yaaa do it now",
        "go ahead",
        "continue",
        "/loop 5m keep going",
        "CronDelete abc123",
        "Keep one-command setup (recommended)",
        "it was : 0f4e2c1a-6d1b-4c55-9f3e-6e2d8a7b9c10",
        "fix the tests",
    ] {
        assert!(!substantive(text), "{text:?}");
    }
    for text in [
        "do we have cargo deny installed in this repo?",
        "why does validation take so long nowadays",
        "/goal make the dashboard faster on phones",
        "yesterday's deploy broke the dashboard login",
        "okayish idea but rename it please",
    ] {
        assert!(substantive(text), "{text:?}");
    }
}

#[test]
fn quotes_are_masked_whole_then_cut_at_a_word() {
    let unmasked = |text: &str| text.to_owned();
    assert_eq!(
        quote("  why does\nvalidation   take so long ", unmasked).as_deref(),
        Some("why does validation take so long")
    );
    let long = "please look into the reason the dashboard renders the transcript twice when opened from search";
    let cut = quote(long, unmasked).unwrap();
    assert_eq!(
        cut,
        "please look into the reason the dashboard renders the transcript twice…"
    );
    assert!(cut.chars().count() <= 71);
    assert_eq!(
        quote("/goal ship chapters", unmasked).as_deref(),
        Some("ship chapters")
    );
    assert_eq!(
        quote(
            "resume session 0f4e2c1a6d1b4c559f3e6e2d8a7b9c10aa please",
            unmasked
        )
        .as_deref(),
        Some("resume session … please")
    );
    // The secret straddles the cut: masking sees it whole first.
    let secret = format!(
        "use the key sk-{} to call the reranking worker from Xenia",
        "x".repeat(60)
    );
    let mask = |text: &str| text.replace(&format!("sk-{}", "x".repeat(60)), "[REDACTED]");
    let named = quote(&secret, mask).unwrap();
    assert_eq!(
        named,
        "use the key [REDACTED] to call the reranking worker from Xenia"
    );
    assert_eq!(quote("   ", unmasked), None);
}

#[test]
fn the_first_chapter_may_quote_the_chats_first_message() {
    let mut chat = Chat::default();
    chat.subject(0, 8).subject(1, 8);
    let outline = detect(&chat.messages);
    assert_eq!(outline.chapters[0].opening, Some(0));
}

#[test]
fn a_message_without_a_turn_joins_its_parents_turn() {
    let mut chat = Chat::default();
    chat.turn("first request about the parser", None)
        .turn("second request about the parser", None);
    let mut late = chat.messages[1].clone();
    late.id = "late".into();
    late.ordinal = 4;
    late.turn = None;
    late.parent = Some("m1".into());
    late.created_at = Some(10 * HOUR);
    chat.messages.push(late.clone());
    // Without a parent it follows the message before it.
    late.id = "loose".into();
    late.ordinal = 5;
    late.parent = None;
    late.created_at = Some(11 * HOUR);
    chat.messages.push(late);
    let units = super::units::turns(&chat.messages);
    assert_eq!(units.len(), 2);
    assert_eq!(units[0].end, Some(11 * HOUR));
    assert_eq!(units[1].end, Some(4 * MINUTE));
}
