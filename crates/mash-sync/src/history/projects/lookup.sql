SELECT DISTINCT node_id, 'repository' AS kind, repository AS value
FROM mash.chats WHERE group_id=$1 AND repository IS NOT NULL
UNION
SELECT DISTINCT node_id, 'folder', project
FROM mash.chats WHERE group_id=$1 AND project IS NOT NULL
UNION
SELECT DISTINCT node_id, 'folder', main_project
FROM mash.chats WHERE group_id=$1 AND main_project IS NOT NULL
UNION
-- Empty recalls can name a place with no chat or record yet. Their bounded
-- parameters are already masked; retain their resolution while the log does.
SELECT DISTINCT node_id,
       CASE parameters #>> '{scope,kind}' WHEN 'repository' THEN 'repository' ELSE 'folder' END,
       convert_to(coalesce(parameters #>> '{scope,identity}', parameters #>> '{scope,path}'), 'UTF8')
FROM mash.usage_events WHERE group_id=$1
  AND parameters #>> '{scope,kind}' IN ('repository', 'local_project')
  AND coalesce(parameters #>> '{scope,identity}', parameters #>> '{scope,path}') IS NOT NULL
