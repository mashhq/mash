//! Actual borrowed capacities plus conservative simultaneous selection workspace.
use super::{Result, Work, topics::Error};
use mash_protocol::analytics::Dataset;

struct Count<'a, 'b> {
    bytes: usize,
    work: &'a Work<'b>,
}
impl Count<'_, '_> {
    fn add(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.checked_add(bytes).ok_or(Error::Budget)?;
        self.work.allocation(self.bytes)?;
        Ok(())
    }
    fn vector<T>(&mut self, values: &Vec<T>) -> Result<()> {
        self.add(
            values
                .capacity()
                .checked_mul(size_of::<T>())
                .ok_or(Error::Budget)?,
        )
    }
    fn text(&mut self, value: &String) -> Result<()> {
        // Borrowed capacity plus worst-case owned prompt/notice buffers and JSON
        // escaping scratch coexist. Count all text, not just selected messages.
        self.add(value.capacity().checked_mul(9).ok_or(Error::Budget)?)
    }
    fn optional(&mut self, value: Option<&String>) -> Result<()> {
        if let Some(value) = value {
            self.text(value)?;
        }
        Ok(())
    }
}

pub(super) fn admit(
    data: &Dataset,
    period: &super::period::Resolved,
    work: &Work<'_>,
) -> Result<usize> {
    let mut count = Count { bytes: 0, work };
    count.add(size_of::<Dataset>() + 512 * 1024)?;
    for value in [
        &period.original.start,
        &period.original.end,
        &period.original.time_zone,
    ] {
        count.text(value)?;
    }
    for value in &period.identity {
        count.text(value)?;
    }
    count.text(&data.source_revision)?;
    count.vector(&data.sources)?;
    for row in &data.sources {
        count.text(&row.id)?;
        count.text(&row.node)?;
        count.text(&row.record_revision)?;
    }
    count.vector(&data.warnings)?;
    for value in &data.warnings {
        count.text(value)?;
    }
    count.vector(&data.chats)?;
    for row in &data.chats {
        count.text(&row.source_id)?;
        count.text(&row.id)?;
        for value in [
            &row.title,
            &row.project,
            &row.repository,
            &row.project_key,
            &row.project_name,
            &row.started_via,
        ] {
            count.optional(value.as_ref())?;
        }
        count.add(2048)?;
    }
    count.vector(&data.messages)?;
    for row in &data.messages {
        if let mash_model::role::Role::Other(value) = &row.role {
            count.text(value)?;
        }
        for value in [&row.source_id, &row.id, &row.chat_id, &row.content] {
            count.text(value)?;
        }
        for value in [
            &row.turn_id,
            &row.dialogue_text,
            &row.model_id,
            &row.requested_model_id,
        ] {
            count.optional(value.as_ref())?;
        }
        count.add(2048)?;
    }
    count.vector(&data.turns)?;
    for row in &data.turns {
        for value in [&row.source_id, &row.id, &row.chat_id] {
            count.text(value)?;
        }
        count.add(512)?;
    }
    count.vector(&data.memories)?;
    for row in &data.memories {
        for value in [&row.source_id, &row.id, &row.scope, &row.body] {
            count.text(value)?;
        }
        count.add(512)?;
    }
    count.vector(&data.evidence)?;
    for row in &data.evidence {
        for value in [
            &row.source_id,
            &row.record_id,
            &row.chat_id,
            &row.message_id,
            &row.quote,
        ] {
            count.text(value)?;
        }
    }
    auxiliary(data, &mut count)?;
    Ok(count.bytes)
}

fn auxiliary(data: &Dataset, count: &mut Count<'_, '_>) -> Result<()> {
    count.vector(&data.tool_calls)?;
    for row in &data.tool_calls {
        for value in [&row.source_id, &row.id, &row.chat_id] {
            count.text(value)?;
        }
        for value in [
            &row.turn_id,
            &row.call_id,
            &row.tool_name,
            &row.tool_kind,
            &row.call_message_id,
            &row.result_message_id,
            &row.status,
            &row.duration_message_id,
        ] {
            count.optional(value.as_ref())?;
        }
        for execution in [&row.call_execution, &row.result_execution]
            .into_iter()
            .flatten()
        {
            if let Some(mash_model::tools::ExecutionStatus::Other(value)) = &execution.status {
                count.text(value)?;
            }
        }
        count.add(512)?;
    }
    if let Some(scope) = &data.scope {
        for values in [
            &scope.projects,
            &scope.exporters,
            &scope.sources,
            &scope.topics,
            &scope.subjects,
        ]
        .into_iter()
        .flatten()
        {
            count.vector(values)?;
            for value in values {
                count.text(value)?;
            }
        }
        if let Some(values) = &scope.agents {
            count.vector(values)?;
        }
        if let Some(values) = &scope.chats {
            count.vector(values)?;
            for value in values {
                count.text(&value.source_id)?;
                count.text(&value.chat_id)?;
            }
        }
        if let Some(values) = &scope.turns {
            count.vector(values)?;
            for value in values {
                count.text(&value.source_id)?;
                count.text(&value.chat_id)?;
                count.text(&value.turn_id)?;
            }
        }
    }
    Ok(())
}
