-- Drain admitted schema21 writers before publishing the new columns, view and guard.
LOCK TABLE mash.machines IN EXCLUSIVE MODE;

-- A tool row is in an analytical selection through its call and result
-- messages: each endpoint's timestamp decides a time window, its turn a turn
-- selection, and both feed the estimated duration. Reading them from the
-- messages joined every tool row to every selected message twice. The row now
-- carries its endpoints' timestamp and turn, written with it in the chat's
-- transaction. One pass fills the rows already stored; an endpoint id always
-- names a message of the row's own chat, written in that same transaction.
ALTER TABLE mash.tool_activity
    ADD COLUMN call_created_at bigint,
    ADD COLUMN call_turn_id text,
    ADD COLUMN result_created_at bigint,
    ADD COLUMN result_turn_id text;
UPDATE mash.tool_activity t
SET call_created_at=e.call_created_at,call_turn_id=e.call_turn_id,
    result_created_at=e.result_created_at,result_turn_id=e.result_turn_id
FROM (
    SELECT a.group_id,a.node_id,a.id,
           c.created_at AS call_created_at,c.turn_id AS call_turn_id,
           r.created_at AS result_created_at,r.turn_id AS result_turn_id
    FROM mash.tool_activity a
    LEFT JOIN mash.messages c
      ON (c.group_id,c.node_id,c.id)=(a.group_id,a.node_id,a.call_message_id)
    LEFT JOIN mash.messages r
      ON (r.group_id,r.node_id,r.id)=(a.group_id,a.node_id,a.result_message_id)
    WHERE c.created_at IS NOT NULL OR c.turn_id IS NOT NULL
       OR r.created_at IS NOT NULL OR r.turn_id IS NOT NULL
) e
WHERE (t.group_id,t.node_id,t.id)=(e.group_id,e.node_id,e.id);
ANALYZE mash.tool_activity;

CREATE OR REPLACE VIEW mash_analytics_v1.tool_calls WITH (security_barrier=true) AS
SELECT t.group_id,t.node_id,machine.instance AS source_id,t.id,t.chat_id,t.turn_id,t.call_id,
       t.tool_name,t.tool_kind,t.call_message_id,t.result_message_id,t.status,
       t.duration_ms,to_timestamp(t.started_at::double precision / 1000) AS started_at,
       to_timestamp(t.completed_at::double precision / 1000) AS completed_at,
       t.duration_source,t.duration_message_id,t.pairing_status,t.duration_status,
       t.call_execution,t.result_execution,
       t.call_created_at,t.call_turn_id,t.result_created_at,t.result_turn_id
FROM mash.tool_activity t JOIN mash.machines machine USING(group_id,node_id)
WHERE t.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND t.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(t.group_id,t.node_id,t.chat_id));

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '22' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;
