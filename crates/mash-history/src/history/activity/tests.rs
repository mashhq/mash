use super::rules::{IDLE_MS, Kind, Message, Run, Session, Span, sessions, spans};

const MINUTE: i64 = 60_000;

fn message(id: &'static str, ordinal: i64, at: Option<i64>, prompt: bool) -> Message<'static> {
    Message {
        id,
        ordinal,
        created_at: at,
        prompt,
        turn: Some(if prompt { id } else { "t" }),
    }
}

#[test]
fn a_gap_longer_than_the_idle_time_starts_a_session_and_one_equal_to_it_does_not() {
    let messages = [
        message("p1", 0, Some(0), true),
        message("a1", 1, Some(IDLE_MS), false),
        // Undated messages belong to no session.
        message("u", 2, None, false),
        message("p2", 3, Some(2 * IDLE_MS + 1), true),
        // Equal times keep the chat's order.
        message("a2", 5, Some(2 * IDLE_MS + 1), false),
        message("a3", 4, Some(2 * IDLE_MS + 1), false),
    ];
    let runs = [
        Run {
            message: Some("a1"),
            interval: Some((10 * MINUTE, 20 * MINUTE)),
        },
        Run {
            message: Some("a1"),
            interval: Some((15 * MINUTE, 25 * MINUTE)),
        },
        // A call outside every session's messages still counts for busy
        // time where it overlaps one.
        Run {
            message: Some("u"),
            interval: Some((2 * IDLE_MS, 2 * IDLE_MS + 1)),
        },
    ];
    assert_eq!(
        sessions(&messages, &runs),
        vec![
            Session {
                id: "p1".into(),
                ordinal: 1,
                started_at: 0,
                ended_at: IDLE_MS,
                active_ms: IDLE_MS,
                busy_ms: 15 * MINUTE,
                messages: 2,
                turns: 2,
                tool_calls: 2,
            },
            Session {
                id: "p2".into(),
                ordinal: 2,
                started_at: 2 * IDLE_MS + 1,
                ended_at: 2 * IDLE_MS + 1,
                active_ms: 0,
                busy_ms: 0,
                messages: 3,
                turns: 2,
                tool_calls: 0,
            },
        ]
    );
}

#[test]
fn spans_merge_overlaps_of_one_kind_and_stop_at_an_idle_gap() {
    let messages = [
        message("p1", 0, Some(0), true),
        message("a1", 1, Some(5 * MINUTE), false),
        message("a2", 2, Some(8 * MINUTE), false),
        // The person reads for two minutes, then asks again.
        message("p2", 3, Some(10 * MINUTE), true),
        message("a3", 4, Some(12 * MINUTE), false),
        // An answer after a long silence opens nothing for the old prompt.
        message("a4", 5, Some(12 * MINUTE + IDLE_MS + 1), false),
        // A prompt with no answer is no agent time.
        message("p3", 6, Some(13 * MINUTE + IDLE_MS + 1), true),
    ];
    let runs = [
        Run {
            message: Some("a1"),
            interval: Some((MINUTE, 3 * MINUTE)),
        },
        Run {
            message: Some("a1"),
            interval: Some((3 * MINUTE, 4 * MINUTE)),
        },
        Run {
            message: Some("a3"),
            interval: None,
        },
    ];
    assert_eq!(
        spans(&messages, &runs),
        vec![
            Span {
                kind: Kind::Tool,
                started_at: MINUTE,
                ended_at: 4 * MINUTE,
                items: 2,
            },
            Span {
                kind: Kind::Agent,
                started_at: 0,
                ended_at: 8 * MINUTE,
                items: 1,
            },
            Span {
                kind: Kind::Agent,
                started_at: 10 * MINUTE,
                ended_at: 12 * MINUTE,
                items: 1,
            },
            Span {
                kind: Kind::Person,
                started_at: 8 * MINUTE,
                ended_at: 10 * MINUTE,
                items: 1,
            },
            Span {
                kind: Kind::Person,
                started_at: 12 * MINUTE + IDLE_MS + 1,
                ended_at: 13 * MINUTE + IDLE_MS + 1,
                items: 1,
            },
        ]
    );
}
