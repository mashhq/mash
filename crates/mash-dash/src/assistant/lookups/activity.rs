//! Machine-scoped activity counts and their matching chat metadata.
use super::{
    Activity, Dash, LISTED, Reader, chat_line, console, pages, parse, project, rows, text,
};
use futures_util::TryStreamExt;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// Every chat with messages in a period. A chat that ran for days is found
/// by the messages it had then, not by when it was last touched.
/// The chats a period's counts name, with their agent and project.
async fn placed(
    state: &Dash,
    node: &str,
    counts: &[(String, u64)],
    after: i64,
) -> Result<std::collections::HashMap<String, Value>, String> {
    let wanted: std::collections::HashSet<&str> =
        counts.iter().map(|(id, _)| id.as_str()).collect();
    let mut known = std::collections::HashMap::new();
    // Chats listed as active since the period began come first. A chat that
    // began long before may not be among them, so the rest are looked for in
    // the whole list: the breakdown below must cover every chat counted.
    for since in [Some(after), None] {
        let mut request = json!({"limit": 100, "node": [node]});
        if let Some(since) = since {
            request["after"] = json!(since);
        }
        let mut listed = std::pin::pin!(pages(state, "list_chats", request, "chats", 4_000));
        while known.len() < counts.len() {
            let Some(page) = listed.try_next().await? else {
                break;
            };
            for chat in page {
                if wanted.contains(text(&chat, "chat_id")) {
                    known.insert(text(&chat, "chat_id").to_owned(), chat);
                }
            }
        }
    }
    Ok(known)
}

pub(super) async fn run(
    state: &Dash,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Activity = parse(arguments)?;
    let to = input.to.as_deref().unwrap_or(&input.from);
    let period = reader.period(Some(&input.from), Some(to))?;
    let (Some(after), Some(before)) = (period.after, period.before) else {
        return Err("Give the first day of the period.".to_owned());
    };
    let counted = console(
        state,
        "query_history",
        json!({"request": {
            "target": "messages",
            "filter": {"since": after * 1000, "until": before * 1000},
            "group_by": "chat",
            "limit": 1000,
        }}),
    )
    .await?;
    let mut counts: Vec<(String, u64)> = rows(&counted, "rows")
        .iter()
        .map(|row| {
            (
                text(row, "group_key").to_owned(),
                row["count"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    if counts.is_empty() {
        return Ok("No chat from this machine has messages in that period.".to_owned());
    }
    counts.sort_by_key(|left| std::cmp::Reverse(left.1));
    // A chat with messages in the period was last active in or after it.
    let known = placed(state, &reader.node, &counts, after).await?;
    let unplaced = counts.len() - known.len().min(counts.len());
    let mut agents = std::collections::BTreeMap::<String, usize>::new();
    let mut projects = std::collections::BTreeMap::<String, usize>::new();
    for (id, _) in &counts {
        if let Some(chat) = known.get(id) {
            *agents.entry(text(chat, "provider").to_owned()).or_default() += 1;
            *projects.entry(project(chat).to_owned()).or_default() += 1;
        }
    }
    let tally = |counted: std::collections::BTreeMap<String, usize>| {
        let mut counted: Vec<_> = counted.into_iter().collect();
        counted.sort_by_key(|left| std::cmp::Reverse(left.1));
        counted
            .iter()
            .take(12)
            .map(|(name, chats)| format!("{name} {chats}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut shown = format!(
        "{} chats from this machine had messages from {} to {} (the reader's clock).\nChats by agent: {}.\nChats by project: {}.\nBusiest first; \"then\" is the number of messages in the period, tool activity included:\n",
        counts.len(),
        input.from.trim(),
        to.trim(),
        tally(agents),
        tally(projects),
    );
    if unplaced > 0 {
        let _ = writeln!(
            shown,
            "The two breakdowns leave out {unplaced} chats whose agent and project could not be read; say so if you give them."
        );
    }
    for (id, count) in counts.iter().take(LISTED) {
        match known.get(id) {
            Some(chat) => {
                let _ = writeln!(shown, "{} | then {count} messages", chat_line(reader, chat));
            }
            None => {
                let _ = writeln!(shown, "chat_id={id} | then {count} messages");
            }
        }
    }
    if counts.len() > LISTED {
        let _ = writeln!(
            shown,
            "The other {} chats had fewer messages each and are not listed.",
            counts.len() - LISTED
        );
    }
    Ok(shown)
}
