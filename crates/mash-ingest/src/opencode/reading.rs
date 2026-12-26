//! Read provider records and build canonical messages.
use super::{
    AppError, Assistant, Budget, Chat, Compaction, Connection, Content, Deserialize, Kind,
    LegacyMessage, NormalizedMessage, OptionalExtension, ParsedFile, Piece, Pieces, Provider, Role,
    Session, Shell, SourceIdentity, Text, User, has_table, limits, session_table, sqlite_source,
    stored,
};

fn current(
    connection: &Connection,
    source: &SourceIdentity,
    session: &str,
    budget: &mut Budget,
) -> Result<Vec<NormalizedMessage>, AppError> {
    let mut statement = connection
        .prepare(
            "SELECT id,type,time_created,data,length(CAST(data AS BLOB)) AS bytes,
             length(CAST(data AS BLOB))+length(CAST(id AS BLOB))+length(CAST(type AS BLOB)) AS input_bytes
        FROM session_message WHERE session_id=?1 ORDER BY seq,id",
        )
        .map_err(AppError::database)?;
    let mut rows = statement.query([session]).map_err(AppError::database)?;
    let mut messages = Vec::new();
    let apart = has_table(connection, "session_part")?;
    while let Some(row) = rows.next().map_err(AppError::database)? {
        budget.read(row.get("input_bytes").map_err(AppError::database)?)?;
        let kind: String = row.get("type").map_err(AppError::database)?;
        let kind = Kind::deserialize(
            serde::de::value::StrDeserializer::<serde::de::value::Error>::new(&kind),
        )
        .map_err(|_| AppError::configuration("invalid OpenCode message type"))?;
        let pieces = match kind {
            Kind::User => {
                let user: User = sqlite_source::bounded_json(row)?;
                let mut content = Content::text(user.text, true)?;
                for file in user.files {
                    let Some(uri) = file.uri else {
                        continue;
                    };
                    content.attachments.push(crate::attachments::url(
                        file.name.as_deref().unwrap_or("file"),
                        &uri,
                    ));
                    content.append(
                        format!(
                            "File {}: {}\n{}",
                            file.name.unwrap_or_default(),
                            uri,
                            file.description.unwrap_or_default()
                        ),
                        None,
                    )?;
                }
                vec![Piece::whole(Role::User, content)]
            }
            Kind::Assistant => {
                let mut pieces = Pieces::new(Role::Assistant);
                let assistant = sqlite_source::bounded_json::<Assistant>(row)?;
                let model = crate::tools::ModelAttribution::observed(
                    assistant.model.as_ref().map(|model| model.id.as_str()),
                );
                let mut parts = assistant.content;
                if apart {
                    let id: String = row.get("id").map_err(AppError::database)?;
                    parts.extend(stored::parts(connection, &id, budget)?);
                }
                for (index, part) in parts.into_iter().enumerate() {
                    pieces.part(&index.to_string(), part)?;
                }
                pieces
                    .finish()
                    .into_iter()
                    .map(|mut piece| {
                        if piece.role == Role::Assistant {
                            piece.tools.model.clone_from(&model);
                        }
                        piece
                    })
                    .collect()
            }
            // Synthetic messages are written by OpenCode, never by the person:
            // context beside the system's own, not a prompt.
            Kind::Synthetic | Kind::System => vec![Piece::whole(
                Role::System,
                Content::text(sqlite_source::bounded_json::<Text>(row)?.text, false)?,
            )],
            Kind::Shell => {
                let shell = sqlite_source::bounded_json::<Shell>(row)?;
                vec![Piece::whole(
                    Role::Tool,
                    Content::text(
                        format!("Command: {}\n{}", shell.command, shell.output),
                        false,
                    )?,
                )]
            }
            Kind::Compaction => {
                let compaction = sqlite_source::bounded_json::<Compaction>(row)?;
                let mut text = format!("Compaction: {}", compaction.summary);
                if let Some(recent) = compaction.recent {
                    text.push('\n');
                    text.push_str(&recent);
                }
                vec![Piece::whole(Role::System, Content::text(text, false)?)]
            }
            Kind::AgentSwitched | Kind::ModelSwitched | Kind::Unknown => continue,
        };
        let id: String = row.get("id").map_err(AppError::database)?;
        let created = row.get("time_created").map_err(AppError::database)?;
        for piece in pieces {
            normalize(source, &id, created, piece, &mut messages, budget)?;
        }
    }
    Ok(messages)
}

fn legacy(
    connection: &Connection,
    source: &SourceIdentity,
    session: &str,
    budget: &mut Budget,
) -> Result<Vec<NormalizedMessage>, AppError> {
    let mut statement = connection
        .prepare(
            "SELECT id,time_created,data,length(CAST(data AS BLOB)) AS bytes,
             length(CAST(data AS BLOB))+length(CAST(id AS BLOB)) AS input_bytes
        FROM message WHERE session_id=?1 ORDER BY time_created,id",
        )
        .map_err(AppError::database)?;
    let mut parts = connection
        .prepare(
            "SELECT id,data,length(CAST(data AS BLOB)) AS bytes FROM part
        WHERE message_id=?1 AND session_id=?2 ORDER BY id",
        )
        .map_err(AppError::database)?;
    let mut rows = statement.query([session]).map_err(AppError::database)?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next().map_err(AppError::database)? {
        budget.read(row.get("input_bytes").map_err(AppError::database)?)?;
        let id: String = row.get("id").map_err(AppError::database)?;
        let message: LegacyMessage = sqlite_source::bounded_json(row)?;
        let model = if message.role == Role::Assistant {
            crate::tools::ModelAttribution::observed(message.model_id.as_deref())
        } else {
            None
        };
        let mut pieces = Pieces::new(message.role);
        let mut fragments = parts
            .query([id.as_str(), session])
            .map_err(AppError::database)?;
        while let Some(fragment) = fragments.next().map_err(AppError::database)? {
            budget.read(fragment.get("bytes").map_err(AppError::database)?)?;
            let key: String = fragment.get("id").map_err(AppError::database)?;
            pieces.part(&key, sqlite_source::bounded_json(fragment)?)?;
        }
        let created = row.get("time_created").map_err(AppError::database)?;
        for mut piece in pieces.finish() {
            if piece.role == Role::Assistant {
                piece.tools.model.clone_from(&model);
            }
            normalize(source, &id, created, piece, &mut messages, budget)?;
        }
    }
    Ok(messages)
}

pub fn parse(source: &SourceIdentity) -> Result<ParsedFile, AppError> {
    let session = source
        .session
        .as_deref()
        .ok_or_else(|| AppError::configuration("OpenCode requires a session identity"))?;
    let connection = sqlite_source::open(&source.path)?;
    let table = session_table(&connection, session)?
        .ok_or_else(|| AppError::configuration("OpenCode session disappeared; retry index"))?;
    let mut budget = Budget::default();
    let metadata_bytes: i64 = connection
        .query_row(
            &format!(
                "SELECT COALESCE(length(CAST(s.title AS BLOB)),0)
          +COALESCE(length(CAST(s.directory AS BLOB)),0)
          +COALESCE(length(CAST(p.worktree AS BLOB)),0)
          +COALESCE(length(CAST(p.vcs AS BLOB)),0)
        FROM {table} s JOIN project p ON p.id=s.project_id WHERE s.id=?1"
            ),
            [session],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::database)?
        .ok_or_else(|| AppError::configuration("OpenCode session disappeared; retry index"))?;
    if metadata_bytes > sqlite_source::MAX_RECORD_BYTES {
        return Err(limits::invalid());
    }
    budget.read(metadata_bytes)?;
    let metadata = connection
        .query_row(
            &format!(
                "SELECT s.title,s.directory,p.worktree,p.vcs,s.time_created,s.time_updated
        FROM {table} s JOIN project p ON p.id=s.project_id WHERE s.id=?1"
            ),
            [session],
            |row| {
                let vcs: Option<String> = row.get("vcs")?;
                Ok(Session {
                    title: row.get("title")?,
                    project: row.get("directory")?,
                    repository: if vcs.as_deref() == Some("git") {
                        Some(row.get("worktree")?)
                    } else {
                        None
                    },
                    created_at: row.get("time_created")?,
                    updated_at: row.get("time_updated")?,
                })
            },
        )
        .optional()
        .map_err(AppError::database)?
        .ok_or_else(|| AppError::configuration("OpenCode session disappeared; retry index"))?;
    if metadata.created_at < 0 || metadata.updated_at < 0 {
        return Err(AppError::configuration(
            "invalid OpenCode session timestamp",
        ));
    }
    let messages = if stored::uses_current(&connection, session)? {
        current(&connection, source, session, &mut budget)?
    } else if stored::uses_legacy(&connection, session)? {
        legacy(&connection, source, session, &mut budget)?
    } else {
        Vec::new()
    };
    Ok(ParsedFile {
        chat: Some(Chat {
            id: crate::parsers::stable_id(
                "conversation",
                &[Provider::Opencode.as_str(), &source.key()],
            ),
            provider: Provider::Opencode,
            title_origin: None,
            timestamp_origins: None,
            claude_lineage: None,
            origin: crate::subagent::Origin::default(),
            source: source.clone(),
            title: metadata.title.filter(|title| !title.trim().is_empty()),
            project: (!metadata.project.is_empty()).then_some(metadata.project),
            repository: metadata.repository,
            created_at: Some(metadata.created_at),
            updated_at: Some(metadata.updated_at),
            messages: crate::messages::Messages::stage(messages)?,
        }),
        malformed_records: 0,
        first_record_issue: None,
    })
}

fn normalize(
    source: &SourceIdentity,
    id: &str,
    created: i64,
    piece: Piece,
    messages: &mut Vec<NormalizedMessage>,
    budget: &mut Budget,
) -> Result<(), AppError> {
    let Piece {
        suffix,
        role,
        content,
        tools,
    } = piece;
    if created < 0 {
        return Err(AppError::configuration(
            "invalid OpenCode message timestamp",
        ));
    }
    let canonical = content.canonical.join("\n");
    if canonical.trim().is_empty() {
        return Ok(());
    }
    let key = source.key();
    let mut identity = vec![Provider::Opencode.as_str(), &key, id];
    identity.extend(suffix.as_deref());
    let message = NormalizedMessage {
        source: None,
        attachments: content.attachments,
        id: crate::parsers::stable_id("message", &identity),
        ordinal: i64::try_from(messages.len())
            .map_err(|_| AppError::internal("too many OpenCode messages"))?,
        context: crate::message_context::MessageContext::Linear,
        dialogue_text: Some(
            crate::dialogue::visible(&role, &content.prose.join("\n")).into_owned(),
        ),
        role,
        content: canonical,
        created_at: Some(created),
        tools,
        origin: crate::MessageOrigin::Person,
    };
    // A call's arguments are held twice: as text and as structured input.
    budget.retain(
        std::mem::size_of::<NormalizedMessage>()
            + message.id.len()
            + message.content.len()
            + if message.tools.tool_calls.is_empty() {
                0
            } else {
                message.content.len()
            }
            + message.dialogue_text.as_ref().map_or(0, String::len),
    )?;
    messages.push(message);
    Ok(())
}
