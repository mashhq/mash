//! The person's reviews: a second writer of a machine's record state. A
//! review is of one revision of one record and is written under the record
//! lock of the machine that owns the record, the lock that machine's own
//! changes take, so a review and an owner's revision never interleave. The stated
//! revision is checked inside that transaction; the receipt, the review and
//! the owner's record revision commit together.
use super::changes::first;
use super::{
    HistoryStore, Identity, database, evidence, mutation, now, reading, suggestions, validity,
};
use crate::{
    AppError,
    records::{
        self, Receipt, Review,
        review::{Action, Request, Target, Via},
    },
};
use sqlx::{PgConnection, types::Json};

/// The review an agent asked for through the record change it shares with
/// the owner's changes.
pub(super) fn of(request: &records::Mutation) -> Option<Request> {
    let records::Change::Review {
        expected,
        node_id,
        decision,
        target,
        evidence,
    } = &request.change
    else {
        return None;
    };
    Some(Request {
        operation_id: request.operation_id.clone(),
        record: Target {
            node_id: node_id.clone(),
            id: expected.id.clone(),
            revision: expected.revision,
        },
        action: *decision,
        related: target.clone(),
        via: Via::Agent,
        evidence: evidence.clone(),
    })
}

impl HistoryStore {
    /// Record the person's decision about a record any machine of the
    /// caller's group owns. A repeated operation ID answers with the stored
    /// receipt; a revision the record has moved past is refused.
    pub async fn review_record(
        &self,
        identity: &Identity,
        request: &Request,
    ) -> Result<Receipt, AppError> {
        records::bounded(&request.operation_id, 256, "operation ID")?;
        records::bounded(&request.record.id, 512, "record ID")?;
        let owner = Identity {
            node_id: request
                .record
                .node_id
                .clone()
                .unwrap_or_else(|| identity.node_id.clone()),
            ..identity.clone()
        };
        records::bounded(&owner.node_id, 512, "machine ID")?;
        let serialized = records::encode(request)?;
        if serialized.len() > 160_000 {
            return Err(AppError::usage("record review exceeds 160000 bytes"));
        }
        let digest = blake3::hash(serialized.as_bytes()).to_hex().to_string();
        let mut transaction = self.pool.begin().await.map_err(database)?;
        // The owners' record locks, in machine order: their mutations and
        // forgets take the same ones, one each. A pair on two machines takes
        // both. An agent's review also takes the reviewer's, whose chat its
        // evidence is in: a forget of that chat takes it too, so the review
        // either cites a chat still there or is seen by that forget.
        let mut machines = vec![owner.node_id.as_str()];
        if let Some(other) = request
            .related
            .as_ref()
            .and_then(|other| other.node_id.as_deref())
        {
            records::bounded(other, 512, "machine ID")?;
            machines.push(other);
        }
        if request.via == Via::Agent {
            machines.push(identity.node_id.as_str());
        }
        machines.sort_unstable();
        machines.dedup();
        for machine in machines {
            if !crate::history::locks::lock_record(&mut transaction, &owner.group_id, machine)
                .await?
            {
                return Err(AppError::usage("the record's machine is not in this group"));
            }
        }
        let previous: Option<(String,Json<Receipt>)> = sqlx::query_as("SELECT request_digest,result FROM mash.record_operations WHERE group_id=$1 AND node_id=$2 AND operation_id=$3")
            .bind(&owner.group_id).bind(&owner.node_id).bind(&request.operation_id).fetch_optional(&mut *transaction).await.map_err(database)?;
        if let Some((stored, result)) = previous {
            if stored != digest {
                return Err(records::conflict(
                    "operation ID was already used for a different request",
                ));
            }
            return Ok(result.0);
        }
        let (result, other) = apply(&mut transaction, identity, &owner, request, now()?).await?;
        sqlx::query("INSERT INTO mash.record_operations(group_id,node_id,operation_id,request_digest,result) VALUES($1,$2,$3,$4,$5)")
            .bind(&owner.group_id).bind(&owner.node_id).bind(&request.operation_id).bind(digest).bind(Json(&result))
            .execute(&mut *transaction).await.map_err(database)?;
        mutation::bump(&mut transaction, &owner).await?;
        if let Some(other) = other {
            mutation::bump(&mut transaction, &other).await?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }
}

/// One row to write: the reviewed record's machine, ID and revision, and the
/// other record of its pair with its machine.
struct Decision<'a> {
    node: &'a str,
    id: &'a str,
    revision: i64,
    action: Action,
    related: Option<(&'a str, &'a str, i64)>,
}

/// The receipt, and the other machine whose record a pair's review changed.
async fn apply(
    connection: &mut PgConnection,
    reviewer: &Identity,
    owner: &Identity,
    request: &Request,
    timestamp: i64,
) -> Result<(Receipt, Option<Identity>), AppError> {
    let record = current(
        connection,
        owner,
        &request.record.id,
        request.record.revision,
    )
    .await?;
    let cited = cite(connection, reviewer, request).await?;
    if request.action.pairs() != request.related.is_some() {
        return Err(AppError::usage(
            "holds and both_hold name the other record of the pair; other reviews name none",
        ));
    }
    let revision = first(&record)?;
    let body = &revision.body;
    // The machine of the other record of a pair: the record's own unless
    // named.
    let related = request.related.as_ref().map(|other| Identity {
        node_id: other
            .node_id
            .clone()
            .unwrap_or_else(|| owner.node_id.clone()),
        ..owner.clone()
    });
    let mut decisions = vec![Decision {
        node: &owner.node_id,
        id: &request.record.id,
        revision: request.record.revision,
        action: request.action,
        related: request
            .related
            .as_ref()
            .zip(related.as_ref())
            .map(|(other, machine)| (machine.node_id.as_str(), other.id.as_str(), other.revision)),
    }];
    match (request.action, &request.related) {
        (Action::Keep, _) => {
            if body.review != Review::Candidate || validity::ended(&body.details) {
                return Err(AppError::usage(
                    "only a candidate that is not superseded or withdrawn can be kept",
                ));
            }
            if !revision.evidence_current {
                return Err(AppError::usage(
                    "the message this record cites changed or is gone; correct it with an agent before keeping it",
                ));
            }
            // A click is attribution, not the person's words: without a
            // cited reply, the record itself must rest on something the
            // person typed.
            if cited.is_none()
                && !person_cited(connection, owner, &record.id, revision.revision).await?
            {
                return Err(AppError::usage(
                    "this record cites none of the person's own messages; keep it through an agent, which cites the person's reply",
                ));
            }
        }
        (Action::Withdraw, _) => {
            if validity::ended(&body.details) {
                return Err(AppError::usage(
                    "the record is already superseded or withdrawn",
                ));
            }
        }
        (Action::StillHolds, _) => {
            if body.review != Review::Established || !body.details.current() {
                return Err(AppError::usage(
                    "only an established record in force can be marked as still holding",
                ));
            }
        }
        (Action::Holds | Action::BothHold, Some(other)) => {
            let machine = related.as_ref().unwrap_or(owner);
            pair(connection, owner, &record, machine, other, timestamp).await?;
            decisions.push(Decision {
                node: &machine.node_id,
                id: &other.id,
                revision: other.revision,
                action: if request.action == Action::Holds {
                    Action::Withdraw
                } else {
                    Action::BothHold
                },
                related: Some((&owner.node_id, &request.record.id, request.record.revision)),
            });
        }
        (Action::Holds | Action::BothHold, None) => {}
    }
    write(
        connection,
        reviewer,
        owner,
        request,
        cited.as_ref(),
        &decisions,
        timestamp,
    )
    .await?;
    let other = related.filter(|other| other.node_id != owner.node_id);
    Ok((receipt(record.id, request, other.as_ref()), other))
}

/// What the review answers: the reviewed record, and the other record of a
/// pair with its machine when that is another.
fn receipt(record_id: String, request: &Request, other: Option<&Identity>) -> Receipt {
    Receipt {
        record_id,
        revision: request.record.revision,
        related: request.related.as_ref().map(|other| records::Expected {
            id: other.id.clone(),
            revision: other.revision,
        }),
        related_node: other.map(|other| other.node_id.clone()),
        reused: false,
        may_conflict: Vec::new(),
    }
}

/// Writes each decision as its row, under the machine that owns its record.
async fn write(
    connection: &mut PgConnection,
    reviewer: &Identity,
    owner: &Identity,
    request: &Request,
    cited: Option<&records::Evidence>,
    decisions: &[Decision<'_>],
    timestamp: i64,
) -> Result<(), AppError> {
    for decision in decisions {
        // The other record's machine is named only when it is not this
        // row's.
        let related_node = decision
            .related
            .map(|other| other.0)
            .filter(|node| *node != decision.node);
        // A decision made again is the latest word of its kind.
        sqlx::query("INSERT INTO mash.record_reviews(group_id,node_id,record_id,revision,action,related_id,related_revision,related_node,reviewed_at,reviewer_node,via,evidence_chat,evidence_message,operation_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT (group_id,node_id,record_id,revision,action,COALESCE(related_node,''::text),COALESCE(related_id,''::text)) DO UPDATE SET related_revision=excluded.related_revision,reviewed_at=excluded.reviewed_at,reviewer_node=excluded.reviewer_node,via=excluded.via,evidence_chat=excluded.evidence_chat,evidence_message=excluded.evidence_message,operation_id=excluded.operation_id")
            .bind(&owner.group_id).bind(decision.node).bind(decision.id).bind(decision.revision).bind(decision.action.name())
            .bind(decision.related.map(|other| other.1)).bind(decision.related.map(|other| other.2)).bind(related_node)
            .bind(timestamp).bind(&reviewer.node_id).bind(request.via.name())
            .bind(cited.map(|source| &source.chat_id)).bind(cited.map(|source| &source.message_id))
            .bind(&request.operation_id)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(())
}

/// The record as it reads now, when `revision` is still its current one.
async fn current(
    connection: &mut PgConnection,
    owner: &Identity,
    id: &str,
    revision: i64,
) -> Result<records::Record, AppError> {
    let get = records::Get {
        id: id.to_owned(),
        ..Default::default()
    };
    let record = reading::read(connection, owner, &get).await?;
    if record.current_revision != revision {
        return Err(records::conflict(
            "record revision changed; reread before reviewing",
        ));
    }
    Ok(record)
}

/// Refuses unless `record` and `other` are a live contradiction or a pair
/// the queue suggests: two different records, linked as contradicting on
/// one machine or of one kind and scope saying what may conflict on any,
/// both established and in force as they read now.
async fn pair(
    connection: &mut PgConnection,
    owner: &Identity,
    record: &records::Record,
    machine: &Identity,
    other: &Target,
    timestamp: i64,
) -> Result<(), AppError> {
    records::bounded(&other.id, 512, "record ID")?;
    if other.id == record.id && machine.node_id == owner.node_id {
        return Err(AppError::usage("a pair is two different records"));
    }
    let related = current(connection, machine, &other.id, other.revision).await?;
    let linked: bool = machine.node_id == owner.node_id && sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.record_links WHERE group_id=$1 AND node_id=$2 AND relation='contradicts' AND ((source_id=$3 AND target_id=$4) OR (source_id=$4 AND target_id=$3)))")
        .bind(&owner.group_id).bind(&owner.node_id).bind(&record.id).bind(&other.id)
        .fetch_one(&mut *connection).await.map_err(database)?;
    let keys = [
        (owner.node_id.clone(), record.id.clone()),
        (machine.node_id.clone(), other.id.clone()),
    ];
    if !linked
        && !suggestions::suggested(connection, &owner.group_id, &keys[0], &keys[1], timestamp)
            .await?
    {
        return Err(AppError::usage(
            "the two records are neither linked as contradicting nor a pair that may conflict",
        ));
    }
    for side in [record, &related] {
        let body = &first(side)?.body;
        if body.review != Review::Established || !body.details.current() {
            return Err(AppError::usage(
                "both records of the pair must be established and in force",
            ));
        }
    }
    Ok(())
}

/// The person's message an agent's review rests on. The dashboard cites
/// none, and may not claim one.
async fn cite(
    connection: &mut PgConnection,
    reviewer: &Identity,
    request: &Request,
) -> Result<Option<records::Evidence>, AppError> {
    match request.via {
        Via::Dashboard if request.evidence.is_empty() => Ok(None),
        Via::Dashboard => Err(AppError::usage("a dashboard review cites no message")),
        Via::Agent => {
            let [citation] = request.evidence.as_slice() else {
                return Err(AppError::usage(
                    "a review cites exactly one message: the person's own reply deciding it",
                ));
            };
            // The reply endorses the decision wherever the review chat is,
            // so its scope is not the record's.
            let citation = records::Citation {
                purpose: records::EvidenceUse::Endorsement,
                ..citation.clone()
            };
            let sources = evidence::verify(
                connection,
                reviewer,
                &records::Scope::Personal,
                &[citation],
                true,
            )
            .await?;
            Ok(sources.into_iter().next())
        }
    }
}

/// Whether the revision cites a message the person typed that still reads
/// as cited.
pub(super) async fn person_cited(
    connection: &mut PgConnection,
    owner: &Identity,
    id: &str,
    revision: i64,
) -> Result<bool, AppError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.record_evidence e JOIN mash.message_details m ON m.group_id=e.group_id AND m.node_id=e.node_id AND m.chat_id=e.chat_id AND m.id=e.message_id WHERE e.group_id=$1 AND e.node_id=$2 AND e.record_id=$3 AND e.revision=$4 AND m.role='user' AND m.origin='person' AND m.content_fingerprint=e.fingerprint)")
        .bind(&owner.group_id).bind(&owner.node_id).bind(id).bind(revision)
        .fetch_one(connection).await.map_err(database)
}
