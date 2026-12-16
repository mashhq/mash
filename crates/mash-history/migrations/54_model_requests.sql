-- Schema 54: the model requests the service's gateway forwarded for a
-- group's machines (Mashy's answers, report sections and Your month,
-- interpretations and questions), each with the tokens (those read from the
-- model service's prompt cache among them) and cost the model service
-- reported, so a group's monthly limits hold across every machine.
-- A row names the machine whose credential sent it and the model; it holds
-- no chat text and no message content. Removing a machine deletes its rows.
--
-- No stored row changes and no search view is invalidated. The analytical
-- reader is granted nothing.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '54' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.model_requests (
    group_id text NOT NULL,
    node_id text NOT NULL,
    -- Milliseconds since the epoch, when the reply ended.
    at bigint NOT NULL,
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    input_tokens bigint NOT NULL CHECK (input_tokens >= 0),
    -- Of input_tokens, those the model service read from its prompt cache.
    cached_input_tokens bigint NOT NULL,
    output_tokens bigint NOT NULL CHECK (output_tokens >= 0),
    reasoning_tokens bigint NOT NULL CHECK (reasoning_tokens >= 0),
    -- What the service said it charged, when it said so.
    charged_cost_usd double precision CHECK (charged_cost_usd >= 0),
    -- The charge, else the tokens at the service's listed prices.
    cost_usd double precision CHECK (cost_usd >= 0),
    -- Whether cost_usd is an estimate, or unknown.
    cost_estimated boolean NOT NULL,
    CHECK (cached_input_tokens BETWEEN 0 AND input_tokens),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
CREATE INDEX model_requests_at ON mash.model_requests(group_id,at);

CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.model_requests
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
