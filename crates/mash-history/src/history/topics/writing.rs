//! Writing a group's topics: phrases added and removed, a rebuilt hierarchy
//! replacing the stored one, names written, and a forgotten chat's phrases
//! and the names shown them cleared.
use super::{HierarchyRow, NewPhrase, PhraseKey, TopicKind, TopicName, TopicRow, chat_key};
use crate::AppError;
use crate::history::{HistoryStore, database};
use crate::shared::server::Identity;
use sqlx::PgConnection;

impl HistoryStore {
    /// Remove phrases the group's chats no longer name, and add new ones,
    /// each placed in the topic it joined or left to the next rebuild. A
    /// phrase of a chat that is gone or forgotten is not added: the chat's
    /// row is locked while it is, as an annotation's keep locks it.
    pub async fn sync_topic_phrases(
        &self,
        group: &str,
        kind: TopicKind,
        recipe: &str,
        remove: &[PhraseKey],
        add: &[NewPhrase],
    ) -> Result<u64, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SELECT set_config('lock_timeout','10s',true)")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        for key in remove {
            sqlx::query(
                "DELETE FROM mash.topic_phrases
                 WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND phrase=$4 AND kind=$5",
            )
            .bind(group)
            .bind(&key.node_id)
            .bind(&key.chat_id)
            .bind(&key.phrase)
            .bind(kind.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        let mut added = 0;
        let now = jiff::Timestamp::now().as_millisecond();
        for phrase in add {
            let held: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3 FOR SHARE",
            )
            .bind(group)
            .bind(&phrase.key.node_id)
            .bind(&phrase.key.chat_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database)?;
            if held.is_none() {
                continue;
            }
            let (topic, similarity) = match &phrase.placed {
                Some((topic, similarity)) => (Some(topic.as_str()), Some(*similarity)),
                None => (None, None),
            };
            added += sqlx::query(
                "INSERT INTO mash.topic_phrases(group_id,node_id,chat_id,phrase,recipe,vector,
                     topic_id,similarity,added_at,kind)
                 SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10
                 WHERE NOT EXISTS (SELECT 1 FROM mash.tombstones t
                                   WHERE (t.group_id,t.node_id,t.chat_id)=($1,$2,$3))
                 ON CONFLICT (group_id,node_id,chat_id,kind,phrase) DO UPDATE
                    SET recipe=EXCLUDED.recipe,vector=EXCLUDED.vector,
                        topic_id=EXCLUDED.topic_id,similarity=EXCLUDED.similarity",
            )
            .bind(group)
            .bind(&phrase.key.node_id)
            .bind(&phrase.key.chat_id)
            .bind(&phrase.key.phrase)
            .bind(recipe)
            .bind(&phrase.vector)
            .bind(topic)
            .bind(similarity)
            .bind(now)
            .bind(kind.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(database)?
            .rows_affected();
        }
        transaction.commit().await.map_err(database)?;
        Ok(added)
    }

    /// Replace the group's topics with a rebuilt hierarchy, and place every
    /// phrase it grouped; a phrase it did not group (added since it read
    /// them) is left unplaced. In one transaction, which ends by clearing
    /// any name shown a chat forgotten meanwhile.
    pub async fn replace_topics(
        &self,
        group: &str,
        kind: TopicKind,
        hierarchy: &HierarchyRow,
        topics: &[TopicRow],
        placements: &[(PhraseKey, String, f32)],
    ) -> Result<(), AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("DELETE FROM mash.topics WHERE group_id=$1 AND kind=$2")
            .bind(group)
            .bind(kind.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        for topic in topics {
            insert_topic(&mut transaction, group, kind, topic).await?;
        }
        sqlx::query(
            "UPDATE mash.topic_phrases SET topic_id=NULL,similarity=NULL
             WHERE group_id=$1 AND kind=$2",
        )
        .bind(group)
        .bind(kind.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        for chunk in placements.chunks(2000) {
            let nodes: Vec<&str> = chunk.iter().map(|(key, ..)| key.node_id.as_str()).collect();
            let chats: Vec<&str> = chunk.iter().map(|(key, ..)| key.chat_id.as_str()).collect();
            let phrases: Vec<&str> = chunk.iter().map(|(key, ..)| key.phrase.as_str()).collect();
            let ids: Vec<&str> = chunk.iter().map(|(_, id, _)| id.as_str()).collect();
            let similarities: Vec<f32> = chunk.iter().map(|(.., similarity)| *similarity).collect();
            sqlx::query(
                "UPDATE mash.topic_phrases p SET topic_id=x.topic,similarity=x.similarity
                 FROM unnest($2::text[],$3::text[],$4::text[],$5::text[],$6::real[])
                      AS x(node,chat,phrase,topic,similarity)
                 WHERE p.group_id=$1 AND p.kind=$7
                   AND (p.node_id,p.chat_id,p.phrase)=(x.node,x.chat,x.phrase)",
            )
            .bind(group)
            .bind(nodes)
            .bind(chats)
            .bind(phrases)
            .bind(ids)
            .bind(similarities)
            .bind(kind.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        sqlx::query(
            "INSERT INTO mash.topic_hierarchies(group_id,version,recipe,parameters,prompt_digest,
                 model,run_id,built_at,built_phrases,input_tokens,output_tokens,kind)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
             ON CONFLICT (group_id,kind) DO UPDATE SET version=EXCLUDED.version,recipe=EXCLUDED.recipe,
                 parameters=EXCLUDED.parameters,prompt_digest=EXCLUDED.prompt_digest,
                 model=EXCLUDED.model,run_id=EXCLUDED.run_id,built_at=EXCLUDED.built_at,
                 built_phrases=EXCLUDED.built_phrases,input_tokens=EXCLUDED.input_tokens,
                 output_tokens=EXCLUDED.output_tokens",
        )
        .bind(group)
        .bind(hierarchy.version)
        .bind(&hierarchy.recipe)
        .bind(&hierarchy.parameters)
        .bind(&hierarchy.prompt_digest)
        .bind(&hierarchy.model)
        .bind(hierarchy.run_id.as_deref())
        .bind(hierarchy.built_at)
        .bind(hierarchy.built_phrases)
        .bind(hierarchy.input_tokens)
        .bind(hierarchy.output_tokens)
        .bind(kind.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        clear_forgotten_names(&mut transaction, group).await?;
        transaction.commit().await.map_err(database)
    }

    /// Write names for topics that had none, as long as each topic still
    /// has none; a name shown a chat forgotten meanwhile is cleared again.
    /// Returns how many were written.
    pub async fn name_topics(&self, group: &str, names: &[TopicName]) -> Result<u64, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let mut written = 0;
        let now = jiff::Timestamp::now().as_millisecond();
        for name in names {
            written += sqlx::query(
                "UPDATE mash.topics SET title=$3,description=$4,named_from=$5,written_at=$6
                 WHERE group_id=$1 AND id=$2 AND title IS NULL",
            )
            .bind(group)
            .bind(&name.id)
            .bind(&name.title)
            .bind(&name.description)
            .bind(&name.named_from)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(database)?
            .rows_affected();
        }
        clear_forgotten_names(&mut transaction, group).await?;
        transaction.commit().await.map_err(database)?;
        Ok(written)
    }
}

pub(super) async fn insert_topic(
    connection: &mut PgConnection,
    group: &str,
    kind: TopicKind,
    topic: &TopicRow,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO mash.topics(group_id,id,level,parent_id,title,description,centroid,
             named_from,written_at,kind)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(group)
    .bind(&topic.id)
    .bind(topic.level)
    .bind(topic.parent_id.as_deref())
    .bind(topic.title.as_deref())
    .bind(topic.description.as_deref())
    .bind(&topic.centroid)
    .bind(&topic.named_from)
    .bind(topic.written_at)
    .bind(kind.as_str())
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Clear the name of every topic shown a phrase of a forgotten chat.
async fn clear_forgotten_names(connection: &mut PgConnection, group: &str) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE mash.topics t SET title=NULL,description=NULL,named_from='{}'
         WHERE t.group_id=$1 AND t.title IS NOT NULL
           AND EXISTS (SELECT 1 FROM unnest(t.named_from) k
                       WHERE EXISTS (SELECT 1 FROM mash.tombstones f
                                     WHERE f.group_id=$1 AND f.node_id=split_part(k,chr(31),1)
                                       AND f.chat_id=substr(k,strpos(k,chr(31))+1)))",
    )
    .bind(group)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Delete one chat's phrases and clear the name of every topic its phrases
/// were shown to, as forgetting the chat or its losing its last source does.
pub(in crate::history) async fn forget_topics(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM mash.topic_dialogue WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query("DELETE FROM mash.topic_phrases WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query(
        "UPDATE mash.topics SET title=NULL,description=NULL,named_from='{}'
         WHERE group_id=$1 AND named_from @> ARRAY[$2::text]",
    )
    .bind(&identity.group_id)
    .bind(chat_key(&identity.node_id, chat))
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    Ok(())
}
