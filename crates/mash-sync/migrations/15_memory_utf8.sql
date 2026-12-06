-- Preserve arbitrary memory text in canonical JSON and UTF-8 bytes.
DROP VIEW mash_analytics_v1.evidence;
DROP VIEW mash_analytics_v1.memories;
ALTER TABLE mash.records ADD COLUMN analytical_nul boolean NOT NULL DEFAULT false;
ALTER TABLE mash.record_revisions ADD COLUMN analytical_nul boolean NOT NULL DEFAULT false;
ALTER TABLE mash.record_revisions ADD COLUMN statement_lower bytea;
UPDATE mash.record_revisions SET statement_lower=convert_to(lower(body->>'statement'),'UTF8');
ALTER TABLE mash.record_revisions
    ALTER COLUMN statement_lower SET NOT NULL,
    ALTER COLUMN body TYPE json USING body::json;
ALTER TABLE mash.record_evidence
    DROP CONSTRAINT record_evidence_quote_check,
    ALTER COLUMN quote TYPE bytea USING convert_to(quote,'UTF8'),
    ADD CONSTRAINT record_evidence_quote_check CHECK (octet_length(quote)>0);

CREATE VIEW mash_analytics_v1.memories WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,machine.instance AS source_id,r.id,r.kind,
       r.display_scope AS scope,r.revision,v.display_body->>'statement' AS body,
       to_timestamp(v.recorded_at::double precision / 1000) AS recorded_at,
       (r.analytical_nul OR v.analytical_nul) AS analytical_nul
FROM mash.records r JOIN mash.machines machine USING(group_id,node_id)
JOIN mash.record_revisions v
  ON (v.group_id,v.node_id,v.record_id,v.revision)=(r.group_id,r.node_id,r.id,r.revision)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE r.group_id=s.group_id AND r.node_id=ANY(s.nodes)
  AND NOT r.forgotten AND NOT EXISTS (
    SELECT 1 FROM mash.record_evidence e
    LEFT JOIN mash.messages m
      ON (m.group_id,m.node_id,m.chat_id,m.id)=(e.group_id,e.node_id,e.chat_id,e.message_id)
    WHERE (e.group_id,e.node_id,e.record_id,e.revision)=(r.group_id,r.node_id,r.id,r.revision)
      AND (m.id IS NULL OR m.content_fingerprint<>e.fingerprint
           OR position(e.quote IN m.content)=0
           OR (e.source_role IS NOT NULL AND m.role<>e.source_role)
           OR EXISTS (SELECT 1 FROM mash.tombstones t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(e.group_id,e.node_id,e.chat_id)))
);
CREATE VIEW mash_analytics_v1.evidence WITH (security_barrier=true) AS
SELECT e.group_id,e.node_id,r.source_id,e.record_id,e.revision,
       e.chat_id,e.message_id,e.display_quote AS quote
FROM mash.record_evidence e JOIN mash_analytics_v1.memories r
  ON (r.group_id,r.node_id,r.id,r.revision)=(e.group_id,e.node_id,e.record_id,e.revision);
GRANT SELECT ON ALL TABLES IN SCHEMA mash_analytics_v1 TO mash_analytics_reader;
