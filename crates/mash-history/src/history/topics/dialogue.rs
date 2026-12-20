//! Canonical, masked dialogue inputs and the certificate a publication must hold.
use super::{HistoryStore, TopicRow, database};
use crate::AppError;
use sqlx::PgConnection;

mod publication;
#[cfg(test)]
mod tests;

/// Recipes are included in the certificate independently of naming.
pub const PREPARATION: &str = "dialogue-turn:masked-projection:person-origin:2048-chars:v1";
pub const KEYWORDS: &str = "unicode-alphanumeric:lowercase:stopwords-v1:ctfidf-v1";
pub const GROUPING: &str = "spherical-kmeans:base12:cohere0.5:split0.4:outlier0.4:top10:v1";
const MAX_INPUTS: usize = 20_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// The entire source roster, including authorized machines with no history.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct DialogueSource {
    pub node_id: String,
    pub source_id: Option<String>,
    pub revision: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DialogueCertificate {
    pub sources: Vec<DialogueSource>,
    pub canonical: String,
    pub recipe: String,
    pub generation: i64,
}

/// A real turn identity; never a phrase masquerading as a turn.
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
pub struct DialogueInput {
    pub node_id: String,
    pub chat_id: String,
    pub turn_id: String,
    pub revision: String,
    pub message_ids: Vec<String>,
    pub text: String,
    pub fingerprint: String,
    pub vector: Vec<f32>,
    pub previous: Option<String>,
}

#[derive(Debug)]
pub struct DialogueSnapshot {
    pub certificate: DialogueCertificate,
    pub inputs: Vec<DialogueInput>,
    pub topics: Vec<TopicRow>,
    /// Annotation-to-dialogue transition uses chats, not invented turn spans.
    pub previous_chats: Vec<(String, String, String)>,
    pub previous_members: Vec<(String, String, String, String)>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DialogueMember {
    #[serde(flatten)]
    pub input: DialogueInput,
    pub topic_id: Option<String>,
    pub similarity: Option<f32>,
    pub terms: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TopicMapping {
    pub previous: String,
    pub current: Option<String>,
    pub disposition: MappingDisposition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingDisposition {
    Exact,
    Retained,
    Merged,
    Split,
    Ambiguous,
    Unresolved,
}

impl MappingDisposition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Retained => "retained",
            Self::Merged => "merged",
            Self::Split => "split",
            Self::Ambiguous => "ambiguous",
            Self::Unresolved => "unresolved",
        }
    }
}

/// Hash canonical identities and revisions in deterministic order, including
/// tombstones, source removals and empty machines. Publication repeats this
/// under table locks that conflict with every canonical writer through commit.
pub(super) async fn certificate(
    connection: &mut PgConnection,
    group: &str,
    allowed: &[String],
    recipe: &str,
) -> Result<DialogueCertificate, AppError> {
    let sources = sqlx::query_as(
        "SELECT n.node_id,m.instance AS source_id,m.revision
         FROM unnest($2::text[]) n(node_id)
         LEFT JOIN mash.machines m ON m.group_id=$1 AND m.node_id=n.node_id ORDER BY n.node_id",
    )
    .bind(group)
    .bind(allowed)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    let canonical: String = sqlx::query_scalar(
        "SELECT encode(sha256(convert_to(coalesce(string_agg(x.row,E'\\n' ORDER BY x.row),''),'UTF8')),'hex') FROM (
           SELECT json_build_array('machine',node_id,instance,revision)::text AS row
             FROM mash.machines WHERE group_id=$1
           UNION ALL SELECT json_build_array('chat',node_id,id,fingerprint)::text
             FROM mash.chats WHERE group_id=$1
           UNION ALL SELECT json_build_array('turn',node_id,chat_id,id,revision)::text
             FROM mash.turns WHERE group_id=$1
           UNION ALL SELECT json_build_array('message',m.node_id,m.chat_id,m.id,m.turn_id,m.ordinal,m.role,m.origin,m.content_fingerprint,encode(sha256(convert_to(p.display_projection,'UTF8')),'hex'))::text
             FROM mash.messages m JOIN mash.message_payload_values p USING(group_id,node_id,id) WHERE m.group_id=$1
           UNION ALL SELECT json_build_array('forgotten',node_id,chat_id)::text
             FROM mash.tombstones WHERE group_id=$1
         ) x",
    )
    .bind(group)
    .fetch_one(&mut *connection)
    .await
    .map_err(database)?;
    let generation: Option<i64> = sqlx::query_scalar(
        "SELECT generation FROM mash.topic_hierarchies WHERE group_id=$1 AND kind='topic'",
    )
    .bind(group)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    Ok(DialogueCertificate {
        sources,
        canonical,
        recipe: recipe.into(),
        generation: generation.unwrap_or(0),
    })
}

impl HistoryStore {
    /// Measured dialogue coverage, including outliers as processed inputs.
    pub async fn dialogue_topic_counts(
        &self,
        group: &str,
        allowed: &[String],
    ) -> Result<(i64, i64), AppError> {
        sqlx::query_as("SELECT count(*),count(*) FILTER(WHERE d.revision=t.revision)
            FROM mash.turns t LEFT JOIN mash.topic_dialogue d
              ON(d.group_id,d.node_id,d.chat_id,d.turn_id)=(t.group_id,t.node_id,t.chat_id,t.id)
            WHERE t.group_id=$1 AND t.node_id=ANY($2)
              AND NOT EXISTS(SELECT 1 FROM mash.tombstones f WHERE(f.group_id,f.node_id,f.chat_id)=(t.group_id,t.node_id,t.chat_id))
              AND EXISTS(SELECT 1 FROM mash.messages m JOIN mash.message_payload_values p USING(group_id,node_id,id)
                         WHERE(m.group_id,m.node_id,m.chat_id,m.turn_id)=(t.group_id,t.node_id,t.chat_id,t.id)
                           AND m.role IN('user','assistant') AND m.origin='person' AND p.display_projection<>'')")
            .bind(group).bind(allowed).fetch_one(&self.pool).await.map_err(database)
    }

    /// Refinements can attach only to the unique dialogue topic of a chat.
    /// They cannot assign turns, move parents or replace centroids.
    pub async fn refine_dialogue_phrases(&self, group: &str) -> Result<(), AppError> {
        sqlx::query("UPDATE mash.topic_phrases p SET topic_id=x.topic,similarity=CASE WHEN x.topic IS NOT NULL THEN 1.0 END
             FROM (SELECT p.node_id,p.chat_id,p.phrase,
                   (SELECT min(d.topic_id) FROM mash.topic_dialogue d WHERE (d.group_id,d.node_id,d.chat_id)=(p.group_id,p.node_id,p.chat_id)
                    HAVING count(DISTINCT d.topic_id)=1) AS topic
                   FROM mash.topic_phrases p WHERE p.group_id=$1 AND p.kind='topic') x
             WHERE p.group_id=$1 AND p.kind='topic' AND (p.node_id,p.chat_id,p.phrase)=(x.node_id,x.chat_id,x.phrase)")
            .bind(group).execute(&self.pool).await.map_err(database)?;
        Ok(())
    }

    /// Last certified inputs, kept separately from annotation/model recipes.
    pub async fn stored_dialogue_certificate(
        &self,
        group: &str,
    ) -> Result<Option<DialogueCertificate>, AppError> {
        let value:Option<Option<sqlx::types::Json<DialogueCertificate>>>=sqlx::query_scalar("SELECT dialogue_certificate FROM mash.topic_hierarchies WHERE group_id=$1 AND kind='topic'")
            .bind(group).fetch_optional(&self.pool).await.map_err(database)?;
        Ok(value.flatten().map(|value| value.0))
    }

    /// Snapshot is complete or fails explicitly; limits never publish a prefix.
    pub async fn dialogue_topics_snapshot(
        &self,
        group: &str,
        allowed: &[String],
        recipe: &str,
    ) -> Result<DialogueSnapshot, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let certificate = certificate(&mut transaction, group, allowed, recipe).await?;
        let mut inputs: Vec<DialogueInput> = sqlx::query_as(
            "SELECT t.node_id,t.chat_id,t.id AS turn_id,t.revision,
                    x.message_ids,x.text,encode(sha256(convert_to(x.text,'UTF8')),'hex') AS fingerprint,
                    CASE WHEN d.fingerprint=encode(sha256(convert_to(x.text,'UTF8')),'hex') AND d.recipe=$3 THEN d.vector ELSE '{}'::real[] END AS vector,
                    d.topic_id AS previous
             FROM mash.turns t
             JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id)
             JOIN LATERAL (
               SELECT array_agg(m.id ORDER BY m.ordinal) AS message_ids,
                      left(string_agg(left(p.display_projection,2048),E'\\n' ORDER BY m.ordinal),2048) AS text
               FROM mash.messages m JOIN mash.message_payload_values p USING(group_id,node_id,id)
               WHERE (m.group_id,m.node_id,m.chat_id,m.turn_id)=(t.group_id,t.node_id,t.chat_id,t.id)
                 AND m.role IN ('user','assistant') AND m.origin='person' AND p.display_projection<>''
             ) x ON x.text IS NOT NULL AND x.text<>''
             LEFT JOIN mash.topic_dialogue d ON (d.group_id,d.node_id,d.chat_id,d.turn_id)=(t.group_id,t.node_id,t.chat_id,t.id)
             WHERE t.group_id=$1 AND t.node_id=ANY($2)
               AND NOT EXISTS(SELECT 1 FROM mash.tombstones f WHERE (f.group_id,f.node_id,f.chat_id)=(t.group_id,t.node_id,t.chat_id))
             ORDER BY t.node_id,t.chat_id,t.id LIMIT 20001",
        ).bind(group).bind(allowed).bind(recipe).fetch_all(&mut *transaction).await.map_err(database)?;
        let bytes: usize = inputs
            .iter()
            .map(|input| {
                input.text.len() + input.message_ids.iter().map(String::len).sum::<usize>()
            })
            .sum();
        if inputs.len() > MAX_INPUTS || bytes > MAX_BYTES {
            return Err(AppError::usage(
                "Dialogue topics exceed the complete build limit (20000 turns or 64 MiB); the existing hierarchy remains stale.",
            ));
        }
        let topics = sqlx::query_as(
            "SELECT id,level,parent_id,title,description,centroid,named_from,written_at FROM mash.topics WHERE group_id=$1 AND kind='topic' ORDER BY level,id",
        ).bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        let previous_chats = sqlx::query_as(
            "SELECT DISTINCT node_id,chat_id,topic_id FROM mash.topic_phrases WHERE group_id=$1 AND kind='topic' AND topic_id IS NOT NULL ORDER BY node_id,chat_id,topic_id",
        ).bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        let previous_members = sqlx::query_as("SELECT node_id,chat_id,turn_id,topic_id FROM mash.topic_dialogue WHERE group_id=$1 AND topic_id IS NOT NULL ORDER BY node_id,chat_id,turn_id")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        // The text is already canonical masked display dialogue. Do not retain
        // a second copy after embedding and keyword extraction in the caller.
        inputs.shrink_to_fit();
        transaction.commit().await.map_err(database)?;
        Ok(DialogueSnapshot {
            certificate,
            inputs,
            topics,
            previous_chats,
            previous_members,
        })
    }

    pub async fn dialogue_topics_certificate(
        &self,
        group: &str,
        allowed: &[String],
        recipe: &str,
    ) -> Result<DialogueCertificate, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let result = certificate(&mut transaction, group, allowed, recipe).await?;
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }
}
