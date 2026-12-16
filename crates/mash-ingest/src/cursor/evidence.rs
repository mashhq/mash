//! Recorded current-turn provenance and timestamps, separate from model input.
use super::{invalid, proto, store::Store, text};
use crate::{
    AppError,
    role::Role,
    tools::{Activity, Execution},
};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy)]
pub struct Evidence {
    pub visible: bool,
    pub timestamp: Option<i64>,
}

#[derive(Default)]
pub struct Recorded {
    pub dialogue: HashMap<String, VecDeque<Evidence>>,
    tools: HashMap<String, Option<Execution>>,
}

impl Recorded {
    fn tool(&mut self, tool: &proto::ToolExecution) -> Result<(), AppError> {
        let Some(id) = super::label(Some(&tool.call_id)) else {
            return Ok(());
        };
        let execution = Execution::boundaries(
            None,
            timestamp(tool.started_at)?,
            timestamp(tool.completed_at)?,
        )
        .present();
        self.tools
            .entry(id)
            .and_modify(|existing| *existing = None)
            .or_insert(execution);
        Ok(())
    }

    pub fn apply(&self, activity: &mut Activity) {
        for call in &mut activity.tool_calls {
            call.execution = call
                .call_id
                .as_ref()
                .and_then(|id| self.tools.get(id))
                .cloned()
                .flatten();
        }
        for result in &mut activity.tool_results {
            result.execution = result
                .call_id
                .as_ref()
                .and_then(|id| self.tools.get(id))
                .cloned()
                .flatten();
        }
    }
}

pub fn key(role: &Role, text: &str) -> String {
    crate::parsers::stable_id("cursor-evidence", &[role.as_str(), text])
}

pub fn timestamp(value: Option<u64>) -> Result<Option<i64>, AppError> {
    value
        .map(|t| {
            i64::try_from(t).map_err(|_| invalid("native timestamp exceeds milliseconds range"))
        })
        .transpose()
}

pub fn current(store: &mut Store, root: &proto::Root) -> Result<Recorded, AppError> {
    let mut recorded = Recorded::default();
    for id in &root.turns {
        let turn: proto::Turn = store.protobuf(id, &[1])?;
        if let Some(proto::TurnKind::Agent(turn)) = turn.kind {
            let user: proto::User = store.protobuf(&turn.user, &[])?;
            let content = if let Some(id) = user.text_blob {
                let external = String::from_utf8(store.blob(&id)?)
                    .map_err(|_| invalid("invalid external user text"))?;
                if !user.text.is_empty() && user.text != external {
                    return Err(invalid("external and inline user text disagree"));
                }
                external
            } else {
                user.text
            };
            let visible = user.simulated != Some(true)
                && user.simulated_reason.is_none_or(|r| r == 0)
                && user.sent_by_agent.is_none();
            push(
                &mut recorded,
                &Role::User,
                &content,
                Evidence {
                    visible,
                    timestamp: timestamp(user.started_at.or(user.completed_at))?,
                },
            );
            for id in &turn.steps {
                let step: proto::Step = store.protobuf(id, &[1, 2])?;
                match step.kind {
                    Some(proto::StepKind::Assistant(assistant)) => {
                        push(
                            &mut recorded,
                            &Role::Assistant,
                            &assistant.text,
                            Evidence {
                                visible: true,
                                timestamp: timestamp(
                                    assistant.started_at.or(assistant.completed_at),
                                )?,
                            },
                        );
                    }
                    Some(proto::StepKind::Tool(tool)) => recorded.tool(&tool)?,
                    _ => {}
                }
            }
        }
    }
    Ok(recorded)
}

fn push(recorded: &mut Recorded, role: &Role, content: &str, evidence: Evidence) {
    let projection = text::projection(role, content);
    recorded
        .dialogue
        .entry(key(role, &projection))
        .or_default()
        .push_back(evidence);
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn cursor_native_metadata_tool_timing_is_id_matched_and_ambiguity_stays_unknown() {
        // Native ToolCall tags 57, 59, 60 encode ID and explicit execution times.
        let bytes = [
            0xca, 3, 4, b'c', b'a', b'l', b'l', 0xd8, 3, 100, 0xe0, 3, 125,
        ];
        let tool = proto::ToolExecution::decode(bytes.as_slice()).unwrap();
        let mut recorded = Recorded::default();
        recorded.tool(&tool).unwrap();
        let mut activity = Activity::call(Some("shell"), Some("call"), None);
        recorded.apply(&mut activity);
        assert_eq!(
            activity.tool_calls[0]
                .execution
                .as_ref()
                .unwrap()
                .duration_ms,
            Some(25)
        );
        let mut result = Activity::result(Some("call"), Some(false));
        recorded.apply(&mut result);
        assert_eq!(
            result.tool_results[0].execution,
            activity.tool_calls[0].execution
        );
        recorded.tool(&tool).unwrap();
        recorded.apply(&mut activity);
        assert_eq!(activity.tool_calls[0].execution, None);
        recorded.apply(&mut Activity::call(None, Some("missing"), None));
    }
}
