//! Read-only reference coverage measurement through the ordinary service client.
//! Prints counts only. No raw history, identifiers, paths or titles leave memory.
use mash_model::{AppError, references};
use mash_sync::{
    history::analytics,
    shared::{client, protocol::ChatPage},
};
use std::collections::{BTreeMap, BTreeSet};

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        // Even a configuration error can contain a path. Only its kind leaves.
        eprintln!("measurement failed: {:?}", error.error.kind);
        std::process::exit(1);
    }
}

async fn run() -> Result<(), AppError> {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let config = mash_search::config::load(path.as_deref())?;
    let config = config
        .shared
        .as_ref()
        .ok_or_else(|| AppError::configuration("service required"))?;
    let catalog = client::analytics::catalog(config, &analytics::RevisionQuery::default()).await?;
    if catalog.truncated {
        return Err(AppError::usage("catalog truncated"));
    }
    let metadata_rows = client::catalog(config).await?;
    let mut counts = BTreeMap::<String, usize>::new();
    let mut examples = BTreeMap::<String, usize>::new();
    let mut messages_count = 0;
    let mut failures = 0;
    let mut failure_kinds = BTreeMap::<String, usize>::new();
    let maximum = std::env::var("MASH_MEASURE_CHATS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let start = std::env::var("MASH_MEASURE_START")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    for (index, chat) in catalog.chats.iter().enumerate().skip(start).take(maximum) {
        let Some(source) = catalog
            .sources
            .iter()
            .find(|source| source.id == chat.source_id)
        else {
            continue;
        };
        let Some(metadata) = metadata_rows
            .iter()
            .find(|row| row.chat_id == chat.id && row.node_id == source.node)
        else {
            continue;
        };
        let read = read(config, chat, &source.node).await;
        let (messages, dialogue) = match read {
            Ok(read) => read,
            Err(error) => {
                failures += 1;
                *failure_kinds
                    .entry(format!("{:?}/{}", error.error.kind, error.error.message))
                    .or_default() += 1;
                continue;
            }
        };
        messages_count += messages.len();
        let input: Vec<_> = messages
            .iter()
            .map(|message| references::Message {
                id: &message.id,
                dialogue: dialogue.get(&message.id).map_or("", String::as_str),
                content: &message.content,
                tools: &message.tools,
            })
            .collect();
        let places: Vec<_> = metadata_rows
            .iter()
            .filter(|row| row.node_id == source.node && row.chat_id != chat.id)
            .map(|row| references::Place {
                folder: row.metadata.project.as_deref(),
                main_folder: row.metadata.main_project.as_deref(),
                repository: row.metadata.repository.as_deref(),
                latest: row
                    .metadata
                    .updated_at
                    .or(row.metadata.created_at)
                    .unwrap_or(0),
            })
            .collect();
        let context = references::Chat {
            provider: chat.agent,
            repository: chat.repository.as_deref(),
            folder: chat.project.as_deref(),
            main_folder: metadata.metadata.main_project.as_deref(),
            places: &places,
        };
        let rows = references::extract(&context, &input);
        count(chat.agent, &rows, &mut counts, &mut examples);
        if (index + 1) % 100 == 0 {
            eprintln!("chats processed: {}; failed: {failures}", index + 1);
        }
    }
    println!(
        "{}",
        serde_json::json!({"counts":counts,"example_chat_counts":examples,"catalog_chats":catalog.chats.len(),"messages":messages_count,"failed_chats":failures,"failure_kinds":failure_kinds,"sources":catalog.sources.len(),"partial_sources":catalog.sources.iter().filter(|s| !matches!(s.coverage, analytics::Coverage::Complete)).count()})
    );
    Ok(())
}

fn count(
    agent: mash_model::provider::Provider,
    rows: &[references::Reference],
    counts: &mut BTreeMap<String, usize>,
    examples: &mut BTreeMap<String, usize>,
) {
    let mut found = BTreeSet::new();
    for row in rows {
        *counts
            .entry(format!(
                "{}/{}/{}",
                agent,
                row.kind.as_str(),
                row.relation.as_str()
            ))
            .or_default() += 1;
        if row.kind == references::Kind::Commit && row.key.starts_with("21136b17") {
            found.insert("commit_example");
        }
        if matches!(
            row.kind,
            references::Kind::PullRequest | references::Kind::Issue
        ) && row.key == "github.com/mashhq/mash#340"
        {
            found.insert("number_example");
        }
        if row.kind == references::Kind::File
            && (row.key == "reads.rs" || row.key.ends_with("/reads.rs"))
        {
            found.insert("file_example");
        }
    }
    for key in found {
        *examples.entry(key.into()).or_default() += 1;
    }
}

async fn read(
    config: &mash_search::config::SharedConfig,
    chat: &analytics::Chat,
    node: &str,
) -> Result<
    (
        Vec<mash_storage::storage::Message>,
        BTreeMap<String, String>,
    ),
    AppError,
> {
    let mut messages = Vec::new();
    let mut dialogue = BTreeMap::new();
    let mut offset = 0;
    loop {
        let page = client::chat_page(
            config,
            &ChatPage {
                node_id: node.into(),
                chat_id: chat.id.clone(),
                offset,
                limit: 500,
            },
        )
        .await
        .map_err(|error| failure(error, "chat_page"))?;
        if page.messages.is_empty() {
            break;
        }
        let query = analytics::Query {
            nodes: Some(vec![node.into()]),
            selection: None,
            sql: "SELECT id,dialogue_text FROM messages WHERE source_id=$source AND chat_id=$chat AND ordinal >= $position ORDER BY ordinal LIMIT 500".into(),
            parameters: BTreeMap::from([
                ("source".into(), analytics::Scalar::Text(chat.source_id.clone())),
                ("chat".into(), analytics::Scalar::Text(chat.id.clone())),
                ("position".into(), analytics::Scalar::Integer(i64::from(offset))),
            ]),
            limits: analytics::Limits { max_rows: 500, max_bytes: 16_000_000, timeout_ms: 60_000 },
        };
        let projections = client::analytics::query(config, &query)
            .await
            .map_err(|error| failure(error, "projection"))?;
        if projections.truncated {
            return Err(AppError::usage("projection truncated"));
        }
        for row in projections.rows {
            if let [analytics::Scalar::Text(id), analytics::Scalar::Text(text)] = row.as_slice() {
                dialogue.insert(id.clone(), text.clone());
            }
        }
        if page
            .messages
            .iter()
            .any(|message| !dialogue.contains_key(&message.id))
        {
            return Err(AppError::usage("history changed during measurement"));
        }
        offset = u32::try_from(page.messages.last().expect("nonempty page").ordinal + 1)
            .map_err(|_| AppError::usage("ordinal exceeds page bounds"))?;
        messages.extend(page.messages);
        if page.chat.is_none_or(|chat| chat.omitted_after == 0) {
            break;
        }
    }
    Ok((messages, dialogue))
}

// Every client error is reduced to fixed categories before it may be counted.
fn failure(mut error: AppError, stage: &str) -> AppError {
    let cause = match error.error.message.as_str() {
        "invalid Mash service HTTP response"
        | "Mash analytics response has an incompatible format" => "format",
        "Mash analytics service is unavailable" | "Mash service is unavailable; retry later" => {
            "unavailable"
        }
        "Mash analytics request exceeded its time limit" => "timeout",
        "Mash service authorization failed; check node token and group configuration" => {
            "authorization"
        }
        "Mash service rejected invalid or oversized data"
        | "Mash analytics request was rejected; check the query, server connection and authentication" => {
            "rejected"
        }
        message if message.starts_with("could not reach the Mash service at ") => "connection",
        message if message.starts_with("the Mash service at ") => "timeout",
        message if message.starts_with("Mash service is unavailable or ") => "unavailable",
        message if message.starts_with("Mash service mutation capacity is busy;") => "busy",
        _ => "other",
    };
    error.error.message = format!("{stage}_{cause}");
    error
}
