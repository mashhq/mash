//! Read provider records and build canonical messages.
use super::{
    AppError, BufReader, Chat, Event, File, HashMap, HashSet, MessageContext, NormalizedMessage,
    ParsedFile, Part, Path, Payload, Provider, SourceIdentity, Start, Unreadable, guarded, records,
};

/// Only execution lifecycle events qualify as timing boundaries. Repeated
/// starts are ambiguous and cannot support an elapsed-duration measurement.
#[derive(Default)]
struct Executions {
    starts: HashMap<(Option<String>, String), Option<i64>>,
}

impl Executions {
    fn observe(
        &mut self,
        payload: &Payload,
        lane: Option<&str>,
        time: i64,
    ) -> Result<Option<crate::tools::Execution>, AppError> {
        match payload {
            Payload::ToolStart { data } => {
                if let Some(id) = &data.tool_call_id {
                    if self.starts.len() >= 65_536 {
                        return Err(AppError::configuration(
                            "too many pending Copilot tool executions",
                        ));
                    }
                    self.starts
                        .entry((lane.map(str::to_owned), id.clone()))
                        .and_modify(|start| *start = None)
                        .or_insert(Some(time));
                }
                Ok(None)
            }
            Payload::ToolComplete { data } => {
                let start = data
                    .tool_call_id
                    .as_ref()
                    .and_then(|id| self.starts.remove(&(lane.map(str::to_owned), id.clone())))
                    .flatten();
                let status = data
                    .success
                    .map(|success| if success { "completed" } else { "failed" })
                    .or(data.error.as_ref().map(|_| "failed"))
                    .map(str::to_owned);
                Ok(crate::tools::Execution::boundaries(status, start, Some(time)).present())
            }
            _ => Ok(None),
        }
    }
}

fn timestamp(value: &str) -> Result<i64, AppError> {
    value
        .parse::<jiff::Timestamp>()
        .map(jiff::Timestamp::as_millisecond)
        .map_err(|_| AppError::configuration("invalid Copilot event timestamp"))
}

fn event(line: &str) -> Result<Event, AppError> {
    serde_json::from_str(line).map_err(|_| AppError::configuration("invalid Copilot session event"))
}

fn read_header(
    lines: &mut impl Iterator<Item = Result<String, AppError>>,
) -> Result<(String, Start), AppError> {
    let first = event(
        &lines
            .next()
            .ok_or_else(|| AppError::configuration("Copilot session header is missing"))??,
    )?;
    timestamp(&first.timestamp)?;
    if first.ephemeral
        || first.id.trim().is_empty()
        || first.parent_id.is_some()
        || first.agent_id.is_some()
    {
        return Err(AppError::configuration("invalid Copilot session header"));
    }
    let Payload::Start { data: start } = first.payload else {
        return Err(AppError::configuration(
            "Copilot session.start header is missing",
        ));
    };
    if start.version != 1 || start.session_id.trim().is_empty() {
        return Err(AppError::configuration(
            "unsupported Copilot session version or empty identity",
        ));
    }
    Ok((first.id, start))
}

pub fn parse(path: &Path) -> Result<ParsedFile, AppError> {
    guarded(|unreadable| events(path, unreadable))
}

#[expect(
    clippy::too_many_lines,
    reason = "one bounded pass preserves event order, ancestry and execution pairing"
)]
fn events(path: &Path, unreadable: &mut Unreadable) -> Result<ParsedFile, AppError> {
    let mut lines = unreadable.lines(
        path,
        records::Lines::new(BufReader::new(File::open(path).map_err(AppError::io)?)),
    );
    let (first_id, start) = read_header(&mut lines)?;
    let created_at = timestamp(&start.created_at)?;
    let mut updated_at = created_at;
    let mut workspace = start.context.filter(|w| !w.pending_git_context);
    let mut ids = crate::identities::Identities::default();
    ids.insert(&first_id)?;
    let mut heads = HashMap::<Option<String>, String>::new();
    let mut requested = HashSet::new();
    let mut executions = Executions::default();
    let mut messages = crate::messages::Builder::default();
    for line in lines {
        let record = event(&line?)?;
        let time = timestamp(&record.timestamp)?;
        if record.id.trim().is_empty()
            || record.parent_id.as_deref() == Some(&record.id)
            || !ids.insert(&record.id)?
        {
            return Err(AppError::configuration(
                "empty, duplicate or self-parented Copilot event identity",
            ));
        }
        if record.ephemeral {
            continue;
        }
        updated_at = updated_at.max(time);
        if matches!(record.payload, Payload::Start { .. }) {
            return Err(AppError::configuration("multiple Copilot session headers"));
        }
        // Legacy logs identify subagents by the parent tool call instead.
        let lane = record
            .agent_id
            .or_else(|| record.payload.parent_tool().map(str::to_owned));
        if lane.is_none() && workspace.is_none() {
            workspace = record.payload.workspace().cloned();
        }
        if matches!(record.payload, Payload::Cleared { .. }) {
            heads.remove(&lane);
        }
        let execution = executions.observe(&record.payload, lane.as_deref(), time)?;
        for Part { suffix, mut text } in record.payload.parts(lane.is_none(), &mut requested) {
            for result in &mut text.tools.tool_results {
                result.execution.clone_from(&execution);
            }
            if text.canonical.trim().is_empty() {
                continue;
            }
            let ordinal = i64::try_from(messages.len())
                .map_err(|_| AppError::internal("too many Copilot messages"))?;
            let mut identity = vec![Provider::Copilot.as_str(), &start.session_id, &record.id];
            if let Some(suffix) = &suffix {
                identity.push(suffix);
            }
            let id = crate::parsers::stable_id("message", &identity);
            messages.push(NormalizedMessage {
                source: None,
                attachments: Vec::new(),
                id: id.clone(),
                ordinal,
                context: heads
                    .get(&lane)
                    .cloned()
                    .map_or(MessageContext::Root, |id| MessageContext::Parent { id }),
                role: text.role,
                content: text.canonical,
                dialogue_text: Some(text.projection),
                created_at: Some(time),
                tools: text.tools,
                origin: crate::MessageOrigin::Person,
            })?;
            heads.insert(lane.clone(), id);
        }
    }
    let messages = messages.finish()?;
    let title = messages.summary()?.title;
    let (project, repository) = workspace.map_or((None, None), |w| {
        (
            Some(w.cwd).filter(|s| !s.is_empty()),
            w.repository.filter(|s| !s.is_empty()),
        )
    });
    Ok(ParsedFile {
        chat: Some(Chat {
            id: crate::parsers::stable_id(
                "session",
                &[Provider::Copilot.as_str(), &start.session_id],
            ),
            provider: Provider::Copilot,
            title_origin: None,
            timestamp_origins: None,
            claude_lineage: None,
            origin: crate::subagent::Origin::default(),
            source: SourceIdentity::file(path),
            project,
            repository,
            title,
            created_at: Some(created_at),
            updated_at: Some(updated_at),
            messages,
        }),
        malformed_records: 0,
        first_record_issue: None,
    })
}
