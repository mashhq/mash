//! Counts from the calling machine, with metadata for the matching chats.
use super::{Activity, Context, LISTED, Reader, catalogue, history, parse};
use mash_storage::{
    chat_catalog,
    history_query::{self, GroupBy, Target},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
};

#[derive(serde::Deserialize)]
struct Count {
    group_key: String,
    count: u64,
}

#[derive(serde::Deserialize)]
struct Counts {
    rows: Vec<Count>,
}

async fn placed(
    context: &Context,
    counts: &[Count],
    after: i64,
) -> Result<HashMap<String, chat_catalog::Chat>, String> {
    let wanted: HashSet<_> = counts
        .iter()
        .map(|count| count.group_key.as_str())
        .collect();
    let mut known = HashMap::new();
    for since in [Some(after), None] {
        let mut offset = 0;
        while offset < 4_000 && known.len() < wanted.len() {
            let page = catalogue::list(
                context,
                chat_catalog::Request {
                    limit: 100,
                    offset,
                    node: vec![context.identity.node_id.clone()],
                    after: since,
                    ..Default::default()
                },
            )
            .await?;
            for chat in page.chats {
                if wanted.contains(chat.chat_id.as_str()) {
                    known.insert(chat.chat_id.clone(), chat);
                }
            }
            let Some(next) = page.next_offset.filter(|next| *next > offset) else {
                break;
            };
            offset = next;
        }
    }
    Ok(known)
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Activity = parse(arguments)?;
    let to = input.to.as_deref().unwrap_or(&input.from);
    let period = reader.period(Some(&input.from), Some(to))?;
    let (Some(after), Some(before)) = (period.after, period.before) else {
        return Err("Give the first day of the period.".to_owned());
    };
    let counted = history(
        context,
        None,
        history_query::Request {
            target: Target::Messages,
            filter: history_query::Filter {
                since: Some(after * 1000),
                until: Some(before * 1000),
                ..Default::default()
            },
            group_by: Some(GroupBy::Chat),
            order: None,
            descending: false,
            limit: 1_000,
        },
    )
    .await?;
    let Counts { rows: mut counts } = serde_json::from_value(counted)
        .map_err(|_| "Mash could not read the activity counts.".to_owned())?;
    if counts.is_empty() {
        return Ok("No chat from this machine has messages in that period.".to_owned());
    }
    counts.sort_by_key(|count| std::cmp::Reverse(count.count));
    let known = placed(context, &counts, after).await?;
    let mut agents = BTreeMap::<&str, usize>::new();
    let mut projects = BTreeMap::<&str, usize>::new();
    for chat in known.values() {
        *agents.entry(chat.provider.as_str()).or_default() += 1;
        *projects
            .entry(catalogue::project(&chat.metadata))
            .or_default() += 1;
    }
    let extent = if counts.len() == 1_000 {
        "At least "
    } else {
        ""
    };
    let mut shown = format!(
        "{extent}{} chats from this machine had messages from {} to {} (the reader's clock).\nChats by agent: {}.\nChats by project: {}.\nBusiest first; \"then\" is the number of messages in the period, tool activity included:\n",
        counts.len(),
        input.from.trim(),
        to.trim(),
        tally(agents),
        tally(projects),
    );
    if known.len() < counts.len() {
        let _ = writeln!(
            shown,
            "The breakdowns leave out {} chats whose agent and project could not be read.",
            counts.len() - known.len()
        );
    }
    if counts.len() == 1_000 {
        shown.push_str(
            "This period could contain more chats. Narrow the period for a complete breakdown.\n",
        );
    }
    for item in counts.iter().take(LISTED) {
        if let Some(chat) = known.get(&item.group_key) {
            let label = catalogue::show_chat(reader, chat);
            let _ = writeln!(shown, "{label} | then {} messages", item.count);
        } else {
            let _ = writeln!(
                shown,
                "chat_id={} | then {} messages",
                item.group_key, item.count
            );
        }
    }
    if counts.len() > LISTED {
        let _ = writeln!(
            shown,
            "{} other counted chats are omitted.",
            counts.len() - LISTED
        );
    }
    Ok(shown)
}

fn tally(counts: BTreeMap<&str, usize>) -> String {
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, chats)| std::cmp::Reverse(*chats));
    counts
        .iter()
        .take(12)
        .map(|(name, chats)| format!("{} {chats}", mash_model::redaction::Policy::ON.text(name)))
        .collect::<Vec<_>>()
        .join(", ")
}
