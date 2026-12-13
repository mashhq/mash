use super::{AppError, Identity, PgConnection, database, records};
use crate::records::citation::{self, Problem, Refusal};
use mash_model::message_origin::MessageOrigin;

#[derive(sqlx::FromRow)]
struct Source {
    id: String,
    chat_id: String,
    #[sqlx(try_from = "crate::history::value::Utf8")]
    content: String,
    role: String,
    origin: String,
    #[sqlx(try_from = "crate::history::value::OptionalUtf8")]
    repository: Option<String>,
    #[sqlx(try_from = "crate::history::value::OptionalUtf8")]
    project: Option<String>,
}

pub(super) fn requires_endorsement(body: &records::Body) -> bool {
    body.review == records::Review::Established && !body.details.agent_decided()
}

pub(super) fn agent_authored(
    body: &records::Body,
    sources: &[records::Evidence],
) -> Result<(), AppError> {
    if body.review == records::Review::Established
        && body.details.agent_decided()
        && !sources
            .iter()
            .any(|source| source.source_role == Some(crate::role::Role::Assistant))
    {
        return Err(AppError::usage(
            "an established agent decision must cite the agent's own message where it made the choice",
        ));
    }
    Ok(())
}

pub(super) fn keeps_author(previous: &records::Body, body: &records::Body) -> Result<(), AppError> {
    if matches!(previous.details, records::Details::Decision { .. })
        && !previous.details.agent_decided()
        && body.details.agent_decided()
    {
        return Err(AppError::usage(
            "an agent decision cannot replace the person's decision; record the person's new choice with their endorsement",
        ));
    }
    Ok(())
}

pub(super) async fn verify(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
    citations: &[records::Citation],
    endorsement: bool,
) -> Result<Vec<records::Evidence>, AppError> {
    if citations.is_empty() || citations.len() > 16 {
        return Err(AppError::usage("provide 1 to 16 source citations"));
    }
    let mut human = false;
    let mut sources = Vec::new();
    for (index, citation) in citations.iter().enumerate() {
        let refused = |problem| Refusal::new(index, problem).error();
        records::bounded_text(&citation.quote, 8192, "quote")?;
        if crate::redaction::private(&citation.quote) != citation.quote {
            return Err(AppError::usage("private spans cannot support records"));
        }
        let id = resolve(connection, identity, citation)
            .await?
            .map_err(refused)?;
        let source = sqlx::query_as::<_, Source>("SELECT m.id,m.chat_id,m.content,m.role,m.origin,c.repository,c.project FROM mash.message_details m JOIN mash.chats c ON c.group_id=m.group_id AND c.node_id=m.node_id AND c.id=m.chat_id WHERE m.group_id=$1 AND m.node_id=$2 AND m.id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&id).fetch_optional(&mut *connection).await.map_err(database)?
            .ok_or_else(|| refused(Problem::MessageMissing))?;
        let in_scope = match scope {
            records::Scope::Personal => true,
            // One address in any spelling: the hook reads it from Git, the
            // agent's own records may spell it another way.
            records::Scope::Repository { identity } => {
                source.repository.as_ref() == Some(identity)
                    || source.repository.as_deref().is_some_and(|recorded| {
                        let key = crate::projects::Key::repository(recorded);
                        key.is_some() && key == crate::projects::Key::repository(identity)
                    })
            }
            records::Scope::LocalProject { path } => source.project.as_ref() == Some(path),
            records::Scope::Chat { id } => source.chat_id == *id,
        };
        if !in_scope {
            return Err(refused(Problem::OutsideScope));
        }
        let fingerprint = blake3::hash(source.content.as_bytes()).to_hex().to_string();
        if citation
            .expected_fingerprint
            .as_ref()
            .is_some_and(|expected| expected != &fingerprint)
        {
            return Err(refused(Problem::MessageChanged));
        }
        // The message's own span, so the stored quote is verbatim in it.
        let quote = citation::find(&source.content, &citation.quote)
            .ok_or_else(|| refused(Problem::QuoteNotInMessage))?;
        if crate::redaction::private(quote) != quote {
            return Err(AppError::usage("private spans cannot support records"));
        }
        let quote = quote.to_owned();
        // Only words the person typed endorse. Hook output, task reports,
        // other sessions and programs also sit on the user side of a chat;
        // they can support a record as context but never establish it.
        human |= source.role == "user"
            && source.origin == MessageOrigin::Person.as_str()
            && citation.purpose == records::EvidenceUse::Endorsement;
        sources.push(records::Evidence {
            chat_id: source.chat_id,
            message_id: source.id,
            fingerprint,
            quote,
            purpose: Some(citation.purpose),
            source_role: Some(source.role.into()),
        });
    }
    if endorsement && !human {
        return Err(AppError::usage(
            "established decisions, preferences and notes require an endorsement citation quoting the person's own message, not hook, task, program or another agent's text; uncertain interpretations must remain candidates",
        ));
    }
    Ok(sources)
}

/// The message a citation names: its `message_id`, or the latest message
/// of the cited session in history holding the quote. An endorsement looks
/// only at what the person typed there, newest first.
async fn resolve(
    connection: &mut PgConnection,
    identity: &Identity,
    citation: &records::Citation,
) -> Result<Result<String, Problem>, AppError> {
    let Some(session) = &citation.session_id else {
        records::bounded(&citation.message_id, 512, "message ID")?;
        return Ok(Ok(citation.message_id.clone()));
    };
    if !citation.message_id.is_empty() {
        return Err(AppError::usage(
            "cite a message_id or a session_id, not both",
        ));
    }
    records::bounded(session, 512, "citation session ID")?;
    let chats: Vec<String> = sqlx::query_scalar("SELECT id FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND (id=$3 OR source_session=$3) ORDER BY id LIMIT 2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(session).fetch_all(&mut *connection).await.map_err(database)?;
    if chats.len() > 1 {
        return Err(AppError::usage(
            "cited session matches multiple chats; use its chat ID",
        ));
    }
    let Some(chat) = chats.first() else {
        return Ok(Err(Problem::SessionNotIndexed));
    };
    let role = (citation.purpose == records::EvidenceUse::Endorsement).then_some("user");
    let exact: Option<String> = sqlx::query_scalar("SELECT id FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND position($4 IN CASE WHEN $5::text IS NULL THEN content ELSE projection END)>0 AND ($5::text IS NULL OR role=$5) ORDER BY ($5::text IS NOT NULL AND origin='person') DESC,ordinal DESC LIMIT 1")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind(citation.quote.as_bytes()).bind(role)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    if let Some(id) = exact {
        return Ok(Ok(id));
    }
    // A quote that differs only in its line breaks or space runs: the
    // messages holding all of its longest words, checked here in order.
    let words = citation::words(&citation.quote, 8);
    if words.is_empty() {
        return Ok(Err(Problem::QuoteNotInSession));
    }
    let words: Vec<&[u8]> = words.iter().map(|word| word.as_bytes()).collect();
    let candidates: Vec<Candidate> = sqlx::query_as("SELECT id,CASE WHEN $5::text IS NULL THEN content ELSE projection END AS text FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND NOT EXISTS(SELECT 1 FROM unnest($4::bytea[]) w WHERE position(w IN CASE WHEN $5::text IS NULL THEN content ELSE projection END)=0) AND ($5::text IS NULL OR role=$5) ORDER BY ($5::text IS NOT NULL AND origin='person') DESC,ordinal DESC LIMIT 64")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind(&words).bind(role)
        .fetch_all(connection).await.map_err(database)?;
    Ok(candidates
        .into_iter()
        .find(|candidate| citation::find(&candidate.text, &citation.quote).is_some())
        .map(|candidate| candidate.id)
        .ok_or(Problem::QuoteNotInSession))
}

#[derive(sqlx::FromRow)]
struct Candidate {
    id: String,
    #[sqlx(try_from = "crate::history::value::Utf8")]
    text: String,
}
