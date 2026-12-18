//! A group's topics, grouped from the topic phrases of its chats' latest
//! annotations (schema 53). A derived cache the service writes during an
//! annotation run: phrases are added and removed as annotations change,
//! each joining the nearest base topic when close enough, and the whole
//! hierarchy is replaced in one transaction when it is rebuilt. Never
//! exported; forgetting a chat deletes its phrases and clears every name its
//! phrases were shown to.
use super::{HistoryStore, database};
use crate::AppError;

mod dialogue;
#[cfg(test)]
mod tests;
mod writing;
pub use dialogue::{
    DialogueCertificate, DialogueInput, DialogueMember, DialogueSnapshot, DialogueSource,
    MappingDisposition, TopicMapping,
};
pub use dialogue::{
    GROUPING as DIALOGUE_GROUPING, KEYWORDS as DIALOGUE_KEYWORDS,
    PREPARATION as DIALOGUE_PREPARATION,
};
pub(super) use writing::forget_topics;

/// What a group's tables hold: topics grouped from topic phrases, or
/// subjects merged from the spellings of choices' subjects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TopicKind {
    Topic,
    Subject,
}

impl TopicKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Topic => "topic",
            Self::Subject => "subject",
        }
    }

    /// The facet of annotation facts whose subject it reads.
    const fn facet(self) -> &'static str {
        match self {
            Self::Topic => "topic",
            Self::Subject => "choice",
        }
    }
}

/// A phrase by the chat that names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, sqlx::FromRow)]
pub struct PhraseKey {
    pub node_id: String,
    pub chat_id: String,
    pub phrase: String,
}

/// A stored phrase: its vector, and its base topic once placed.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredPhrase {
    pub node_id: String,
    pub chat_id: String,
    pub phrase: String,
    pub recipe: String,
    pub vector: Vec<f32>,
    pub topic_id: Option<String>,
    /// When it was added, in milliseconds since the epoch.
    pub added_at: i64,
}

impl StoredPhrase {
    pub fn key(&self) -> PhraseKey {
        PhraseKey {
            node_id: self.node_id.clone(),
            chat_id: self.chat_id.clone(),
            phrase: self.phrase.clone(),
        }
    }
}

/// A phrase to add: its vector, and the base topic it joined if any, with
/// its similarity to that topic.
#[derive(Debug, Clone)]
pub struct NewPhrase {
    pub key: PhraseKey,
    pub vector: Vec<f32>,
    pub placed: Option<(String, f32)>,
}

/// One topic as stored.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TopicRow {
    pub id: String,
    pub level: i16,
    pub parent_id: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub centroid: Vec<f32>,
    pub named_from: Vec<String>,
    pub written_at: i64,
}

/// What built a group's topics.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct HierarchyRow {
    pub version: i32,
    pub recipe: String,
    pub parameters: String,
    pub prompt_digest: String,
    pub model: String,
    pub run_id: Option<String>,
    pub built_at: i64,
    pub built_phrases: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

/// A group's topics and phrases as stored.
#[derive(Debug, Default)]
pub struct StoredTopics {
    pub hierarchy: Option<HierarchyRow>,
    pub topics: Vec<TopicRow>,
    pub phrases: Vec<StoredPhrase>,
}

/// A name written for a topic, and the chats whose phrases it was shown.
#[derive(Debug, Clone)]
pub struct TopicName {
    pub id: String,
    pub title: String,
    pub description: String,
    pub named_from: Vec<String>,
}

/// The key `named_from` holds for a chat.
pub fn chat_key(node: &str, chat: &str) -> String {
    format!("{node}\u{1f}{chat}")
}

/// The topic phrases of every chat's latest annotation by the chat
/// annotator, where it passed: the person's correction of the chat's
/// current content first, else the one most recently written.
const WANTED: &str = "SELECT DISTINCT f.node_id,f.chat_id,f.subject AS phrase
 FROM (SELECT DISTINCT ON (a.group_id,a.node_id,a.chat_id)
              a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,
              a.input_digest,a.source,a.status
       FROM mash.chat_annotations a
       JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=(a.group_id,a.node_id,a.chat_id)
       WHERE a.group_id=$1 AND a.annotator='chat_facets'
       ORDER BY a.group_id,a.node_id,a.chat_id,
                (a.source='person' AND a.input_digest IS NOT DISTINCT FROM c.fingerprint) DESC,
                a.written_at DESC,a.annotator_version DESC,a.model,a.input_digest,a.source DESC) a
 JOIN mash.chat_annotation_facts f
   ON (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source)
    = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
 WHERE a.status='ok' AND f.facet=$2 AND f.subject IS NOT NULL
   AND char_length(f.subject) BETWEEN 1 AND 120
   AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                   WHERE (t.group_id,t.node_id,t.chat_id)=(a.group_id,a.node_id,a.chat_id))
 ORDER BY f.node_id,f.chat_id,phrase";

#[derive(sqlx::FromRow)]
struct ChatTopicRow {
    phrase: String,
    ids: Vec<Option<String>>,
    titles: Vec<Option<String>>,
}

impl HistoryStore {
    /// One chat's kept topic phrases, each with the topics it falls under,
    /// the broadest first; a phrase not yet placed has none.
    pub async fn chat_topics(
        &self,
        group: &str,
        node: &str,
        chat: &str,
    ) -> Result<Vec<crate::shared::protocol::topics::ChatTopic>, AppError> {
        use crate::shared::protocol::topics::{ChatTopic, Step};
        let rows: Vec<ChatTopicRow> = if self.stored_dialogue_certificate(group).await?.is_some() {
            sqlx::query_as(
                "WITH members AS (
                     SELECT d.*,t0.parent_id,t1.parent_id AS grandparent FROM mash.topic_dialogue d
                     JOIN mash.turns turn ON(turn.group_id,turn.node_id,turn.chat_id,turn.id)=(d.group_id,d.node_id,d.chat_id,d.turn_id) AND turn.revision=d.revision
                     JOIN mash.topics t0 ON(t0.group_id,t0.id)=(d.group_id,d.topic_id)
                     LEFT JOIN mash.topics t1 ON(t1.group_id,t1.id)=(t0.group_id,t0.parent_id)
                     WHERE d.group_id=$1 AND d.node_id=$2 AND d.chat_id=$3
                       AND NOT EXISTS(SELECT 1 FROM mash.tombstones f WHERE(f.group_id,f.node_id,f.chat_id)=(d.group_id,d.node_id,d.chat_id))
                 ), labels AS (
                     SELECT id,string_agg(word,' · ' ORDER BY frequency DESC,word) AS title FROM (
                       SELECT id,word,count(*) AS frequency,row_number() OVER(PARTITION BY id ORDER BY count(*) DESC,word) AS rank
                       FROM members m CROSS JOIN LATERAL(VALUES(m.topic_id),(m.parent_id),(m.grandparent)) a(id)
                       CROSS JOIN LATERAL unnest(m.terms) word WHERE id IS NOT NULL GROUP BY id,word
                     ) ranked WHERE rank<=3 GROUP BY id
                 ) SELECT DISTINCT coalesce(l0.title,'Dialogue') AS phrase,
                        ARRAY[m.grandparent,m.parent_id,m.topic_id] AS ids,
                        ARRAY[l2.title,l1.title,l0.title] AS titles
                   FROM members m LEFT JOIN labels l0 ON l0.id=m.topic_id
                   LEFT JOIN labels l1 ON l1.id=m.parent_id LEFT JOIN labels l2 ON l2.id=m.grandparent
                   ORDER BY phrase"
            ).bind(group).bind(node).bind(chat).fetch_all(&self.pool).await.map_err(database)?
        } else {
            sqlx::query_as(
            "SELECT p.phrase,ARRAY[t2.id,t1.id,t0.id] AS ids,ARRAY[t2.title,t1.title,t0.title] AS titles
             FROM mash.topic_phrases p
             LEFT JOIN mash.topics t0 ON (t0.group_id,t0.id)=(p.group_id,p.topic_id) AND t0.level=0
             LEFT JOIN mash.topics t1 ON (t1.group_id,t1.id)=(t0.group_id,t0.parent_id)
             LEFT JOIN mash.topics t2 ON (t2.group_id,t2.id)=(t1.group_id,t1.parent_id)
             WHERE p.group_id=$1 AND p.node_id=$2 AND p.chat_id=$3 AND p.kind='topic'
             ORDER BY p.added_at,p.phrase",
        )
        .bind(group)
        .bind(node)
        .bind(chat)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?
        };
        Ok(rows
            .into_iter()
            .map(|row| {
                let present: Vec<(String, Option<String>)> = row
                    .ids
                    .into_iter()
                    .zip(row.titles)
                    .filter_map(|(id, title)| Some((id?, title)))
                    .collect();
                let depth = present.len();
                ChatTopic {
                    phrase: row.phrase,
                    path: present
                        .into_iter()
                        .enumerate()
                        .map(|(index, (id, title))| Step {
                            id,
                            level: u32::try_from(depth - 1 - index).unwrap_or(0),
                            title,
                        })
                        .collect(),
                }
            })
            .collect())
    }

    /// One chat's kept choice subjects, each with the subject it was merged
    /// into once it was.
    pub async fn chat_subjects(
        &self,
        group: &str,
        node: &str,
        chat: &str,
    ) -> Result<Vec<crate::shared::protocol::topics::ChatSubject>, AppError> {
        let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT p.phrase,t.id,t.title FROM mash.topic_phrases p
             LEFT JOIN mash.topics t ON (t.group_id,t.id)=(p.group_id,p.topic_id) AND t.kind='subject'
             WHERE p.group_id=$1 AND p.node_id=$2 AND p.chat_id=$3 AND p.kind='subject'
             ORDER BY p.phrase",
        )
        .bind(group)
        .bind(node)
        .bind(chat)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows
            .into_iter()
            .map(
                |(variant, id, title)| crate::shared::protocol::topics::ChatSubject {
                    variant,
                    id,
                    title,
                },
            )
            .collect())
    }

    /// The phrases the group's topics should hold now.
    pub async fn wanted_topic_phrases(
        &self,
        group: &str,
        kind: TopicKind,
    ) -> Result<Vec<PhraseKey>, AppError> {
        sqlx::query_as(WANTED)
            .bind(group)
            .bind(kind.facet())
            .fetch_all(&self.pool)
            .await
            .map_err(database)
    }

    /// The group's topics, its phrases with their vectors (left empty unless
    /// `vectors`), and what built them.
    pub async fn stored_topics(
        &self,
        group: &str,
        kind: TopicKind,
        vectors: bool,
    ) -> Result<StoredTopics, AppError> {
        let hierarchy = sqlx::query_as(
            "SELECT version,recipe,parameters,prompt_digest,model,run_id,built_at,built_phrases,
                    input_tokens,output_tokens
             FROM mash.topic_hierarchies WHERE group_id=$1 AND kind=$2",
        )
        .bind(group)
        .bind(kind.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(database)?;
        let topics = sqlx::query_as(
            "SELECT id,level,parent_id,title,description,centroid,named_from,written_at
             FROM mash.topics WHERE group_id=$1 AND kind=$2 ORDER BY level,id",
        )
        .bind(group)
        .bind(kind.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let phrases = sqlx::query_as(
            "SELECT node_id,chat_id,phrase,recipe,
                    CASE WHEN $2 THEN vector ELSE '{}'::real[] END AS vector,topic_id,added_at
             FROM mash.topic_phrases WHERE group_id=$1 AND kind=$3
             ORDER BY node_id,chat_id,phrase",
        )
        .bind(group)
        .bind(vectors)
        .bind(kind.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(StoredTopics {
            hierarchy,
            topics,
            phrases,
        })
    }
}
