//! Compare-and-swap publication; canonical writers stay fenced through commit.
use super::{
    DialogueCertificate, DialogueMember, HistoryStore, TopicMapping, TopicRow, certificate,
    database,
};
use crate::AppError;
use sqlx::types::Json;

impl HistoryStore {
    /// False means superseded work; no part of it was published.
    pub async fn publish_dialogue_topics(
        &self,
        group: &str,
        expected: &DialogueCertificate,
        topics: &[TopicRow],
        members: &[DialogueMember],
        mappings: &[TopicMapping],
        now: i64,
    ) -> Result<bool, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET LOCAL lock_timeout='10s'")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        // Every mutation of these canonical tables takes ROW EXCLUSIVE,
        // including import, replay, forget, admission and retirement. Locks
        // are held until this transaction commits, not just during a check.
        sqlx::query("LOCK TABLE mash.machines,mash.chats,mash.turns,mash.messages,mash.message_payloads,mash.tombstones IN SHARE MODE")
            .execute(&mut *transaction).await.map_err(database)?;
        // A per-group generation row also excludes another topic publisher.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 715931))")
            .bind(group)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let allowed: Vec<String> = expected
            .sources
            .iter()
            .map(|source| source.node_id.clone())
            .collect();
        if certificate(&mut transaction, group, &allowed, &expected.recipe).await? != *expected {
            transaction.rollback().await.map_err(database)?;
            return Ok(false);
        }
        sqlx::query("DELETE FROM mash.topic_dialogue WHERE group_id=$1")
            .bind(group)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query("DELETE FROM mash.topics WHERE group_id=$1 AND kind='topic'")
            .bind(group)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        for topic in topics {
            super::super::writing::insert_topic(
                &mut transaction,
                group,
                super::super::TopicKind::Topic,
                topic,
            )
            .await?;
        }
        for chunk in members.chunks(512) {
            sqlx::query("INSERT INTO mash.topic_dialogue(group_id,node_id,chat_id,turn_id,revision,message_ids,fingerprint,recipe,vector,topic_id,similarity,terms,generation)
              SELECT $1,x.node_id,x.chat_id,x.turn_id,x.revision,x.message_ids,x.fingerprint,$3,x.vector,x.topic_id,x.similarity,x.terms,$4
              FROM jsonb_to_recordset($2) x(node_id text,chat_id text,turn_id text,revision text,message_ids text[],fingerprint text,vector real[],topic_id text,similarity real,terms text[])")
                .bind(group).bind(Json(chunk)).bind(&expected.recipe).bind(expected.generation+1)
                .execute(&mut *transaction).await.map_err(database)?;
        }
        sqlx::query("UPDATE mash.topics SET representation='keywords',grouping_recipe=$2 WHERE group_id=$1 AND kind='topic'")
            .bind(group).bind(super::GROUPING).execute(&mut *transaction).await.map_err(database)?;
        for mapping in mappings {
            sqlx::query("INSERT INTO mash.topic_mappings(group_id,generation,previous_id,current_id,disposition) VALUES($1,$2,$3,$4,$5)")
                .bind(group).bind(expected.generation+1).bind(&mapping.previous).bind(&mapping.current)
                .bind(mapping.disposition.as_str()).execute(&mut *transaction).await.map_err(database)?;
        }
        sqlx::query("INSERT INTO mash.topic_hierarchies(group_id,kind,version,recipe,parameters,prompt_digest,model,built_at,built_phrases,generation,dialogue_certificate)
           VALUES($1,'topic',2,$2,$3,$4,'keywords',$5,$6,$7,$8)
           ON CONFLICT(group_id,kind) DO UPDATE SET version=2,recipe=EXCLUDED.recipe,parameters=EXCLUDED.parameters,prompt_digest=EXCLUDED.prompt_digest,
             model='keywords',run_id=NULL,built_at=EXCLUDED.built_at,built_phrases=EXCLUDED.built_phrases,input_tokens=0,output_tokens=0,
             generation=EXCLUDED.generation,dialogue_certificate=EXCLUDED.dialogue_certificate")
            .bind(group).bind(&expected.recipe).bind(blake3::hash(super::GROUPING.as_bytes()).to_hex().as_str())
            .bind(blake3::hash(super::KEYWORDS.as_bytes()).to_hex().as_str()).bind(now)
            .bind(i64::try_from(members.len()).map_err(|_| AppError::internal("topic membership overflow"))?)
            .bind(expected.generation+1).bind(Json(expected)).execute(&mut *transaction).await.map_err(database)?;
        // Phrases refine only a chat's unique dialogue topic. An ambiguous
        // phrase remains unassigned; it cannot change centroid or membership.
        sqlx::query("UPDATE mash.topic_phrases p SET topic_id=x.topic,similarity=CASE WHEN x.topic IS NOT NULL THEN 1.0 END
             FROM (SELECT p.node_id,p.chat_id,p.phrase,
                   (SELECT min(d.topic_id) FROM mash.topic_dialogue d WHERE (d.group_id,d.node_id,d.chat_id)=(p.group_id,p.node_id,p.chat_id)
                    HAVING count(DISTINCT d.topic_id)=1) AS topic
                   FROM mash.topic_phrases p WHERE p.group_id=$1 AND p.kind='topic') x
             WHERE p.group_id=$1 AND p.kind='topic' AND (p.node_id,p.chat_id,p.phrase)=(x.node_id,x.chat_id,x.phrase)")
            .bind(group).execute(&mut *transaction).await.map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(true)
    }
}
