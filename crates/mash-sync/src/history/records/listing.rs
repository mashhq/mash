//! One ordered page of records across the group: newest first, or with a
//! ranked query the best match first.
use super::{
    HistoryStore, Identity, database, now, reading, reads, search_text, validate_scope, validity,
};
use crate::{AppError, records};
use sqlx::{PgConnection, types::Json};

/// A record on the page and whether the query's words are in its statement,
/// its rationale and its quotes.
type Found = (String, String, bool, bool, bool);

impl HistoryStore {
    /// One ordered page across the group, optionally restricted to one machine.
    pub async fn list_records(
        &self,
        identity: &Identity,
        request: &records::List,
    ) -> Result<records::Page, AppError> {
        let limit = validate(request)?;
        // Ranked, a query is words found anywhere in the record; otherwise it
        // is the phrase in the statement.
        let query = request.query.as_deref();
        let words = match query.filter(|_| request.ranked).map(search_text::query) {
            // Punctuation alone names no word, so it finds nothing.
            Some(None) => {
                return Ok(records::Page {
                    records: Vec::new(),
                    next_offset: None,
                    next_cursor: None,
                });
            }
            Some(words) => words,
            None => None,
        };
        let timestamp = now()?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let ids = page(
            &mut transaction,
            identity,
            request,
            words.as_ref(),
            timestamp,
        )
        .await?;
        let mut next_offset = (ids.len() > limit).then_some(request.offset + limit);
        let mut found = Vec::new();
        let mut bytes = 0;
        for (position, (node, id, statement, rationale, quote)) in
            ids.into_iter().take(limit).enumerate()
        {
            let scope = Identity {
                node_id: node,
                ..identity.clone()
            };
            let get = records::Get {
                id,
                ..Default::default()
            };
            let mut record = reading::read(&mut transaction, &scope, &get).await?;
            record.matched = search_text::fields(statement, rationale, quote);
            // At a past time a record since superseded or withdrawn still held.
            let in_use = |body: &records::Body| match request.as_of {
                Some(_) => body.details.current() || validity::ended(&body.details),
                None => body.applies_at(timestamp),
            };
            if !request.include_inactive
                && !record.revisions.first().is_some_and(|revision| {
                    revision.body.review == records::Review::Established
                        && in_use(&revision.body)
                        && revision.evidence_current
                })
            {
                continue;
            }
            validity::stamp(&mut transaction, &scope, &mut record).await?;
            if request
                .as_of
                .is_some_and(|at| !validity::held(record.valid_from, record.valid_until, at))
            {
                continue;
            }
            let size = records::encode(&record)?.len();
            if bytes + size > 28 * 1024 * 1024 && !found.is_empty() {
                next_offset = Some(request.offset + position);
                break;
            }
            bytes += size;
            found.push(record);
        }
        if request.reads {
            let chat = recalled(identity, request);
            reads::attach(&mut transaction, &identity.group_id, &mut found, chat).await?;
        }
        let mut listed: Vec<&mut records::Record> = found.iter_mut().collect();
        crate::history::projects::stamp(&mut transaction, &identity.group_id, &mut listed).await?;
        transaction.commit().await.map_err(database)?;
        Ok(records::Page {
            records: found,
            next_offset,
            next_cursor: None,
        })
    }
}

/// The chat whose reads the request asks for, with its machine.
fn recalled<'a>(identity: &'a Identity, request: &'a records::List) -> Option<(&'a str, &'a str)> {
    let recalled = request.recalled_in.as_ref()?;
    let node = recalled.node_id.as_deref().unwrap_or(&identity.node_id);
    Some((recalled.chat.as_str(), node))
}

/// The page size, once the request is one this list can answer.
fn validate(request: &records::List) -> Result<usize, AppError> {
    let limit = request.limit.unwrap_or(20);
    if !(1..=100).contains(&limit) || request.offset > 100_000 || request.cursor.is_some() {
        return Err(AppError::usage(
            "record limit must be 1..100 and offset at most 100000",
        ));
    }
    if let Some(scope) = &request.scope {
        validate_scope(scope)?;
    }
    if let Some(query) = &request.query {
        records::bounded_text(query, 1024, "record query")?;
    }
    if request.chats.len() > 50 {
        return Err(AppError::usage("record chats must name at most 50 chats"));
    }
    let recalled = request.recalled_in.iter();
    let named =
        recalled.flat_map(|recalled| std::iter::once(&recalled.chat).chain(&recalled.node_id));
    for chat in request.chat.iter().chain(&request.chats).chain(named) {
        records::bounded(chat, 512, "record chat ID")?;
    }
    if request.as_of.is_some_and(|at| at < 0) {
        return Err(AppError::usage("as_of must be a time in Unix milliseconds"));
    }
    Ok(limit)
}

/// The page's records and one more, when there is one. With `words`, records
/// in force and established come first, then the best rank; without, every
/// rank is null and the order is newest first.
async fn page(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &records::List,
    words: Option<&search_text::Query>,
    timestamp: i64,
) -> Result<Vec<Found>, AppError> {
    let sql = format!(
        "SELECT r.node_id,r.id,{statement},{rationale},{quote} FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND ($2::text IS NULL OR r.node_id=$2) AND ($3::text[] IS NULL OR r.scope=ANY($3) OR (r.scope=ANY($15) AND r.node_id=$16)) AND ($4::text[] IS NULL OR position((SELECT string_agg(convert_to(lower(part),'UTF8'),decode('00','hex') ORDER BY ordinal) FROM unnest($4::text[]) WITH ORDINALITY AS parts(part,ordinal)) IN v.statement_lower)>0) AND ($5::jsonb IS NULL OR r.kind=$5 #>> '{{}}') AND ($6::jsonb IS NULL OR mash.effective_body(v)->'details'->>'state'=$6 #>> '{{}}') AND ($7::jsonb IS NULL OR mash.effective_body(v)->>'review'=$7 #>> '{{}}') AND ($8::text[] IS NULL OR EXISTS(SELECT 1 FROM mash.record_evidence e WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.chat_id=ANY($8))) AND ($11::text IS NULL OR v.search_text@@to_tsquery('pg_catalog.simple'::regconfig,$11)) AND ($14::jsonb IS NULL OR (SELECT c.provider FROM mash.record_evidence e JOIN mash.chats c ON c.group_id=e.group_id AND c.node_id=e.node_id AND c.id=e.chat_id WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.revision=1 ORDER BY coalesce(e.purpose='endorsement',false) DESC,e.position LIMIT 1)=$14 #>> '{{}}') AND ($17::text IS NULL OR EXISTS(SELECT 1 FROM mash.usage_events e WHERE e.group_id=r.group_id AND e.outcome='ok' AND e.operation IN ('recall_records','list_records','get_record') AND e.results @> jsonb_build_array(jsonb_build_object('node',r.node_id,'record',r.id)) AND {in_chat})) ORDER BY ($11::text IS NOT NULL AND mash.effective_body(v)->>'review'='established' AND mash.effective_body(v)->'details'->>'state' IN ('accepted','active')) DESC,{score} DESC NULLS LAST,v.recorded_at DESC,r.node_id,r.id LIMIT $9 OFFSET $10",
        statement = search_text::matches('a', 12),
        rationale = search_text::matches('b', 12),
        quote = search_text::matches('c', 12),
        score = search_text::score(11, 13),
        in_chat = reads::in_chat(17, 18),
    );
    // A scope lists its project's records, whichever address they are under.
    let covered = match &request.scope {
        Some(scope) => Some(crate::history::projects::scoped(connection, identity, scope).await?),
        None => None,
    };
    let limit = request.limit.unwrap_or(20);
    let phrase = request.query.as_ref().filter(|_| words.is_none());
    let chats: Vec<&String> = request.chat.iter().chain(&request.chats).collect();
    let recalled = recalled(identity, request);
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&identity.group_id)
        .bind(&request.node_id)
        .bind(covered.as_ref().map(|covered| &covered.shared))
        .bind(phrase.map(|query| query.split('\0').collect::<Vec<_>>()))
        .bind(request.kind.map(Json))
        .bind(request.state.map(Json))
        .bind(request.review.map(Json))
        .bind((!chats.is_empty()).then_some(chats))
        .bind(i64::try_from(limit + 1).unwrap_or(101))
        .bind(i64::try_from(request.offset).unwrap_or(100_001))
        .bind(words.map(|words| words.all.as_str()))
        .bind(words.map(|words| words.any.as_str()))
        .bind(timestamp)
        .bind(request.agent.map(Json))
        .bind(covered.as_ref().map(|covered| &covered.local))
        .bind(&identity.node_id)
        .bind(recalled.map(|(chat, _)| chat))
        .bind(recalled.map(|(_, node)| node))
        .fetch_all(connection)
        .await
        .map_err(database)
}
