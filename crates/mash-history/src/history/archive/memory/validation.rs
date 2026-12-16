use super::{AppError, Identity, PgConnection, Row, database, invalid, records};
use sqlx::AssertSqlSafe;

fn digest(value: &str) -> Result<(), AppError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(invalid("invalid memory fingerprint"));
    }
    Ok(())
}

pub(super) fn row(row: &Row) -> Result<(), AppError> {
    match row {
        Row::Header { id, revision, .. } | Row::Revision { id, revision, .. } => {
            records::bounded(id, 512, "record ID")?;
            if !(1..=1001).contains(revision) {
                return Err(invalid("unsupported memory revision"));
            }
        }
        Row::Evidence {
            source, position, ..
        } => {
            records::bounded(&source.chat_id, 512, "evidence chat ID")?;
            records::bounded(&source.message_id, 512, "evidence message ID")?;
            digest(&source.fingerprint)?;
            if !(0..256).contains(position)
                || crate::redaction::private(&source.quote) != source.quote
            {
                return Err(invalid("invalid memory evidence"));
            }
        }
        Row::Operation {
            id, digest: hash, ..
        }
        | Row::ExtractionOperation {
            id, digest: hash, ..
        } => {
            records::bounded(id, 256, "memory operation ID")?;
            digest(hash)?;
            if let Row::ExtractionOperation { result, .. } = row {
                digest(&result.source_fingerprint)?;
                if result.records.len() > 64 {
                    return Err(invalid("too many extraction receipts"));
                }
            }
        }
        Row::Review {
            id,
            revision,
            related_id,
            related_revision,
            related_node,
            reviewer,
            evidence_chat,
            evidence_message,
            operation_id,
            ..
        } => {
            records::bounded(id, 512, "record ID")?;
            records::bounded(operation_id, 256, "memory operation ID")?;
            let names = [
                related_id,
                related_node,
                reviewer,
                evidence_chat,
                evidence_message,
            ];
            for name in names.into_iter().flatten() {
                records::bounded(name, 512, "review reference")?;
            }
            if !(1..=1001).contains(revision)
                || related_id.is_some() != related_revision.is_some()
                || (related_node.is_some() && related_id.is_none())
                || evidence_chat.is_some() != evidence_message.is_some()
            {
                return Err(invalid("invalid memory review"));
            }
        }
        Row::Checkpoint {
            chat_id,
            source_fingerprint,
            ..
        } => {
            records::bounded(chat_id, 512, "checkpoint chat ID")?;
            records::bounded(source_fingerprint, 256, "checkpoint fingerprint")?;
        }
        _ => {}
    }
    Ok(())
}

pub(in crate::history::archive) async fn verify(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    for (sql, reason) in [
        (
            "SELECT EXISTS(SELECT 1 FROM mash.records r WHERE r.group_id=$1 AND r.node_id=$2 AND ((NOT r.forgotten AND r.revision<>(SELECT count(*) FROM mash.record_revisions v WHERE v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id)) OR (r.forgotten AND EXISTS(SELECT 1 FROM mash.record_revisions v WHERE v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id))))",
            "incomplete or forgotten memory revision history",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_revisions v JOIN mash.records r ON r.group_id=v.group_id AND r.node_id=v.node_id AND r.id=v.record_id WHERE v.group_id=$1 AND v.node_id=$2 AND (v.revision>r.revision OR v.display_body#>>'{details,kind}'<>r.kind OR NOT EXISTS(SELECT 1 FROM mash.record_evidence e WHERE e.group_id=v.group_id AND e.node_id=v.node_id AND e.record_id=v.record_id AND e.revision=v.revision)))",
            "memory revision lacks evidence or has a different kind",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_links l JOIN mash.records a ON a.group_id=l.group_id AND a.node_id=l.node_id AND a.id=l.source_id JOIN mash.records b ON b.group_id=l.group_id AND b.node_id=l.node_id AND b.id=l.target_id WHERE l.group_id=$1 AND l.node_id=$2 AND (a.owner<>b.owner OR a.scope<>b.scope OR a.forgotten OR b.forgotten))",
            "memory link crosses scope or references forgotten history",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_confirmations c WHERE c.group_id=$1 AND c.node_id=$2 AND NOT EXISTS(SELECT 1 FROM mash.record_evidence e WHERE e.group_id=c.group_id AND e.node_id=c.node_id AND e.record_id=c.record_id AND e.revision=c.revision AND e.message_id=c.message_id))",
            "confirmation has no retained evidence",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_reviews d WHERE d.group_id=$1 AND d.node_id=$2 AND d.related_id IS NOT NULL AND d.related_node IS NULL AND NOT EXISTS(SELECT 1 FROM mash.records r WHERE r.group_id=d.group_id AND r.node_id=d.node_id AND r.id=d.related_id AND NOT r.forgotten AND r.revision>=d.related_revision))",
            "memory review names a missing record",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_links a JOIN mash.record_links b ON b.group_id=a.group_id AND b.node_id=a.node_id AND ((a.source_id=b.source_id AND a.target_id=b.target_id) OR (a.source_id=b.target_id AND a.target_id=b.source_id)) WHERE a.group_id=$1 AND a.node_id=$2 AND a.relation='supports' AND b.relation='contradicts')",
            "opposite memory relationships",
        ),
        (
            "WITH RECURSIVE paths(source,target) AS (SELECT source_id,target_id FROM mash.record_links WHERE group_id=$1 AND node_id=$2 AND relation='supersedes' UNION SELECT p.source,l.target_id FROM paths p JOIN mash.record_links l ON l.source_id=p.target WHERE l.group_id=$1 AND l.node_id=$2 AND l.relation='supersedes') SELECT EXISTS(SELECT 1 FROM paths WHERE source=target)",
            "memory supersession cycle",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_links l JOIN mash.records a ON a.group_id=l.group_id AND a.node_id=l.node_id AND a.id=l.source_id JOIN mash.records b ON b.group_id=l.group_id AND b.node_id=l.node_id AND b.id=l.target_id JOIN mash.record_revisions v ON v.group_id=b.group_id AND v.node_id=b.node_id AND v.record_id=b.id AND v.revision=b.revision WHERE l.group_id=$1 AND l.node_id=$2 AND l.relation='supersedes' AND (a.kind<>b.kind OR v.display_body#>>'{details,state}'<>'superseded'))",
            "invalid supersession state",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM mash.record_evidence e JOIN mash.tombstones t ON t.group_id=e.group_id AND t.node_id=e.node_id AND t.chat_id=e.chat_id WHERE e.group_id=$1 AND e.node_id=$2)",
            "memory evidence refers to forgotten history",
        ),
        (
            "WITH receipts AS (SELECT result FROM mash.record_operations WHERE group_id=$1 AND node_id=$2 UNION ALL SELECT item FROM mash.record_extractions x CROSS JOIN LATERAL jsonb_array_elements(x.result->'records') item WHERE x.group_id=$1 AND x.node_id=$2), targets AS (SELECT result->>'record_id' AS id,(result->>'revision')::bigint AS revision FROM receipts UNION ALL SELECT result#>>'{related,id}',(result#>>'{related,revision}')::bigint FROM receipts WHERE result#>>'{related,id}' IS NOT NULL AND result->>'related_node' IS NULL) SELECT EXISTS(SELECT 1 FROM targets t WHERE t.revision<1 OR NOT EXISTS(SELECT 1 FROM mash.records r WHERE r.group_id=$1 AND r.node_id=$2 AND r.id=t.id AND r.revision>=t.revision))",
            "memory receipt references missing history",
        ),
    ] {
        let invalid: bool = sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
        if invalid {
            return Err(super::invalid(reason));
        }
    }
    Ok(())
}
