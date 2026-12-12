//! The records that need the person, across the group's machines. A read:
//! it changes nothing. A record leaves the queue when its owner changes it or
//! the person reviews it: every test here reads the record as its reviews
//! make it read.
use super::{HistoryStore, Identity, database, now, reading, suggestions, validity};
use crate::{
    AppError,
    records::{
        self, Review,
        queue::{Entry, Item, LIMIT, Reason, Request, Response},
        review::Action,
    },
};
use sqlx::PgConnection;
use std::collections::HashSet;
use suggestions::Key;

/// How many links, and how many records, one read examines.
const SCAN: usize = 256;

/// What the scan found, before any record is read in full.
struct Found {
    reason: Reason,
    records: Vec<Key>,
    since: i64,
}

impl HistoryStore {
    pub async fn record_queue(
        &self,
        identity: &Identity,
        request: &Request,
    ) -> Result<Response, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let timestamp = now()?;
        let (mut found, mut scan_limited) =
            conflicts(&mut transaction, identity, timestamp).await?;
        let mut queued: HashSet<Key> = found
            .iter()
            .flat_map(|item| item.records.iter().cloned())
            .collect();
        // Pairs that may conflict, each record in one item at most: the
        // next pair it is in comes up once this one is settled.
        let (pairs, limited) = suggestions::pairs(&mut transaction, identity, timestamp).await?;
        scan_limited |= limited;
        for pair in pairs {
            if pair.records.iter().any(|key| queued.contains(key)) {
                continue;
            }
            queued.extend(pair.records.iter().cloned());
            found.push(Found {
                reason: Reason::MayConflict,
                records: pair.records.into(),
                since: pair.since,
            });
        }
        let (suspects, limited) = suspects(&mut transaction, identity).await?;
        scan_limited |= limited;
        let mut entries = Vec::new();
        let mut changed = Vec::new();
        for (key, since) in suspects {
            if queued.contains(&key) {
                continue;
            }
            let entry = entry(&mut transaction, identity, &key).await?;
            let Some(revision) = entry.record.revisions.first() else {
                continue;
            };
            // The scan's test for a changed source is wider than the record's
            // own: a record saved from a live session is current until its
            // chat is indexed past it.
            let reason = if revision.body.review == Review::Candidate {
                Reason::Unconfirmed
            } else if revision.evidence_current {
                continue;
            } else {
                Reason::SourceChanged
            };
            queued.insert(key.clone());
            let item = Found {
                reason,
                records: vec![key.clone()],
                since,
            };
            if reason == Reason::Unconfirmed {
                found.push(item);
            } else {
                changed.push(item);
            }
            entries.push((key, entry));
        }
        found.append(&mut changed);
        let (mut unasked, limited) = unasked(&mut transaction, identity, timestamp).await?;
        scan_limited |= limited;
        unasked.retain(|item| item.records.iter().all(|key| !queued.contains(key)));
        found.append(&mut unasked);
        let total = found.len();
        let queue_revision = revision(&mut transaction, identity, &found).await?;
        let mut items = Vec::new();
        if !request.count_only {
            for item in found.into_iter().take(LIMIT) {
                let mut records = Vec::new();
                for key in &item.records {
                    let read = entries.iter().position(|(entry, _)| entry == key);
                    let mut entry = match read {
                        Some(at) => entries.swap_remove(at).1,
                        None => entry(&mut transaction, identity, key).await?,
                    };
                    entry.actions =
                        offered(&mut transaction, identity, item.reason, key, &entry).await?;
                    records.push(entry);
                }
                items.push(Item {
                    reason: item.reason,
                    records,
                    since: item.since,
                });
            }
        }
        let mut queued: Vec<&mut records::Record> = items
            .iter_mut()
            .flat_map(|item: &mut Item| &mut item.records)
            .map(|entry| &mut entry.record)
            .collect();
        crate::history::projects::stamp(&mut transaction, &identity.group_id, &mut queued).await?;
        transaction.commit().await.map_err(database)?;
        Ok(Response {
            items,
            total,
            scan_limited,
            queue_revision,
        })
    }
}

/// Each active contradiction once: two current, established records in one
/// machine's scope, newest link first. The predicate is `conflicted`'s.
async fn conflicts(
    connection: &mut PgConnection,
    identity: &Identity,
    timestamp: i64,
) -> Result<(Vec<Found>, bool), AppError> {
    let rows: Vec<(String,String,String,i64)> = sqlx::query_as("SELECT l.node_id,l.source_id,l.target_id,coalesce(l.linked_at,greatest(av.recorded_at,bv.recorded_at)) AS since FROM mash.record_links l JOIN mash.records a ON a.group_id=l.group_id AND a.node_id=l.node_id AND a.id=l.source_id JOIN mash.records b ON b.group_id=l.group_id AND b.node_id=l.node_id AND b.id=l.target_id JOIN mash.record_revisions av ON av.group_id=a.group_id AND av.node_id=a.node_id AND av.record_id=a.id AND av.revision=a.revision JOIN mash.record_revisions bv ON bv.group_id=b.group_id AND bv.node_id=b.node_id AND bv.record_id=b.id AND bv.revision=b.revision WHERE l.group_id=$1 AND l.relation='contradicts' AND NOT a.forgotten AND NOT b.forgotten AND NOT EXISTS(SELECT 1 FROM mash.record_reviews d WHERE d.group_id=a.group_id AND d.node_id=a.node_id AND d.record_id=a.id AND d.revision=a.revision AND d.action='both_hold' AND d.related_node IS NULL AND d.related_id=b.id AND d.related_revision=b.revision) AND mash.effective_body(av)->>'review'='established' AND mash.effective_body(bv)->>'review'='established' AND mash.effective_body(av)->'details'->>'state' IN ('accepted','active') AND mash.effective_body(bv)->'details'->>'state' IN ('accepted','active') AND coalesce((mash.effective_body(av)->>'effective_at')::bigint,$2)<=$2 AND coalesce((mash.effective_body(bv)->>'effective_at')::bigint,$2)<=$2 ORDER BY since DESC,l.node_id,l.source_id,l.target_id LIMIT $3")
        .bind(&identity.group_id).bind(timestamp).bind(i64::try_from(SCAN + 1).unwrap_or(i64::MAX))
        .fetch_all(connection).await.map_err(database)?;
    let limited = rows.len() > SCAN;
    let found = rows
        .into_iter()
        .take(SCAN)
        .map(|(node, source, target, since)| Found {
            reason: Reason::Conflict,
            records: vec![(node.clone(), source), (node, target)],
            since,
        })
        .collect();
    Ok((found, limited))
}

/// Live records that still stand and are either candidates or cite a message
/// that is missing or no longer matches, newest first.
async fn suspects(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(Vec<(Key, i64)>, bool), AppError> {
    let rows: Vec<(String,String,i64)> = sqlx::query_as("SELECT r.node_id,r.id,v.recorded_at FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND mash.effective_body(v)->'details'->>'state' NOT IN ('superseded','withdrawn') AND (mash.effective_body(v)->>'review'='candidate' OR NOT EXISTS(SELECT 1 FROM mash.record_evidence e WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.revision=r.revision) OR EXISTS(SELECT 1 FROM mash.record_evidence e LEFT JOIN mash.message_details m ON m.group_id=e.group_id AND m.node_id=e.node_id AND m.chat_id=e.chat_id AND m.id=e.message_id WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.revision=r.revision AND NOT coalesce(m.content_fingerprint=e.fingerprint AND position(e.quote IN m.content)>0 AND (e.source_role IS NULL OR e.source_role=m.role),false))) ORDER BY v.recorded_at DESC,r.node_id,r.id LIMIT $2")
        .bind(&identity.group_id).bind(i64::try_from(SCAN + 1).unwrap_or(i64::MAX))
        .fetch_all(connection).await.map_err(database)?;
    let limited = rows.len() > SCAN;
    let found = rows
        .into_iter()
        .take(SCAN)
        .map(|(node, id, since)| ((node, id), since))
        .collect();
    Ok((found, limited))
}

/// How long a record goes unasked for before the queue says so.
const UNASKED_MS: i64 = 90 * DAY_MS;
/// How far short of that the usage log may start and still cover it: the
/// log's hourly pruning at a 90-day retention leaves its first event just
/// inside the window.
const COVER_SLACK_MS: i64 = DAY_MS;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Established records in force whose current revision is at least 90 days
/// old, that the person has not confirmed since and no agent asked for in
/// that time, newest first. What counts as asked is the read signal's rule
/// (`reads.rs`): a list, lookup or recall the service answered, other than a
/// hook's injection and the dashboard's own reads, from a chat not forgotten.
/// The usage log must reach back that far: a log that is off, was cleared or
/// began later, or is kept for less than 90 days, cannot tell, so the queue
/// gives none rather than guess.
async fn unasked(
    connection: &mut PgConnection,
    identity: &Identity,
    timestamp: i64,
) -> Result<(Vec<Found>, bool), AppError> {
    let since = timestamp - UNASKED_MS;
    let began: Option<i64> = sqlx::query_scalar(
        "SELECT occurred_at FROM mash.usage_events WHERE group_id=$1 ORDER BY occurred_at LIMIT 1",
    )
    .bind(&identity.group_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    if began.is_none_or(|began| began > since + COVER_SLACK_MS) {
        return Ok((Vec::new(), false));
    }
    let rows: Vec<(String,String,i64)> = sqlx::query_as("SELECT r.node_id,r.id,v.recorded_at FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND mash.effective_body(v)->>'review'='established' AND mash.effective_body(v)->'details'->>'state' IN ('accepted','active') AND coalesce((mash.effective_body(v)->>'effective_at')::bigint,$2)<=$2 AND v.recorded_at<=$3 AND NOT EXISTS(SELECT 1 FROM mash.record_confirmations c WHERE c.group_id=r.group_id AND c.node_id=r.node_id AND c.record_id=r.id AND c.confirmed_at>$3) AND NOT EXISTS(SELECT 1 FROM mash.record_reviews d WHERE d.group_id=r.group_id AND d.node_id=r.node_id AND d.record_id=r.id AND d.revision=r.revision AND d.reviewed_at>$3) AND NOT EXISTS(SELECT 1 FROM mash.usage_events e WHERE e.group_id=r.group_id AND e.occurred_at>$3 AND e.outcome='ok' AND e.operation IN ('recall_records','list_records','get_record') AND e.results @> jsonb_build_array(jsonb_build_object('node',r.node_id,'record',r.id)) AND NOT (COALESCE(e.caller='hook',false) OR COALESCE(e.client ~ '^mash-.*-hook$',false)) AND NOT COALESCE(e.caller IN ('dashboard','desktop'),false) AND NOT EXISTS(SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id AND t.node_id=e.node_id AND t.chat_id=e.caller_session)) ORDER BY v.recorded_at DESC,r.node_id,r.id LIMIT $4")
        .bind(&identity.group_id).bind(timestamp).bind(since).bind(i64::try_from(SCAN + 1).unwrap_or(i64::MAX))
        .fetch_all(connection).await.map_err(database)?;
    let limited = rows.len() > SCAN;
    let found = rows
        .into_iter()
        .take(SCAN)
        .map(|(node, id, since)| Found {
            reason: Reason::Unasked90Days,
            records: vec![(node, id)],
            since,
        })
        .collect();
    Ok((found, limited))
}

async fn entry(
    connection: &mut PgConnection,
    identity: &Identity,
    (node, id): &Key,
) -> Result<Entry, AppError> {
    let owner = Identity {
        node_id: node.clone(),
        ..identity.clone()
    };
    let get = records::Get {
        id: id.clone(),
        ..Default::default()
    };
    let record = reading::read(connection, &owner, &get).await?;
    let valid_from = match record.revisions.first() {
        Some(revision) => {
            validity::span(connection, &owner, id, revision.revision, &revision.body)
                .await?
                .0
        }
        None => None,
    };
    Ok(Entry {
        agent: validity::agent(connection, &owner, id).await?,
        valid_from,
        record,
        actions: Vec::new(),
    })
}

/// The reviews the service takes of a queued record without a citation.
async fn offered(
    connection: &mut PgConnection,
    identity: &Identity,
    reason: Reason,
    (node, id): &Key,
    entry: &Entry,
) -> Result<Vec<Action>, AppError> {
    Ok(match reason {
        Reason::Conflict | Reason::MayConflict => vec![Action::Holds, Action::BothHold],
        Reason::SourceChanged => vec![Action::Withdraw],
        Reason::Unasked90Days => vec![Action::StillHolds, Action::Withdraw],
        Reason::Unconfirmed => {
            let owner = Identity {
                node_id: node.clone(),
                ..identity.clone()
            };
            let revision = entry.record.revisions.first();
            let keep = match revision {
                Some(revision) if revision.evidence_current => {
                    super::review::person_cited(connection, &owner, id, revision.revision).await?
                }
                _ => false,
            };
            if keep {
                vec![Action::Keep, Action::Withdraw]
            } else {
                vec![Action::Withdraw]
            }
        }
    })
}

/// The blake3 of every item's reason and its records' machine, ID and
/// revision, in sorted order.
async fn revision(
    connection: &mut PgConnection,
    identity: &Identity,
    found: &[Found],
) -> Result<String, AppError> {
    let (nodes, ids): (Vec<&str>, Vec<&str>) = found
        .iter()
        .flat_map(|item| &item.records)
        .map(|(node, id)| (node.as_str(), id.as_str()))
        .unzip();
    let revisions: Vec<(String,String,i64)> = sqlx::query_as("SELECT r.node_id,r.id,r.revision FROM mash.records r JOIN unnest($2::text[],$3::text[]) AS q(node_id,id) ON q.node_id=r.node_id AND q.id=r.id WHERE r.group_id=$1")
        .bind(&identity.group_id).bind(&nodes).bind(&ids)
        .fetch_all(connection).await.map_err(database)?;
    let mut lines: Vec<String> = found
        .iter()
        .map(|item| {
            let mut records: Vec<String> = item
                .records
                .iter()
                .map(|(node, id)| {
                    let revision = revisions
                        .iter()
                        .find(|(n, i, _)| n == node && i == id)
                        .map_or(0, |found| found.2);
                    records::encode(&(node, id, revision))
                })
                .collect::<Result<_, _>>()?;
            records.sort();
            Ok(format!("{}\n{}", item.reason.name(), records.join("\n")))
        })
        .collect::<Result<_, AppError>>()?;
    lines.sort();
    Ok(blake3::hash(lines.join("\n\n").as_bytes())
        .to_hex()
        .to_string())
}
