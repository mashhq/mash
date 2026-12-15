use super::{AppError, HistoryStore, Identity, PgConnection, database, records};
use crate::history::value::OptionalUtf8;
use records::extraction::{Inspect, Request, Result as Receipt, State};
use sqlx::types::Json;

async fn source(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
    chat: &str,
) -> Result<String, AppError> {
    super::validate_scope(scope)?;
    records::bounded(chat, 512, "extraction chat ID")?;
    let (fingerprint,repository,project):(String,OptionalUtf8,OptionalUtf8)=sqlx::query_as("SELECT fingerprint,repository,project FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).fetch_optional(connection).await.map_err(database)?
        .ok_or_else(||records::conflict("extraction chat is missing or forgotten"))?;
    let in_scope = match scope {
        records::Scope::Personal => true,
        records::Scope::Chat { id } => id == chat,
        records::Scope::Repository { identity } => repository.0.as_ref() == Some(identity),
        records::Scope::LocalProject { path } => project.0.as_ref() == Some(path),
    };
    if !in_scope {
        return Err(AppError::usage(
            "extraction chat is outside the requested scope",
        ));
    }
    Ok(fingerprint)
}

pub(super) async fn checkpoint(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &Inspect,
) -> Result<State, AppError> {
    let source_fingerprint = source(connection, identity, &request.scope, &request.chat_id).await?;
    let processed_fingerprint:Option<String>=sqlx::query_scalar("SELECT source_fingerprint FROM mash.record_checkpoints WHERE group_id=$1 AND node_id=$2 AND scope=$3 AND chat_id=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(&request.scope)?).bind(&request.chat_id).fetch_optional(connection).await.map_err(database)?;
    let up_to_date = processed_fingerprint.as_ref() == Some(&source_fingerprint);
    Ok(State {
        source_fingerprint,
        processed_fingerprint,
        up_to_date,
    })
}

impl HistoryStore {
    pub async fn extraction_checkpoint(
        &self,
        identity: &Identity,
        request: &Inspect,
    ) -> Result<State, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let result = checkpoint(&mut transaction, identity, request).await?;
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }

    pub async fn extract_records(
        &self,
        identity: &Identity,
        request: &Request,
    ) -> Result<Receipt, AppError> {
        records::bounded(&request.operation_id, 256, "extraction operation ID")?;
        let serialized = records::encode(request)?;
        if request.records.len() > 64 || serialized.len() > 2_000_000 {
            return Err(AppError::usage(
                "extraction accepts at most 64 records and 2000000 request bytes",
            ));
        }
        let digest = blake3::hash(serialized.as_bytes()).to_hex().to_string();
        // Its checkpoint names the chat's ingested version: the machine lock
        // keeps ingestion from committing another before this does.
        let mut transaction = self.write_both(identity).await?;
        let previous:Option<(String,Json<Receipt>)>=sqlx::query_as("SELECT request_digest,result FROM mash.record_extractions WHERE group_id=$1 AND node_id=$2 AND operation_id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).fetch_optional(&mut *transaction).await.map_err(database)?;
        if let Some((saved, result)) = previous {
            if saved != digest {
                return Err(records::conflict(
                    "extraction operation ID was already used for a different request",
                ));
            }
            let mut result = result.0;
            super::suggestions::attach(&mut transaction, identity, &mut result.records).await?;
            return Ok(result);
        }
        let fingerprint =
            source(&mut transaction, identity, &request.scope, &request.chat_id).await?;
        if fingerprint != request.source_fingerprint {
            return Err(records::conflict(
                "chat changed since extraction began; reread before committing",
            ));
        }
        let timestamp = super::now()?;
        let operation_hash = blake3::hash(request.operation_id.as_bytes()).to_hex();
        let mut records = Vec::new();
        for (index, draft) in request.records.iter().enumerate() {
            validate_draft(&mut transaction, identity, &request.chat_id, draft).await?;
            let mutation = records::Mutation {
                operation_id: format!("extraction/{operation_hash}/{index}"),
                change: records::Change::Create {
                    scope: request.scope.clone(),
                    body: draft.body.clone(),
                    evidence: draft.evidence.clone(),
                    on_duplicate: draft.on_duplicate.clone(),
                },
            };
            records.push(
                super::changes::apply(&mut transaction, identity, &mutation, timestamp).await?,
            );
        }
        sqlx::query("INSERT INTO mash.record_checkpoints(group_id,node_id,scope,chat_id,source_fingerprint) VALUES($1,$2,$3,$4,$5) ON CONFLICT(group_id,node_id,scope,chat_id) DO UPDATE SET source_fingerprint=excluded.source_fingerprint")
            .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(&request.scope)?).bind(&request.chat_id).bind(&fingerprint).execute(&mut *transaction).await.map_err(database)?;
        let mut result = Receipt {
            source_fingerprint: fingerprint,
            records,
        };
        sqlx::query("INSERT INTO mash.record_extractions(group_id,node_id,operation_id,request_digest,result) VALUES($1,$2,$3,$4,$5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).bind(digest).bind(Json(&result)).execute(&mut *transaction).await.map_err(database)?;
        super::mutation::bump(&mut transaction, identity).await?;
        super::suggestions::attach(&mut transaction, identity, &mut result.records).await?;
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }
}

async fn validate_draft(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    draft: &records::extraction::Draft,
) -> Result<(), AppError> {
    if draft.body.review != records::Review::Candidate {
        return Err(AppError::usage(
            "extraction creates candidates only; review them explicitly before establishing conclusions",
        ));
    }
    for citation in &draft.evidence {
        if citation.session_id.is_some() {
            return Err(AppError::usage(
                "extraction cites reviewed messages by message_id",
            ));
        }
        let in_chat:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=$4)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind(&citation.message_id).fetch_one(&mut *connection).await.map_err(database)?;
        if !in_chat {
            return Err(AppError::usage(
                "extraction evidence must belong to the reviewed chat",
            ));
        }
    }
    Ok(())
}
