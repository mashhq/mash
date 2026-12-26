use crate::{AppError, history::database, shared::server::Identity};
use mash_ingest::ingestion::{Chat, Source, Stamp};
use sqlx::{FromRow, PgConnection, types::Json};

mod contribution;
pub(in crate::history) mod reconcile;
mod stream;

/// A source's stored contribution before a commit: the chat it fed, its
/// metadata, and the keys its selection and scoping compare against.
type Previous = (Option<String>, Option<Json<serde_json::Value>>, i64, i32);

#[derive(FromRow)]
pub(super) struct Attempt {
    pub(super) scan_id: String,
    pub(super) provider: String,
    pub(super) source_key: String,
    pub(super) stamp: Json<Stamp>,
    metadata: Option<Json<Chat>>,
    messages: i64,
    base_messages: Option<i64>,
    base_chain: Option<String>,
    base_lineage: Option<String>,
}

/// What a delta's base no longer matching tells the client; the commit is
/// rejected like any other, and the client sends the whole source.
pub(super) const STALE_BASE: &str =
    "the service no longer holds the source prefix this delta continues";

#[tracing::instrument(name = "history_commit_source", skip_all, fields(messages = count))]
pub(super) async fn source(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    count: u64,
) -> Result<(), AppError> {
    let staged = sqlx::query_as::<_, Attempt>("SELECT scan_id,provider,source_key,stamp,metadata,messages,base_messages,base_chain,base_lineage FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).fetch_optional(&mut *connection).await.map_err(database)?
        .ok_or_else(|| AppError::usage("source attempt does not exist"))?;
    if u64::try_from(staged.messages).ok() != Some(count) {
        return Err(AppError::usage(
            "source commit count differs from staged messages",
        ));
    }
    let source = Source {
        provider: staged
            .provider
            .parse()
            .map_err(|_| AppError::database_data("invalid source provider"))?,
        key: staged.source_key,
    };
    super::scans::verify(
        connection,
        identity,
        &staged.scan_id,
        &source,
        &staged.stamp,
    )
    .await?;
    let Some(metadata) = staged.metadata else {
        remove(connection, identity, &source, Some(&staged.stamp)).await?;
        super::scans::seen(connection, identity, &staged.scan_id, &source.key, false).await?;
        return super::sources::abort(connection, identity, attempt).await;
    };
    let base = staged
        .base_messages
        .zip(staged.base_chain)
        .map(|(messages, chain)| contribution::Base { messages, chain });
    if let Some(base) = &base
        && !contribution::holds(
            connection,
            identity,
            &source,
            &metadata.id,
            staged.stamp.interpretation_version,
            base,
        )
        .await?
    {
        return Err(AppError::usage(STALE_BASE));
    }
    if base
        .as_ref()
        .map_or(0, |base| base.messages)
        .saturating_add(staged.messages)
        > i64::try_from(mash_ingest::ingestion::MAX_SOURCE_MESSAGES).unwrap_or(i64::MAX)
    {
        return Err(AppError::usage("source message limit exceeded"));
    }
    let (
        previous_chat,
        previous_metadata,
        previous_modified_ns,
        previous_interpretation,
        selected,
        tombstoned,
    ) = previous(connection, identity, &source, &metadata.id).await?;
    // Kept in place, so its stored messages and lineage are kept or replaced
    // by difference rather than dropped with it.
    sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,chat_id,metadata,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT(group_id,node_id,provider,source_key) DO UPDATE SET chat_id=EXCLUDED.chat_id,metadata=EXCLUDED.metadata,stamp=EXCLUDED.stamp,modified_ns=EXCLUDED.modified_ns,interpretation_version=EXCLUDED.interpretation_version")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key).bind(&metadata.id)
        .bind(crate::history::value::JsonText(&metadata.0)).bind(&staged.stamp).bind(staged.stamp.modified_ns).bind(i64::from(staged.stamp.interpretation_version))
        .execute(&mut *connection).await.map_err(database)?;
    let diff =
        contribution::messages(connection, identity, attempt, &source, base.as_ref()).await?;
    let lineage_changed = contribution::lineage(
        connection,
        identity,
        attempt,
        &source,
        staged.base_lineage.as_deref().filter(|_| base.is_some()),
    )
    .await?;
    sqlx::query("INSERT INTO mash.attachments(group_id,node_id,digest,content) SELECT group_id,node_id,digest,content FROM mash.ingestion_attachments WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3 ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).execute(&mut *connection).await.map_err(database)?;
    // Its staging, copied above, goes before the chat is written: writing
    // the chat ends by taking the group's lock (`projects::chat`), which
    // every record write in the group also takes, so nothing as long as
    // deleting a large source's staged rows may follow it.
    super::sources::abort(connection, identity, attempt).await?;
    let scope = scope(
        &staged.provider,
        staged.stamp.modified_ns,
        staged.stamp.interpretation_version,
        &source,
        &metadata,
        previous_chat.as_deref(),
        previous_metadata.as_ref(),
        previous_modified_ns,
        previous_interpretation,
        selected.as_deref(),
        tombstoned,
        diff,
        lineage_changed,
    );
    reconcile::chat(connection, identity, &metadata.id, scope).await?;
    if let Some(previous) = previous_chat.filter(|id| id != &metadata.id) {
        reconcile::chat(connection, identity, &previous, reconcile::Scope::Full).await?;
    }
    super::scans::seen(connection, identity, &staged.scan_id, &source.key, false).await
}

/// Whether this commit can have changed the chat's derivation, from what
/// the source contributed before it and the difference it applied. The
/// chat is derived from the newest contribution: the derivation is
/// untouched when the selected source is this one and nothing it holds
/// changed, or when another source stays selected (this source's ordering
/// key is unchanged) and the provider's derivation reads only the selected
/// source — Claude Code's reads every contribution, so it never takes the
/// second case. A tombstoned chat always reconciles whole.
#[expect(
    clippy::too_many_arguments,
    reason = "one decision over the commit's facts"
)]
fn scope(
    provider: &str,
    modified_ns: i64,
    interpretation_version: u32,
    source: &Source,
    metadata: &Chat,
    previous_chat: Option<&str>,
    previous_metadata: Option<&serde_json::Value>,
    previous_modified_ns: Option<i64>,
    previous_interpretation: Option<i64>,
    selected: Option<&str>,
    tombstoned: bool,
    diff: contribution::Diff,
    lineage_changed: bool,
) -> reconcile::Scope {
    let same_chat = previous_chat == Some(metadata.id.as_str());
    let metadata_same =
        same_chat && previous_metadata == serde_json::to_value(metadata).ok().as_ref();
    let interpretation_same =
        same_chat && previous_interpretation == Some(i64::from(interpretation_version));
    let was_selected = selected == Some(source.key.as_str());
    let stays_unselected = !was_selected
        && selected.is_some()
        && previous_modified_ns == Some(modified_ns)
        && provider != crate::provider::Provider::ClaudeCode.as_str();
    if !tombstoned
        && diff.unchanged()
        && !lineage_changed
        && metadata_same
        && interpretation_same
        && (was_selected || stays_unselected)
    {
        reconcile::Scope::Unchanged
    } else {
        reconcile::Scope::Full
    }
}

/// What a source contributed before this commit, which source the chat is
/// currently derived from, and whether the chat is tombstoned: together
/// with the difference the commit applies, they decide the scope the
/// chat's reconciliation needs (see `scope`).
async fn previous(
    connection: &mut PgConnection,
    identity: &Identity,
    source: &Source,
    chat: &str,
) -> Result<
    (
        Option<String>,
        Option<serde_json::Value>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        bool,
    ),
    AppError,
> {
    let previous: Option<Previous> = sqlx::query_as("SELECT chat_id,metadata,modified_ns,interpretation_version FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    let (previous_chat, previous_metadata, previous_modified_ns, previous_interpretation) =
        match &previous {
            Some((chat_id, metadata, modified_ns, interpretation)) => (
                chat_id.clone(),
                metadata.as_ref().map(|metadata| metadata.0.clone()),
                Some(*modified_ns),
                Some(i64::from(*interpretation)),
            ),
            None => (None, None, None, None),
        };
    let selected: Option<String> = sqlx::query_scalar("SELECT source_key FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY modified_ns DESC,source_key LIMIT 1")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    let tombstoned: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND chat_id=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(chat)
        .fetch_one(&mut *connection).await.map_err(database)?;
    Ok((
        previous_chat,
        previous_metadata,
        previous_modified_ns,
        previous_interpretation,
        selected,
        tombstoned,
    ))
}

pub(super) async fn remove(
    connection: &mut PgConnection,
    identity: &Identity,
    source: &Source,
    stamp: Option<&Stamp>,
) -> Result<bool, AppError> {
    let chat: Option<Option<String>> = sqlx::query_scalar("DELETE FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4 RETURNING chat_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    if let Some(stamp) = stamp {
        sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
            .bind(Json(stamp)).bind(stamp.modified_ns).bind(i64::from(stamp.interpretation_version))
            .execute(&mut *connection).await.map_err(database)?;
    }
    if let Some(chat) = chat.flatten() {
        reconcile::chat(connection, identity, &chat, reconcile::Scope::Full).await?;
        return Ok(true);
    }
    Ok(false)
}
