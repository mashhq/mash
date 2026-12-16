//! What a run over a selection would do and cost, worked out from stored
//! dialogue lengths without calling the model, and the token that confirms
//! it: a run starts only for the estimate the person saw.
use super::{Service, writer};
use crate::{App, AppError, Identity};
use mash_app::analytics::{self, Scalar};
use mash_app::annotation_history::PlanRow;
use mash_app::model::spend::{self, count, input_tokens, reply_tokens};
use mash_app::shared::protocol::annotations::{
    Annotator, CHAPTER_BUDGET, ChatRef, Estimate, LINE_OVERHEAD, MAX_RUN, Selection,
};
use mash_app::shared::server::configuration::{Annotation, GroupAnnotation};
use mash_app::topic_history::TopicKind;
use std::collections::HashMap;

/// Characters one chapter's note takes in the chat pass's input, its items
/// with their quotes, and its share of a correction, which sends it again.
const NOTE_CHARACTERS: u64 = 2_000;
/// Chats whose chapters are found at once while estimating.
const FINDING: usize = 8;

/// The chats a selection names, newest first.
const SELECTED: &str = "SELECT node,id FROM chats ORDER BY updated_at DESC NULLS LAST,node,id";

/// What a run would send, and what it records without sending.
pub(crate) struct Planned {
    pub(crate) estimate: Estimate,
    pub(crate) send: Vec<ChatRef>,
    pub(crate) exclude: Vec<(ChatRef, &'static str)>,
    /// Each chat to send's estimated tokens, both passes: what a run holds
    /// back of the group's monthly limit while the chat is being sent.
    pub(crate) costs: HashMap<ChatRef, u64>,
    /// Whether the run may build the group's topics again after its chats.
    pub(crate) rebuild_topics: bool,
}

/// The chats a selection holds: those it names, or those its scope selects
/// on its machines.
async fn selected(
    app: &App,
    identity: &Identity,
    selection: &Selection,
) -> Result<Vec<ChatRef>, AppError> {
    let mut chats = if let Some(chats) = &selection.chats {
        if chats.is_empty()
            || chats
                .iter()
                .any(|chat| chat.chat_id.is_empty() || chat.chat_id.len() > 4096)
        {
            return Err(AppError::usage(
                "name between one and 1000 chats to annotate",
            ));
        }
        chats.clone()
    } else {
        let scope = selection
            .scope
            .clone()
            .ok_or_else(|| AppError::usage("choose a scope or chats to annotate"))?;
        let result = app
            .store
            .history()
            .analyze(
                identity,
                &crate::analytics::nodes(app, identity),
                &analytics::Query {
                    nodes: selection.nodes.clone(),
                    selection: Some(scope),
                    sql: SELECTED.into(),
                    parameters: std::collections::BTreeMap::new(),
                    limits: analytics::Limits {
                        max_rows: u32::try_from(MAX_RUN + 1).unwrap_or(u32::MAX),
                        max_bytes: 4 * 1024 * 1024,
                        timeout_ms: 30_000,
                    },
                },
            )
            .await?;
        result
            .rows
            .into_iter()
            .filter_map(|row| match row.as_slice() {
                [Scalar::Text(node), Scalar::Text(chat)] => Some(ChatRef {
                    node_id: node.clone(),
                    chat_id: chat.clone(),
                }),
                _ => None,
            })
            .collect()
    };
    let mut seen = std::collections::HashSet::new();
    chats.retain(|chat| seen.insert(chat.clone()));
    if chats.len() > MAX_RUN {
        return Err(AppError::usage(format!(
            "This selection holds more than {MAX_RUN} chats. Choose a shorter period or fewer projects."
        )));
    }
    Ok(chats)
}

/// Work out what a run over `selection` would do. Each request is counted
/// on its reply's usual length and the reasoning it usually takes (none
/// with reasoning off), or on what earlier requests to the model measured
/// where that is more; what a request can take past that is held before it
/// is sent, within the run's margin.
pub(crate) async fn plan(
    app: &App,
    identity: &Identity,
    service: &Service,
    group: &GroupAnnotation,
    selection: &Selection,
    rebuild_topics: bool,
) -> Result<Planned, AppError> {
    let config: &Annotation = &service.config;
    let reasoning = u64::from(service.expected_reasoning());
    let chats = selected(app, identity, selection).await?;
    let rows = app
        .store
        .annotation_plan(
            identity,
            &chats,
            Annotator::ChatFacets,
            writer::VERSION,
            &config.model,
        )
        .await?;
    let prompt = writer::prompt_digest();
    let overheads = (
        spend::overhead(writer::chapter::INSTRUCTIONS, &writer::chapter::schema()),
        spend::overhead(writer::chat::INSTRUCTIONS, &writer::chat::schema()),
    );
    let mut planned = Planned {
        estimate: Estimate {
            token: String::new(),
            annotator: Annotator::ChatFacets,
            annotator_version: writer::VERSION,
            model: config.model.clone(),
            service: config.host(),
            selected: count(rows.len()),
            to_annotate: 0,
            current: 0,
            failed_before: 0,
            excluded: 0,
            input_tokens: 0,
            output_tokens: 0,
            chapters: 0,
            chapters_kept: 0,
            note_input_tokens: 0,
            note_output_tokens: 0,
            cost_usd: None,
            run_limit: u64::from(group.max_chats_per_run),
            month_limit: group.monthly_token_limit,
            month_used: 0,
            output_per_request: None,
            topics: None,
            subjects: None,
        },
        send: Vec::new(),
        exclude: Vec::new(),
        costs: HashMap::new(),
        rebuild_topics,
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(
        format!(
            "{}\0{}\0{prompt}\0{}\n",
            writer::VERSION,
            config.model,
            selection.retry_failed
        )
        .as_bytes(),
    );
    let sizes = sizes(app, identity, config, &rows).await;
    let (measured, replies) = replies(app, identity, config, reasoning).await?;
    planned.estimate.output_per_request = measured;
    for row in rows {
        let action = planned.classify(&row, selection.retry_failed, overheads, replies, &sizes);
        hasher.update(
            format!(
                "{}\0{}\0{}\0{action}\n",
                row.node_id, row.chat_id, row.fingerprint
            )
            .as_bytes(),
        );
    }
    planned.estimate.to_annotate = count(planned.send.len());
    with_topics(app, identity, config, reasoning, &mut planned, &mut hasher).await?;
    // The requests in flight at once may each reason through their
    // headroom, which the run holds: counted once, a run can finish.
    let requests = count(planned.send.len())
        + [&planned.estimate.topics, &planned.estimate.subjects]
            .into_iter()
            .flatten()
            .map(|topics| topics.requests)
            .sum::<u64>();
    let at_once = u64::from(group.concurrency).min(requests);
    planned.estimate.output_tokens +=
        at_once * u64::from(service.reasoning_headroom()).saturating_sub(reasoning);
    planned.estimate.cost_usd = service.pricing.map(|price| {
        price.cost(
            planned.estimate.input_tokens,
            planned.estimate.output_tokens,
        )
    });
    let spent = app
        .store
        .history()
        .annotation_spend(&identity.group_id)
        .await?;
    planned.estimate.month_used = spent.input_tokens + spent.output_tokens;
    planned.estimate.token = hasher.finalize().to_hex().to_string();
    Ok(planned)
}

/// What earlier requests to the model measured, reasoning included; and
/// the output tokens a chapter's note and a chat's pass are counted on:
/// the reply's usual length and the reasoning it may take, or that
/// measure where it is more.
async fn replies(
    app: &App,
    identity: &Identity,
    config: &Annotation,
    reasoning: u64,
) -> Result<(Option<u64>, (u64, u64)), AppError> {
    let measured = app
        .store
        .history()
        .output_per_request(&identity.group_id, &config.model)
        .await?;
    Ok((
        measured,
        (
            reply_tokens(writer::chapter::REPLY_TOKENS + reasoning, measured),
            reply_tokens(writer::chat::REPLY_TOKENS + reasoning, measured),
        ),
    ))
}

/// Add what the run would do of the group's topics and subjects after its
/// chats: their tokens to the estimate's, their numbers to the token.
async fn with_topics(
    app: &App,
    identity: &Identity,
    config: &Annotation,
    reasoning: u64,
    planned: &mut Planned,
    hasher: &mut blake3::Hasher,
) -> Result<(), AppError> {
    for kind in [TopicKind::Topic, TopicKind::Subject] {
        let estimate = crate::topics::estimate(
            app,
            &identity.group_id,
            &config.model,
            planned.estimate.to_annotate,
            planned.rebuild_topics,
            kind,
            reasoning,
        )
        .await?;
        hasher.update(
            format!(
                "{}\0{}\0{}\0{}\0{}\0{}\n",
                kind.as_str(),
                estimate.phrases,
                estimate.unplaced,
                estimate.rebuild,
                estimate.input_tokens,
                estimate.output_tokens
            )
            .as_bytes(),
        );
        planned.estimate.input_tokens += estimate.input_tokens;
        planned.estimate.output_tokens += estimate.output_tokens;
        match kind {
            TopicKind::Topic => planned.estimate.topics = Some(estimate),
            TopicKind::Subject => planned.estimate.subjects = Some(estimate),
        }
    }
    Ok(())
}

impl Planned {
    /// Count one chat where it belongs, and say what a run does with it.
    fn classify(
        &mut self,
        row: &PlanRow,
        retry_failed: bool,
        overheads: (u64, u64),
        replies: (u64, u64),
        sizes: &HashMap<ChatRef, Chapters>,
    ) -> &'static str {
        let chat = ChatRef {
            node_id: row.node_id.clone(),
            chat_id: row.chat_id.clone(),
        };
        let estimate = &mut self.estimate;
        match row.status.as_deref() {
            Some("ok") => {
                estimate.current += 1;
                "current"
            }
            Some("excluded") => {
                estimate.excluded += 1;
                "excluded"
            }
            // The person left it out: nothing is sent or written for it.
            _ if row.excluded => {
                estimate.excluded += 1;
                "left out"
            }
            Some(_) if !retry_failed => {
                estimate.failed_before += 1;
                "failed"
            }
            _ if row.subagent => {
                estimate.excluded += 1;
                self.exclude.push((
                    chat,
                    "A subagent chat: its parent chat is annotated instead.",
                ));
                "exclude"
            }
            _ if row.person_messages == 0 => {
                estimate.excluded += 1;
                self.exclude
                    .push((chat, "The chat has no dialogue from the person."));
                "exclude"
            }
            status => {
                if status.is_some() {
                    estimate.failed_before += 1;
                }
                // Each chapter without a note is read within its own budget,
                // its share of the chat's dialogue; the chat pass reads the
                // notes alone.
                let size = sizes.get(&chat).copied().unwrap_or(Chapters {
                    write: 1,
                    kept: 0,
                    share: 1.0,
                });
                let characters = u64::try_from(row.characters).unwrap_or(0)
                    + u64::try_from(row.lines).unwrap_or(0) * count(LINE_OVERHEAD);
                let chapters = size.write + size.kept;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss,
                    reason = "an estimate of characters, from a share between 0 and 1"
                )]
                let written = ((characters as f64) * size.share) as u64;
                let notes_in = input_tokens(
                    written.min(size.write * count(CHAPTER_BUDGET)) + size.write * overheads.0,
                );
                let notes_out = size.write * replies.0;
                let chat_in = input_tokens(
                    chapters * NOTE_CHARACTERS + 2 * writer::ending::CHARACTERS + overheads.1,
                );
                let chat_out = replies.1;
                estimate.chapters += size.write;
                estimate.chapters_kept += size.kept;
                estimate.note_input_tokens += notes_in;
                estimate.note_output_tokens += notes_out;
                estimate.input_tokens += notes_in + chat_in;
                estimate.output_tokens += notes_out + chat_out;
                self.costs
                    .insert(chat.clone(), notes_in + notes_out + chat_in + chat_out);
                self.send.push(chat);
                "send"
            }
        }
    }
}

/// What a chat to send has of chapters: those to write a note for, those
/// whose note is kept, and the share of its dialogue in the ones to write.
#[derive(Clone, Copy)]
struct Chapters {
    write: u64,
    kept: u64,
    share: f64,
}

/// The chapters of every chat a run may send, found a few at a time. A chat
/// whose chapters cannot be found now counts as one chapter to write.
async fn sizes(
    app: &App,
    identity: &Identity,
    config: &Annotation,
    rows: &[PlanRow],
) -> HashMap<ChatRef, Chapters> {
    use futures_util::StreamExt as _;
    let wanted: Vec<ChatRef> = rows
        .iter()
        .filter(|row| {
            row.status.as_deref() != Some("ok")
                && !row.excluded
                && !row.subagent
                && row.person_messages > 0
        })
        .map(|row| ChatRef {
            node_id: row.node_id.clone(),
            chat_id: row.chat_id.clone(),
        })
        .collect();
    futures_util::stream::iter(wanted)
        .map(|chat| async move {
            let size = chapters(app, identity, config, &chat).await;
            size.map(|size| (chat, size))
        })
        .buffer_unordered(FINDING)
        .filter_map(|found| async move { found })
        .collect()
        .await
}

async fn chapters(
    app: &App,
    identity: &Identity,
    config: &Annotation,
    chat: &ChatRef,
) -> Option<Chapters> {
    let found = app.store.annotation_chapters(identity, chat).await.ok()??;
    let stored = app
        .store
        .chapter_notes(&found.scope, &chat.chat_id, writer::VERSION, &config.model)
        .await
        .ok()?;
    let current = mash_app::shared::server::store::current_notes(&found.chapters, stored);
    let total: u64 = found.chapters.iter().map(|chapter| chapter.messages).sum();
    let mut size = Chapters {
        write: 0,
        kept: 0,
        share: 0.0,
    };
    for (chapter, note) in found.chapters.iter().zip(current) {
        if matches!(note, Some(Ok(_))) {
            size.kept += 1;
        } else {
            size.write += 1;
            #[expect(
                clippy::cast_precision_loss,
                reason = "a share of messages, for an estimate"
            )]
            let share = chapter.messages as f64 / total.max(1) as f64;
            size.share += share;
        }
    }
    Some(size)
}
