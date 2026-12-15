-- How complete one machine's history is ($1 group, $2 machine, $3 and $4
-- every agent and its current interpretation version, side by side): the
-- agents scanned, those never scanned
-- whole, the scans still active, the open incompleteness, the retained
-- rejections and whether a source was read by an older interpretation of
-- its agent.
WITH current AS (
    SELECT * FROM unnest($3::text[],$4::bigint[]) v(provider,version)
), scans AS (
    SELECT provider,selection,complete,interpretation_version,start_sequence
    FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2
), whole AS (
    -- Each agent's latest scan of everything decides for it.
    SELECT DISTINCT ON(provider) provider,complete,interpretation_version,start_sequence
    FROM scans WHERE selection='everything' ORDER BY provider,start_sequence DESC
)
SELECT
    (SELECT count(DISTINCT provider) FROM scans),
    (SELECT count(DISTINCT s.provider) FROM scans s
      WHERE NOT EXISTS(SELECT 1 FROM whole w WHERE w.provider=s.provider)),
    (SELECT count(*) FROM scans WHERE complete IS NULL),
    (SELECT count(*) FROM whole w WHERE complete=false OR NOT EXISTS(
        SELECT 1 FROM current v WHERE v.provider=w.provider AND v.version=w.interpretation_version))
    -- A narrower scan since then that did not finish reading what it chose.
    + (SELECT count(*) FROM scans s JOIN whole w USING(provider)
        WHERE s.selection<>'everything' AND s.complete=false AND s.start_sequence>w.start_sequence),
    (SELECT count(*) FROM mash.source_rejections WHERE group_id=$1 AND node_id=$2),
    EXISTS(SELECT 1 FROM mash.source_contributions c WHERE c.group_id=$1 AND c.node_id=$2
      AND NOT EXISTS(SELECT 1 FROM current v WHERE v.provider=c.provider AND v.version=c.interpretation_version))
