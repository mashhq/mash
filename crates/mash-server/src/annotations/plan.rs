//! What a run over a selection would do and cost, worked out from stored
//! dialogue lengths without calling the model, and the token that confirms
//! it: a run starts only for the estimate the person saw.
use super::{Pricing, writer};
use crate::{App, AppError, Identity};
use mash_app::analytics::{self, Scalar};
use mash_app::annotation_history::PlanRow;
use mash_app::shared::protocol::annotations::{
    Annotator, BUDGET, ChatRef, Estimate, LINE_OVERHEAD, MAX_RUN, Selection,
};
use mash_app::shared::server::configuration::{Annotation, GroupAnnotation};

/// Reply tokens one chat's annotation usually takes, reasoning aside.
pub(crate) const OUTPUT_TOKENS: u64 = 900;
/// Characters a token stands for in the estimate.
const CHARACTERS_PER_TOKEN: u64 = 4;

/// The chats a selection names, newest first.
const SELECTED: &str = "SELECT node,id FROM chats ORDER BY updated_at DESC NULLS LAST,node,id";

/// What a run would send, and what it records without sending.
pub(crate) struct Planned {
    pub(crate) estimate: Estimate,
    pub(crate) send: Vec<ChatRef>,
    pub(crate) exclude: Vec<(ChatRef, &'static str)>,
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

/// Work out what a run over `selection` would do.
pub(crate) async fn plan(
    app: &App,
    identity: &Identity,
    config: &Annotation,
    group: &GroupAnnotation,
    selection: &Selection,
    pricing: Option<Pricing>,
) -> Result<Planned, AppError> {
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
    let overhead = u64::try_from(
        writer::INSTRUCTIONS.len()
            + serde_json::to_string(&writer::schema()).map_or(0, |s| s.len()),
    )
    .unwrap_or(0);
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
            cost_usd: None,
            run_limit: u64::from(group.max_chats_per_run),
            month_limit: group.monthly_token_limit,
            month_used: 0,
        },
        send: Vec::new(),
        exclude: Vec::new(),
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
    for row in rows {
        let action = planned.classify(&row, selection.retry_failed, overhead);
        hasher.update(
            format!(
                "{}\0{}\0{}\0{action}\n",
                row.node_id, row.chat_id, row.fingerprint
            )
            .as_bytes(),
        );
    }
    planned.estimate.to_annotate = count(planned.send.len());
    planned.estimate.cost_usd = pricing.map(|price| {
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

fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

impl Planned {
    /// Count one chat where it belongs, and say what a run does with it.
    fn classify(&mut self, row: &PlanRow, retry_failed: bool, overhead: u64) -> &'static str {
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
                let characters = u64::try_from(row.characters).unwrap_or(0)
                    + u64::try_from(row.lines).unwrap_or(0) * count(LINE_OVERHEAD);
                estimate.input_tokens +=
                    (characters.min(count(BUDGET)) + overhead).div_ceil(CHARACTERS_PER_TOKEN);
                estimate.output_tokens += OUTPUT_TOKENS;
                self.send.push(chat);
                "send"
            }
        }
    }
}
