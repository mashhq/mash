//! Working sessions and activity spans from one chat's messages and tool
//! runs: pure functions, so a write and a re-derivation agree.
//!
//! A session is a run of the chat's dated messages with no gap longer than
//! [`IDLE_MS`], the builder's default idle time, ordered by time and then by
//! place in the chat. A stored session belongs to whichever period its start
//! falls in.
//!
//! Spans are a chat's busy time with each kind's overlaps merged:
//! `tool` while a tool call ran; `agent` from a prompt the person wrote to
//! the agent's last message before the next prompt; `person` from that last
//! message to the next prompt. Agent and person spans never cross a gap
//! longer than the idle time; a tool span may.
use std::collections::{HashMap, HashSet};

/// The idle time that ends a session, in milliseconds: 30 minutes.
pub(super) const IDLE_MS: i64 = 30 * 60 * 1000;

/// What the rules read of one message.
pub(super) struct Message<'a> {
    pub id: &'a str,
    pub ordinal: i64,
    pub created_at: Option<i64>,
    /// A prompt: a user-role message with dialogue that the person wrote.
    pub prompt: bool,
    pub turn: Option<&'a str>,
}

/// One tool row: the message that places it, and when it ran.
pub(super) struct Run<'a> {
    pub message: Option<&'a str>,
    pub interval: Option<(i64, i64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) struct Session {
    /// The session's first message.
    pub id: String,
    pub ordinal: i64,
    pub started_at: i64,
    pub ended_at: i64,
    /// From first to last message: time in the session.
    pub active_ms: i64,
    /// Time in the session when a tool call was running.
    pub busy_ms: i64,
    pub messages: i64,
    pub turns: i64,
    pub tool_calls: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Tool,
    Agent,
    Person,
}

impl Kind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Agent => "agent",
            Self::Person => "person",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Span {
    pub kind: Kind,
    pub started_at: i64,
    pub ended_at: i64,
    /// How many tool calls, prompts or replies it merges.
    pub items: i64,
}

/// The chat's dated messages in session order.
fn dated<'a>(messages: &'a [Message<'a>]) -> Vec<&'a Message<'a>> {
    let mut dated: Vec<_> = messages
        .iter()
        .filter(|message| message.created_at.is_some())
        .collect();
    dated.sort_by_key(|message| (message.created_at, message.ordinal));
    dated
}

/// Merge intervals of one kind, each counting one item.
fn merged(kind: Kind, mut intervals: Vec<(i64, i64)>) -> Vec<Span> {
    intervals.sort_unstable();
    let mut spans: Vec<Span> = Vec::new();
    for (start, end) in intervals {
        match spans.last_mut() {
            Some(last) if start <= last.ended_at => {
                last.ended_at = last.ended_at.max(end);
                last.items += 1;
            }
            _ => spans.push(Span {
                kind,
                started_at: start,
                ended_at: end,
                items: 1,
            }),
        }
    }
    spans
}

pub(super) fn sessions(messages: &[Message<'_>], runs: &[Run<'_>]) -> Vec<Session> {
    let dated = dated(messages);
    let mut members: Vec<Vec<&Message<'_>>> = Vec::new();
    let mut previous: Option<i64> = None;
    for message in dated {
        let at = message.created_at.unwrap_or_default();
        match (members.last_mut(), previous) {
            (Some(current), Some(before)) if at.saturating_sub(before) <= IDLE_MS => {
                current.push(message);
            }
            _ => members.push(vec![message]),
        }
        previous = Some(at);
    }
    let session_of: HashMap<&str, usize> = members
        .iter()
        .enumerate()
        .flat_map(|(index, session)| session.iter().map(move |message| (message.id, index)))
        .collect();
    let mut calls = vec![0_i64; members.len()];
    for run in runs {
        if let Some(index) = run.message.and_then(|id| session_of.get(id)) {
            calls[*index] += 1;
        }
    }
    let busy = merged(
        Kind::Tool,
        runs.iter().filter_map(|run| run.interval).collect(),
    );
    members
        .iter()
        .zip(calls)
        .enumerate()
        .map(|(index, (session, tool_calls))| {
            let started_at = session[0].created_at.unwrap_or_default();
            let ended_at = session[session.len() - 1].created_at.unwrap_or_default();
            let turns: HashSet<&str> = session.iter().filter_map(|message| message.turn).collect();
            Session {
                id: session[0].id.to_owned(),
                ordinal: i64::try_from(index).unwrap_or(i64::MAX - 1) + 1,
                started_at,
                ended_at,
                active_ms: ended_at - started_at,
                busy_ms: busy
                    .iter()
                    .map(|span| {
                        (span.ended_at.min(ended_at) - span.started_at.max(started_at)).max(0)
                    })
                    .sum(),
                messages: i64::try_from(session.len()).unwrap_or(i64::MAX),
                turns: i64::try_from(turns.len()).unwrap_or(i64::MAX),
                tool_calls,
            }
        })
        .collect()
}

pub(super) fn spans(messages: &[Message<'_>], runs: &[Run<'_>]) -> Vec<Span> {
    let mut agent = Vec::new();
    let mut person = Vec::new();
    // The open prompt's time, and the last reply to it so far.
    let mut prompt: Option<(i64, Option<i64>)> = None;
    let mut previous: Option<i64> = None;
    for message in dated(messages) {
        let at = message.created_at.unwrap_or_default();
        if previous.is_some_and(|before| at.saturating_sub(before) > IDLE_MS)
            && let Some((start, Some(end))) = prompt.take()
        {
            agent.push((start, end));
        }
        if message.prompt {
            if let Some((start, Some(end))) = prompt.take() {
                agent.push((start, end));
            }
            // From the agent's last message before it, within the idle time.
            if let Some(before) = previous.filter(|before| at.saturating_sub(*before) <= IDLE_MS) {
                person.push((before, at));
            }
            prompt = Some((at, None));
        } else if let Some((_, reply)) = &mut prompt {
            *reply = Some(at);
        }
        previous = Some(at);
    }
    if let Some((start, Some(end))) = prompt {
        agent.push((start, end));
    }
    let keep = |intervals: Vec<(i64, i64)>| {
        intervals
            .into_iter()
            .filter(|(start, end)| end > start)
            .collect::<Vec<_>>()
    };
    let mut spans = merged(
        Kind::Tool,
        runs.iter().filter_map(|run| run.interval).collect(),
    );
    spans.extend(merged(Kind::Agent, keep(agent)));
    spans.extend(merged(Kind::Person, keep(person)));
    spans
}
