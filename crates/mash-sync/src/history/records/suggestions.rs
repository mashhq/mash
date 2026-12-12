//! Possible conflicts: current records about the same subject that may say
//! different things (`likeness.rs` decides which). Mash only suggests them:
//! to the agent that just saved one, and in the "Needs you" queue as
//! `may_conflict`. It never links them and never picks a side; the person
//! settles a pair with the reviews a linked contradiction takes.
//!
//! Both are reads within a bound. A save compares its record with at most
//! [`SCAN`] current records of its kind and place on every machine, those
//! sharing a subject word with it, found through the full-text key's index.
//! The queue compares the [`SCAN`] newest established records in force with
//! each other, kind and place at a time, in memory: no pair is stored and no
//! read scans the whole group.
//!
//! A record's place ([`place`]) is its project, resolved through the alias
//! table as recall and the queue resolve it, for a repository or folder
//! scope: a renamed repository's old and new addresses, and a folder linked
//! to the project, are one place. A personal record's place is the person's,
//! on every machine; a chat's is that chat on its machine.
use super::likeness::{self, Words};
use super::{AppError, Identity, PgConnection, database};
use crate::projects::{Aliases, Key as ProjectKey};
use crate::records::{self, matches::MayConflict};
use std::collections::{BTreeMap, HashSet};

/// How many records one save, or one queue read, compares.
pub(super) const SCAN: usize = 256;
/// How many suggestions a save answers with, the closest first.
const SUGGESTED: usize = 3;

/// A record as the queue names it: its machine and its ID.
pub(super) type Key = (String, String);

/// A record the queue compares: its kind and scope, its machine and ID, its
/// revision, when that was saved, and its statement's words.
type Scanned = (String, String, String, String, i64, i64, Vec<String>);
/// The records of one kind and place, with when each was saved.
type Bucket = Vec<(Key, i64, Words)>;

/// A current record's words, and what the answer says about it.
struct Candidate {
    node_id: String,
    id: String,
    revision: i64,
    statement: String,
    saved_at: i64,
    words: Words,
}

/// What "the same subject" is kept within: the project of a repository or
/// folder scope, else the stored scope (a chat's on its own machine).
fn place(aliases: &Aliases, scope: &str, node: &str) -> String {
    let Ok(decoded) = records::decode::<records::Scope>(scope) else {
        return format!("scope {node} {scope}");
    };
    match decoded {
        records::Scope::Personal => "personal".to_owned(),
        records::Scope::Chat { .. } => format!("chat {node} {scope}"),
        _ => ProjectKey::of_scope(&decoded, node).map_or_else(
            || format!("scope {node} {scope}"),
            |key| format!("project {}", aliases.project_of(&key).label()),
        ),
    }
}

/// In force now: neither ended nor waiting for its effective time.
const IN_FORCE: &str = "mash.effective_body(v)->'details'->>'state' IN ('accepted','active') AND coalesce((mash.effective_body(v)->>'effective_at')::bigint,$2)<=$2";

/// The current records on any machine of the group that the record just
/// saved may conflict with, closest first. None when the record is not in
/// force itself.
pub(super) async fn after_save(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    timestamp: i64,
) -> Result<Vec<MayConflict>, AppError> {
    let saved: Option<(String, String, Vec<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT r.kind,r.scope,coalesce(tsvector_to_array(ts_filter(v.search_text,'{{a}}')),'{{}}') FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND r.node_id=$3 AND r.id=$4 AND NOT r.forgotten AND {IN_FORCE}")))
        .bind(&identity.group_id).bind(timestamp).bind(&identity.node_id).bind(id)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    let Some((kind, scope, lexemes)) = saved else {
        return Ok(Vec::new());
    };
    let words = Words::new(lexemes);
    // The stored scopes of the same place, each with the machine it is read
    // on (empty for any): a group has tens of them, keyed here in Rust.
    let aliases = crate::history::projects::aliases(connection, &identity.group_id).await?;
    let own = place(&aliases, &scope, &identity.node_id);
    let stored: Vec<(String, String)> = sqlx::query_as("SELECT DISTINCT node_id,scope FROM mash.records WHERE group_id=$1 AND kind=$2 AND NOT forgotten")
        .bind(&identity.group_id).bind(&kind).fetch_all(&mut *connection).await.map_err(database)?;
    let (nodes, scopes): (Vec<String>, Vec<String>) = stored
        .into_iter()
        .filter(|(node, text)| place(&aliases, text, node) == own)
        .unzip();
    // Only records that share a subject word can qualify; the key's index
    // finds them.
    let query = words
        .subject()
        .map(|word| format!("'{}':A", word.replace('\\', "\\\\").replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(" | ");
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(String,String,i64,String,i64,Vec<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT r.node_id,r.id,r.revision,coalesce(v.display_body->>'statement',''),v.recorded_at,coalesce(tsvector_to_array(ts_filter(v.search_text,'{{a}}')),'{{}}') FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT (r.node_id=$3 AND r.id=$4) AND NOT r.forgotten AND r.kind=$5 AND (r.node_id,r.scope) IN (SELECT * FROM unnest($6::text[],$9::text[])) AND v.search_text@@to_tsquery('pg_catalog.simple'::regconfig,$7) AND {IN_FORCE} ORDER BY v.recorded_at DESC,r.node_id,r.id LIMIT $8")))
        .bind(&identity.group_id).bind(timestamp).bind(&identity.node_id).bind(id).bind(&kind).bind(&nodes).bind(&query).bind(i64::try_from(SCAN).unwrap_or(i64::MAX)).bind(&scopes)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let mut found: Vec<(u32, Candidate)> = rows
        .into_iter()
        .map(candidate)
        .filter_map(|other| Some((likeness::may_conflict(&words, &other.words)?, other)))
        .collect();
    found.sort_by(|(left, a), (right, b)| {
        right
            .cmp(left)
            .then_with(|| b.saved_at.cmp(&a.saved_at))
            .then_with(|| (&a.node_id, &a.id).cmp(&(&b.node_id, &b.id)))
    });
    Ok(found
        .into_iter()
        .take(SUGGESTED)
        .map(|(overlap_percent, other)| MayConflict {
            note: MayConflict::note(&other.statement, other.saved_at, &other.node_id),
            node_id: other.node_id,
            id: other.id,
            revision: other.revision,
            statement: other.statement,
            saved_at: other.saved_at,
            overlap_percent,
        })
        .collect())
}

/// Answers each receipt with what its record may conflict with. Called in
/// the saving transaction after its receipt is stored, so the stored
/// receipt never holds another record's words and a replay answers with
/// what may conflict now.
pub(super) async fn attach<'a>(
    connection: &mut PgConnection,
    identity: &Identity,
    receipts: impl IntoIterator<Item = &'a mut crate::records::Receipt>,
) -> Result<(), AppError> {
    let timestamp = super::now()?;
    for receipt in receipts {
        receipt.may_conflict =
            after_save(connection, identity, &receipt.record_id, timestamp).await?;
    }
    Ok(())
}

fn candidate(
    (node_id, id, revision, statement, saved_at, lexemes): (
        String,
        String,
        i64,
        String,
        i64,
        Vec<String>,
    ),
) -> Candidate {
    Candidate {
        node_id,
        id,
        revision,
        statement,
        saved_at,
        words: Words::new(lexemes),
    }
}

/// A pair the queue suggests: its two records, and since when it has
/// needed the person (the later of the two saves).
pub(super) struct Pair {
    pub records: [Key; 2],
    pub since: i64,
}

/// Pairs of established records in force that may conflict, newest first,
/// leaving out pairs the person said both hold of at their current
/// revisions. True when more records were in force than the scan read.
pub(super) async fn pairs(
    connection: &mut PgConnection,
    identity: &Identity,
    timestamp: i64,
) -> Result<(Vec<Pair>, bool), AppError> {
    let rows: Vec<Scanned> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT r.kind,r.scope,r.node_id,r.id,r.revision,v.recorded_at,coalesce(tsvector_to_array(ts_filter(v.search_text,'{{a}}')),'{{}}') FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND mash.effective_body(v)->>'review'='established' AND {IN_FORCE} ORDER BY v.recorded_at DESC,r.node_id,r.id LIMIT $3")))
        .bind(&identity.group_id).bind(timestamp).bind(i64::try_from(SCAN + 1).unwrap_or(i64::MAX))
        .fetch_all(&mut *connection).await.map_err(database)?;
    let limited = rows.len() > SCAN;
    let aliases = crate::history::projects::aliases(connection, &identity.group_id).await?;
    let mut buckets: BTreeMap<(String, String), Bucket> = BTreeMap::new();
    for (kind, scope, node, id, _, saved_at, lexemes) in rows.into_iter().take(SCAN) {
        buckets
            .entry((kind, place(&aliases, &scope, &node)))
            .or_default()
            .push(((node, id), saved_at, Words::new(lexemes)));
    }
    let mut found = Vec::new();
    for records in buckets.values() {
        for (at, (left, left_saved, left_words)) in records.iter().enumerate() {
            for (right, right_saved, right_words) in &records[at + 1..] {
                if likeness::may_conflict(left_words, right_words).is_some() {
                    found.push(Pair {
                        records: [left.clone(), right.clone()],
                        since: (*left_saved).max(*right_saved),
                    });
                }
            }
        }
    }
    let settled = both_hold(connection, identity, &found).await?;
    found.retain(|pair| {
        let [left, right] = &pair.records;
        !settled.contains(&(left.clone(), right.clone()))
            && !settled.contains(&(right.clone(), left.clone()))
    });
    found.sort_by(|a, b| {
        b.since
            .cmp(&a.since)
            .then_with(|| a.records.cmp(&b.records))
    });
    Ok((found, limited))
}

/// The pairs among `found` the person said both hold of, as their current
/// revisions read.
async fn both_hold(
    connection: &mut PgConnection,
    identity: &Identity,
    found: &[Pair],
) -> Result<HashSet<(Key, Key)>, AppError> {
    if found.is_empty() {
        return Ok(HashSet::new());
    }
    let (nodes, ids): (Vec<&str>, Vec<&str>) = found
        .iter()
        .flat_map(|pair| &pair.records)
        .map(|(node, id)| (node.as_str(), id.as_str()))
        .unzip();
    let rows: Vec<(String,String,String,String)> = sqlx::query_as("SELECT DISTINCT d.node_id,d.record_id,coalesce(d.related_node,d.node_id),d.related_id FROM mash.record_reviews d JOIN unnest($2::text[],$3::text[]) AS q(node_id,id) ON q.node_id=d.node_id AND q.id=d.record_id JOIN mash.records r ON r.group_id=d.group_id AND r.node_id=d.node_id AND r.id=d.record_id AND r.revision=d.revision JOIN mash.records o ON o.group_id=d.group_id AND o.node_id=coalesce(d.related_node,d.node_id) AND o.id=d.related_id AND o.revision=d.related_revision WHERE d.group_id=$1 AND d.action='both_hold'")
        .bind(&identity.group_id).bind(&nodes).bind(&ids)
        .fetch_all(connection).await.map_err(database)?;
    Ok(rows
        .into_iter()
        .map(|(node, id, related_node, related)| ((node, id), (related_node, related)))
        .collect())
}

/// Whether two records are a pair the queue suggests now: both established
/// and in force, of one kind and place, and may conflict. Whether the person
/// already said both hold is not asked: saying it again is allowed.
pub(super) async fn suggested(
    connection: &mut PgConnection,
    group: &str,
    left: &Key,
    right: &Key,
    timestamp: i64,
) -> Result<bool, AppError> {
    let rows: Vec<(String,String,String,String,Vec<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT r.node_id,r.id,r.kind,r.scope,coalesce(tsvector_to_array(ts_filter(v.search_text,'{{a}}')),'{{}}') FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision JOIN unnest($3::text[],$4::text[]) AS q(node_id,id) ON q.node_id=r.node_id AND q.id=r.id WHERE r.group_id=$1 AND NOT r.forgotten AND mash.effective_body(v)->>'review'='established' AND {IN_FORCE}")))
        .bind(group).bind(timestamp).bind(vec![left.0.as_str(), right.0.as_str()]).bind(vec![left.1.as_str(), right.1.as_str()])
        .fetch_all(&mut *connection).await.map_err(database)?;
    let [
        (left_node, _, left_kind, left_scope, left_words),
        (right_node, _, right_kind, right_scope, right_words),
    ] = rows.as_slice()
    else {
        return Ok(false);
    };
    let aliases = crate::history::projects::aliases(connection, group).await?;
    Ok(left_kind == right_kind
        && place(&aliases, left_scope, left_node) == place(&aliases, right_scope, right_node)
        && likeness::may_conflict(
            &Words::new(left_words.clone()),
            &Words::new(right_words.clone()),
        )
        .is_some())
}
