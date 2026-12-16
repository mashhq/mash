//! The graph explorer's reads over the `graph_edges` and `graph_nodes`
//! views: one node's links, the node itself, and nodes found by label. The
//! service runs them through the analytics reader like any query; they live
//! here beside the views so their PostgreSQL tests run them as served.

/// The focus's links, each neighbour's columns from `graph_nodes`, at most
/// `$limit` per kind of link, direction and kind of neighbour, latest first.
pub const NEIGHBOURHOOD: &str = "
WITH sided AS (
    SELECT relation,detail,true AS outward,to_kind AS kind,to_scope AS scope,to_key AS key,
           node,chat_id,message_id,at
    FROM graph_edges WHERE from_kind=$kind AND from_scope=$scope AND from_key=$key
    UNION ALL
    SELECT relation,detail,false,from_kind,from_scope,from_key,node,chat_id,message_id,at
    FROM graph_edges WHERE to_kind=$kind AND to_scope=$scope AND to_key=$key
), ranked AS (
    SELECT s.*,
           row_number() OVER (PARTITION BY relation,kind,outward ORDER BY at DESC NULLS LAST,scope,key) AS rank,
           count(*) OVER (PARTITION BY relation,kind,outward) AS total
    FROM sided s
)
SELECT r.relation,r.detail,r.outward,r.kind,r.scope,r.key,r.node,r.chat_id,r.message_id,r.total,
       n.label,n.detail AS node_detail,n.level,n.chats,n.friction,
       (extract(epoch FROM n.at)*1000)::bigint AS node_at
FROM ranked r LEFT JOIN graph_nodes n ON (n.kind,n.scope,n.key)=(r.kind,r.scope,r.key)
WHERE r.rank <= $limit
ORDER BY r.relation,r.kind,r.outward,r.rank";

pub const FOCUS: &str = "
SELECT kind,scope,key,label,detail,level,chats,friction,(extract(epoch FROM at)*1000)::bigint AS at
FROM graph_nodes WHERE kind=$kind AND scope=$scope AND key=$key LIMIT 1";

/// Nodes of the kinds named by the parameters `names` (`$kind0`, ...) whose
/// label contains `$text`, lower-cased, those under the most chats first.
pub fn find(names: &[String], limit: u32) -> String {
    format!(
        "SELECT kind,scope,key,label,detail,level,chats,friction,
                (extract(epoch FROM at)*1000)::bigint AS at
         FROM graph_nodes
         WHERE kind IN ({}) AND label IS NOT NULL AND position($text IN lower(label)) > 0
         ORDER BY chats DESC NULLS LAST,at DESC NULLS LAST,kind,scope,key
         LIMIT {limit}",
        names.join(",")
    )
}
