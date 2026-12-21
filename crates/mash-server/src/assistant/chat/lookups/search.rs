use super::catalogue::{chat_line, quoted_title};
use super::{Context, Reader, Search, Speaker, given, line, lookup_error, parse, speaker};
use mash_history::store::AssistantSearchOptions;
use mash_model::role::Role;
use mash_search::views::{exact::Intent, matching::Mode};
use mash_storage::{
    search_filter::{Filter, Scope, Subagents},
    search_results::{Results, SearchUnit},
};
use std::fmt::Write as _;

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Search = parse(arguments)?;
    let period = reader.period(input.from.as_deref(), input.to.as_deref())?;
    let chat = given(input.in_chat);
    let project = given(input.project);
    let role = input.by.map(|by| match by {
        Speaker::Reader => Role::User,
        Speaker::Agent => Role::Assistant,
    });
    let messages = chat.is_some() || role.is_some();
    let filters = [
        chat.map(|value| Filter::Chat(vec![value])),
        project.map(|value| Filter::InProject(vec![value])),
        role.map(|value| Filter::Role(vec![value])),
        period.after.map(Filter::After),
        period.before.map(Filter::Before),
    ];
    let reply = context
        .app
        .store
        .assistant_search(
            &context.identity,
            &input.query,
            &Scope {
                match_mode: Mode::default(),
                filter: Filter::All(filters.into_iter().flatten().collect()),
                node: reader.node.clone(),
                subagents: Subagents::Excluded,
            },
            AssistantSearchOptions {
                unit: if messages {
                    SearchUnit::Messages
                } else {
                    SearchUnit::Chats
                },
                intent: if input.exact {
                    Intent::ExactMention
                } else {
                    Intent::RelatedDiscussion
                },
                limit: if messages { 12 } else { 8 },
                offset: input.more.unwrap_or(0),
            },
        )
        .await
        .map_err(lookup_error)?;
    let mut shown = String::new();
    if let Some(reason) = reply.lexical_reason {
        let _ = writeln!(shown, "{reason}");
    }
    if let Some(reason) = reply.context_error {
        let _ = writeln!(shown, "{reason}");
    }
    let before_results = shown.len();
    write_results(
        &mut shown,
        reader,
        &context.identity.node_id,
        &reply.results,
    );
    if shown.len() == before_results {
        shown.push_str(if input.exact {
            "No message has all of those words. Try fewer words, or search by meaning with exact left out."
        } else {
            "Nothing matched. Try the reader's own words, or exact=true for a name or phrase."
        });
    }
    if let Some(next) = reply.next_offset {
        let _ = writeln!(
            shown,
            "There are more results: search again with more={next}."
        );
    }
    Ok(shown)
}

fn write_results(shown: &mut String, reader: &mut Reader, default_node: &str, results: &Results) {
    match results {
        Results::Messages(messages) => {
            for found in messages {
                let node = found.node_id.as_deref().unwrap_or(default_node);
                reader.saw(node, &found.chat_id, None, &found.id);
                let _ = writeln!(
                    shown,
                    "message_id={} | {} at {} | in chat_id={} {} | machine {} | {}",
                    found.id,
                    speaker(found.role.as_str()),
                    reader.optional_time(found.created_at),
                    found.chat_id,
                    quoted_title(found.metadata.title.as_deref()),
                    node,
                    line(&found.content, 700),
                );
            }
        }
        Results::Chats(chats) => {
            for chat in chats {
                let node = chat.node_id.as_deref().unwrap_or(default_node);
                let _ = writeln!(
                    shown,
                    "{}",
                    chat_line(reader, node, &chat.chat_id, chat.provider, &chat.metadata)
                );
                for found in chat.matches.iter().take(3) {
                    let source = found.node_id.as_deref().unwrap_or(node);
                    reader.saw(source, &chat.chat_id, None, &found.message_id);
                    let _ = writeln!(
                        shown,
                        "  message_id={} | {} at {} | machine {} | {}",
                        found.message_id,
                        speaker(found.role.as_str()),
                        reader.optional_time(found.created_at),
                        source,
                        line(&found.snippet, 500),
                    );
                }
            }
        }
    }
}
