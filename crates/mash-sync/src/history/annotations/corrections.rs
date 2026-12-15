//! The person's corrections of annotations: a typed decision about the
//! annotation as the page read it, written as the person's annotation of
//! the same chat content (source `person`) under the chat's own lock
//! (`super::lock_chat`), with its receipt in the same transaction. The stated revision is checked
//! inside that transaction; a page that is out of date is refused, and a
//! request repeated with its operation ID answers with the stored receipt.
use super::super::{HistoryStore, database};
use super::{LatestRow, latest, runs};
use crate::AppError;
use crate::shared::protocol::annotations::{
    Annotator, Claim, Correct, Correction, Fact, Source, State, WRONG, revision,
};
use crate::shared::server::Identity;
use sqlx::PgConnection;

/// The longest operation ID a correction may carry.
const OPERATION: usize = 256;

impl HistoryStore {
    /// Correct the chat's latest annotation on `identity`'s machine as the
    /// request states it, and answer with the revision written.
    pub async fn correct_annotation(
        &self,
        identity: &Identity,
        request: &Correct,
    ) -> Result<String, AppError> {
        if request.operation_id.is_empty() || request.operation_id.len() > OPERATION {
            return Err(AppError::usage(
                "a correction needs an operation ID of at most 256 characters",
            ));
        }
        let encoded = serde_json::to_vec(request)
            .map_err(|_| AppError::internal("encode an annotation correction"))?;
        let digest = blake3::hash(&encoded).to_hex().to_string();
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::lock_chat(&mut transaction, identity, &request.chat_id).await?;
        let stored: Option<(String, String)> = sqlx::query_as(
            "SELECT request_digest,revision FROM mash.annotation_operations
             WHERE group_id=$1 AND node_id=$2 AND operation_id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&request.operation_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database)?;
        if let Some((stored, revision)) = stored {
            transaction.rollback().await.map_err(database)?;
            if stored != digest {
                return Err(AppError::conflict(
                    "operation ID was already used for a different correction",
                ));
            }
            return Ok(revision);
        }
        let Some((row, shown)) = latest(
            &mut transaction,
            identity,
            &request.chat_id,
            Annotator::ChatFacets,
        )
        .await?
        else {
            return Err(AppError::not_found("this chat has no notes to correct"));
        };
        if shown.revision != request.revision {
            return Err(AppError::conflict(
                "the notes changed since this page read them; nothing was changed",
            ));
        }
        if shown.state != State::Current {
            return Err(AppError::usage(match shown.state {
                State::Stale => {
                    "these notes were written before the chat changed; annotate it again to correct them"
                }
                _ => "only notes written for the chat can be corrected",
            }));
        }
        let corrected = corrected(shown.facts, &request.correction)?;
        let written_at = runs::now().max(shown.written_at + 1);
        write(
            &mut transaction,
            identity,
            &request.chat_id,
            &row,
            corrected.as_deref(),
            written_at,
        )
        .await?;
        let revision = revision(
            Annotator::ChatFacets.as_str(),
            i64::from(row.annotator_version),
            &row.model,
            &row.input_digest,
            Source::Person.as_str(),
            written_at,
        );
        sqlx::query(
            "INSERT INTO mash.annotation_operations(group_id,node_id,operation_id,chat_id,
                 request_digest,revision,committed_at)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&request.operation_id)
        .bind(&request.chat_id)
        .bind(&digest)
        .bind(&revision)
        .bind(written_at)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(revision)
    }
}

/// The facts as the correction leaves them, or `None` when the person
/// marked the whole annotation wrong.
fn corrected(mut facts: Vec<Fact>, correction: &Correction) -> Result<Option<Vec<Fact>>, AppError> {
    let unchanged = || AppError::usage("the notes already say that");
    match correction {
        Correction::Wrong {} => return Ok(None),
        Correction::Goal { category } => {
            let goal = facts
                .iter_mut()
                .find_map(|fact| match &mut fact.claim {
                    Claim::Goal { category } => Some(category),
                    _ => None,
                })
                .ok_or_else(|| AppError::usage("these notes name no goal"))?;
            if goal == category {
                return Err(unchanged());
            }
            *goal = *category;
        }
        Correction::Outcome { value } => {
            let outcome = facts
                .iter_mut()
                .find_map(|fact| match &mut fact.claim {
                    Claim::Outcome { value } => Some(value),
                    _ => None,
                })
                .ok_or_else(|| AppError::usage("these notes name no outcome"))?;
            if outcome == value {
                return Err(unchanged());
            }
            *outcome = *value;
        }
        Correction::Remove { fact } => {
            let index = usize::try_from(*fact).unwrap_or(usize::MAX);
            match facts.get(index).map(|fact| &fact.claim) {
                Some(Claim::Friction | Claim::Choice { .. } | Claim::Topic { .. }) => {
                    facts.remove(index);
                }
                Some(_) => {
                    return Err(AppError::usage(
                        "only a friction moment, a choice or a topic can be removed; change the goal or outcome instead",
                    ));
                }
                None => return Err(AppError::usage("these notes have no such fact")),
            }
        }
    }
    Ok(Some(facts))
}

/// Replace the person's annotation of this content with `facts`, or with
/// one marked wrong.
async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    row: &LatestRow,
    facts: Option<&[Fact]>,
    written_at: i64,
) -> Result<(), AppError> {
    let annotator = Annotator::ChatFacets.as_str();
    let person = Source::Person.as_str();
    sqlx::query(
        "DELETE FROM mash.chat_annotations WHERE group_id=$1 AND node_id=$2 AND chat_id=$3
           AND annotator=$4 AND annotator_version=$5 AND model=$6 AND input_digest=$7 AND source=$8",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(annotator)
    .bind(row.annotator_version)
    .bind(&row.model)
    .bind(&row.input_digest)
    .bind(person)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    let (status, reason) = match facts {
        Some(_) => ("ok", None),
        None => ("excluded", Some(WRONG)),
    };
    sqlx::query(
        "INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,
             model,input_digest,prompt_digest,status,reason,source,written_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(annotator)
    .bind(row.annotator_version)
    .bind(&row.model)
    .bind(&row.input_digest)
    .bind(&row.prompt_digest)
    .bind(status)
    .bind(reason)
    .bind(person)
    .bind(written_at)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    for (ordinal, fact) in facts.unwrap_or_default().iter().enumerate() {
        sqlx::query(
            "INSERT INTO mash.chat_annotation_facts(group_id,node_id,chat_id,annotator,
                 annotator_version,model,input_digest,source,ordinal,facet,value,subject,
                 statement,message_id,quote,sources)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(annotator)
        .bind(row.annotator_version)
        .bind(&row.model)
        .bind(&row.input_digest)
        .bind(person)
        .bind(i32::try_from(ordinal).unwrap_or(i32::MAX))
        .bind(fact.claim.facet())
        .bind(fact.claim.value())
        .bind(fact.claim.subject())
        .bind(&fact.statement)
        .bind(&fact.message_id)
        .bind(&fact.quote)
        .bind(&fact.sources)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::protocol::annotations::{ChoiceKind, Goal, Outcome};

    fn apply(facts: Vec<Fact>, correction: &Correction) -> Option<Vec<Fact>> {
        corrected(facts, correction).unwrap()
    }

    fn fact(claim: Claim) -> Fact {
        Fact {
            claim,
            statement: "A statement.".into(),
            message_id: "m".into(),
            quote: "q".into(),
            sources: Vec::new(),
        }
    }

    fn facts() -> Vec<Fact> {
        vec![
            fact(Claim::Goal {
                category: Goal::FixBug,
            }),
            fact(Claim::Outcome {
                value: Outcome::Done,
            }),
            fact(Claim::Friction),
            fact(Claim::Choice {
                kind: ChoiceKind::Technology,
                subject: "jose".into(),
            }),
        ]
    }

    #[test]
    fn a_correction_changes_only_what_it_names() {
        let changed = apply(
            facts(),
            &Correction::Outcome {
                value: Outcome::Abandoned,
            },
        )
        .unwrap();
        assert_eq!(
            changed[1].claim,
            Claim::Outcome {
                value: Outcome::Abandoned
            }
        );
        assert_eq!(changed[0], facts()[0]);
        assert_eq!(changed[1].statement, facts()[1].statement);
        let removed = apply(facts(), &Correction::Remove { fact: 2 }).unwrap();
        assert_eq!(removed.len(), 3);
        assert!(!removed.iter().any(|fact| fact.claim == Claim::Friction));
        assert!(apply(facts(), &Correction::Wrong {}).is_none());
        for refused in [
            Correction::Remove { fact: 0 },
            Correction::Remove { fact: 9 },
            Correction::Goal {
                category: Goal::FixBug,
            },
        ] {
            assert!(corrected(facts(), &refused).is_err(), "{refused:?}");
        }
        assert!(
            corrected(
                vec![fact(Claim::Friction)],
                &Correction::Outcome {
                    value: Outcome::Done
                }
            )
            .is_err()
        );
    }
}
