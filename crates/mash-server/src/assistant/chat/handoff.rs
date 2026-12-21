//! A terminal model response for an agent that will continue the work.
use super::{Event, Reader, Reason, Stop, caller_tools, failed, links, say};
use mash_llm::{Definition, Tool};
use mash_model::redaction::Policy;
use mash_protocol::shared::protocol::assistant::caller_tools::CallerTool;
use mash_protocol::shared::protocol::assistant::{FINISH_HANDOFF, Gap};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

const MAX_GAPS: usize = 3;
const MAX_ANSWER: usize = 5_000;
const MAX_GAP_FIELD: usize = 300;

pub(super) const INSTRUCTIONS: &str = "
You are replying to a calling agent. Use history lookups as usual when needed.
A caller may describe an outside finding in a follow-up. Attribute it to the caller
or the source they name. You did not verify it with a Mash lookup.
Finish with exactly one finish_handoff call and no other lookup in that turn.
Put your best supported answer and its Mash citations in answer. Leave out suggested
follow-up prompts. Put only material gaps in gaps. Each gap should tell the agent
what would resolve it and why it matters. Use clarification for ambiguous intent,
external_verification for facts that require an outside source, and history_coverage
for missing or incomplete archived evidence. Copy a concrete reference when you
have one. Never claim that a mention proves a merge or release. Send an empty
gaps array when the evidence is sufficient.";

pub(super) fn tool(offered: &[CallerTool]) -> Tool {
    let mut tool = Tool {
        r#type: "function",
        function: Definition {
            name: FINISH_HANDOFF.to_owned(),
            description: "Finish with a cited answer and any material gaps for the calling agent."
                .into(),
            parameters: json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["answer", "gaps"],
                "properties": {
                    "answer": {
                        "type": "string", "minLength": 1, "maxLength": MAX_ANSWER,
                        "description": "What is supported, including Mash citations."
                    },
                    "gaps": {
                        "type": "array", "maxItems": MAX_GAPS,
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["kind", "question", "why"],
                            "properties": {
                                "kind": {"type": "string", "enum": ["clarification", "external_verification", "history_coverage"]},
                                "question": {"type": "string", "maxLength": MAX_GAP_FIELD},
                                "why": {"type": "string", "maxLength": MAX_GAP_FIELD},
                                "reference": {"type": "string", "maxLength": MAX_GAP_FIELD}
                            }
                        }
                    }
                }
            }),
        },
    };
    if !offered.is_empty() {
        tool.function.parameters["properties"]["tool_requests"] = caller_tools::schema(offered);
    }
    tool
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    answer: String,
    gaps: Vec<Gap>,
    #[serde(default)]
    tool_requests: Vec<caller_tools::DraftRequest>,
}

fn bounded(text: &str, maximum: usize) -> bool {
    !text.trim().is_empty() && !text.contains('\0') && text.chars().count() <= maximum
}

pub(super) async fn send(
    arguments: &str,
    reader: &Reader,
    offered: &[CallerTool],
    events: &mpsc::Sender<Event>,
) -> Result<(), Stop> {
    let invalid = || failed(Reason::Failed, "Mashy did not return a usable handoff.");
    let Draft {
        answer,
        mut gaps,
        tool_requests,
    } = serde_json::from_str(arguments).map_err(|_| invalid())?;
    let requests = caller_tools::requests(tool_requests, offered)?;
    if !bounded(&answer, MAX_ANSWER)
        || gaps.len() > MAX_GAPS
        || gaps.iter().any(|gap| {
            !bounded(&gap.question, MAX_GAP_FIELD)
                || !bounded(&gap.why, MAX_GAP_FIELD)
                || gap
                    .reference
                    .as_ref()
                    .is_some_and(|id| !bounded(id, MAX_GAP_FIELD))
        })
    {
        return Err(invalid());
    }
    for gap in &mut gaps {
        gap.question = Policy::ON.text(&gap.question);
        gap.why = Policy::ON.text(&gap.why);
        gap.reference = gap.reference.as_ref().map(|id| Policy::ON.text(id));
    }
    let delta = links::mend(&Policy::ON.text(answer.trim()), reader);
    say(events, Event::Text { delta }).await;
    say(events, Event::Handoff { gaps }).await;
    caller_tools::send(requests, events).await;
    Ok(())
}
