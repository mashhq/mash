//! Counts from the calling machine, with metadata for the matching chats.
use super::{Activity, Context, LISTED, Reader, catalogue, history, line, parse, read_error};
use mash_model::redaction::Policy;
use mash_protocol::analytics::{Limits, Query, QueryScope, Scalar};
use mash_storage::{
    chat_catalog,
    history_query::{self, GroupBy, Target},
    projects::Key,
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
    #[serde(default)]
    truncated: bool,
}

async fn placed(
    context: &Context,
    counts: &[Count],
    after: i64,
    project: Option<&str>,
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
                    project: project.map_or_else(Vec::new, |value| vec![value.to_owned()]),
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

async fn project_counts(
    context: &Context,
    project: &str,
    after: i64,
    before: i64,
) -> Result<Counts, String> {
    let mut selection = QueryScope {
        start: Some(after),
        end: Some(before),
        ..QueryScope::default()
    };
    let mut parameters = BTreeMap::new();
    let filter = if let Some(folder) = mash_model::project::folder(project) {
        selection.projects = Some(vec![folder]);
        ""
    } else if let Some(key) = Key::of_label(project) {
        let resolver = context
            .app
            .store
            .history()
            .project_resolver(&context.identity.group_id)
            .await
            .map_err(super::lookup_error)?;
        selection.projects = Some(vec![resolver.reference(&key).key]);
        ""
    } else {
        parameters.insert("project".into(), Scalar::Text(project.into()));
        "WHERE chat_id IN (SELECT id FROM chats WHERE lower(project_name) = lower($project))"
    };
    let query = Query {
        sql: format!(
            "SELECT chat_id, count(*) FROM messages {filter} GROUP BY chat_id ORDER BY count(*) DESC, chat_id"
        ),
        nodes: Some(vec![context.identity.node_id.clone()]),
        selection: Some(selection),
        parameters,
        limits: Limits {
            max_rows: 1_000,
            max_bytes: 256_000,
            timeout_ms: 8_000,
        },
    };
    let result = crate::analytics::query_data(
        &context.app,
        &context.identity,
        None,
        context.asking.clone(),
        &query,
    )
    .await
    .map_err(read_error)?;
    let rows = result
        .rows
        .into_iter()
        .map(|row| match row.as_slice() {
            [Scalar::Text(chat), Scalar::Integer(count)] => u64::try_from(*count)
                .map(|count| Count {
                    group_key: chat.clone(),
                    count,
                })
                .map_err(|_| "Mash could not read the project activity counts.".to_owned()),
            _ => Err("Mash could not read the project activity counts.".to_owned()),
        })
        .collect::<Result<_, _>>()?;
    Ok(Counts {
        rows,
        truncated: result.truncated,
    })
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
    let project = super::given(input.project);
    let counted = if let Some(project) = &project {
        project_counts(context, project, after * 1000, before * 1000).await?
    } else {
        let rows = history(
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
        serde_json::from_value(rows)
            .map_err(|_| "Mash could not read the activity counts.".to_owned())?
    };
    let Counts {
        rows: mut counts,
        truncated,
    } = counted;
    let selection = project.as_ref().map_or_else(
        || "on this machine".to_owned(),
        |project| {
            format!(
                "on this machine in project {}",
                line(&Policy::ON.text(project), 180)
            )
        },
    );
    if counts.is_empty() {
        return Ok(format!("No chat {selection} has messages in that period."));
    }
    counts.sort_by_key(|count| std::cmp::Reverse(count.count));
    let known = placed(context, &counts, after, project.as_deref()).await?;
    let mut agents = BTreeMap::<&str, usize>::new();
    let mut projects = BTreeMap::<&str, usize>::new();
    for chat in known.values() {
        *agents.entry(chat.provider.as_str()).or_default() += 1;
        *projects
            .entry(catalogue::project(&chat.metadata))
            .or_default() += 1;
    }
    let bounded = truncated || counts.len() == 1_000;
    let extent = if bounded { "At least " } else { "" };
    let mut shown = format!(
        "{extent}{} chats {selection} had messages from {} to {} (the reader's clock).\nChats by agent: {}.\nChats by project: {}.\nBusiest first; \"then\" is the number of messages in the period, tool activity included:\n",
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
    if bounded {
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
