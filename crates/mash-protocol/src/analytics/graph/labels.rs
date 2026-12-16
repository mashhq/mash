//! What the explorer shows of the nodes one expansion reached, and of its
//! focus: a label, a line of detail, a topic's level, the selected chats
//! under a node, a chat's or chapter's friction and a time. One branch per
//! kind present, each reading only the named keys.
use super::{Binder, REFERENCE_SCOPE, Read, is_reference, of};
use crate::shared::protocol::graph::{NodeKind, NodeRef};

/// `(a,b) IN (($x,$y),...)` over the nodes' scopes and keys.
fn pairs(binder: &mut Binder, nodes: &[&NodeRef], scope: &str, key: &str) -> String {
    let listed: Vec<String> = nodes
        .iter()
        .map(|node| format!("({},{})", binder.text(&node.scope), binder.text(&node.key)))
        .collect();
    format!("({scope},{key}) IN ({})", listed.join(","))
}

/// `a IN ($x,...)` over the nodes' keys.
fn keys(binder: &mut Binder, nodes: &[&NodeRef], key: &str) -> String {
    let listed: Vec<String> = nodes.iter().map(|node| binder.text(&node.key)).collect();
    format!("{key} IN ({})", listed.join(","))
}

/// Labels of `nodes`; `None` when there are none to read.
pub fn labels(nodes: &[NodeRef]) -> Option<Read> {
    let mut binder = Binder::default();
    let mut branches = Vec::new();
    let projects = of(nodes, NodeKind::Project);
    if !projects.is_empty() {
        let filter = keys(&mut binder, &projects, "c.project_key");
        branches.push(format!(
            "SELECT 'project'::text AS kind,''::text AS scope,c.project_key AS key,
                    max(c.project_name) AS label,NULL::text AS detail,NULL::bigint AS level,
                    count(*)::bigint AS chats,NULL::bigint AS friction,max(c.updated_at) AS at
             FROM chats c WHERE {filter} GROUP BY c.project_key"
        ));
    }
    let chats = of(nodes, NodeKind::Chat);
    if !chats.is_empty() {
        let filter = pairs(&mut binder, &chats, "c.node", "c.id");
        branches.push(format!(
            "SELECT 'chat'::text,c.node,c.id,c.title,c.agent,NULL::bigint,NULL::bigint,
                    (SELECT max(a.friction_count) FROM annotations a
                     WHERE (a.source_id,a.chat_id)=(c.source_id,c.id) AND a.latest),c.started_at
             FROM chats c WHERE {filter}"
        ));
    }
    let chapters = of(nodes, NodeKind::Chapter);
    if !chapters.is_empty() {
        let filter = pairs(&mut binder, &chapters, "n.node", "n.chapter");
        branches.push(format!(
            "SELECT 'chapter'::text,n.node,n.chapter,
                    (SELECT x.statement FROM chapter_notes x
                     WHERE (x.node,x.chapter)=(n.node,n.chapter) AND x.kind='sentence'
                     ORDER BY x.ordinal LIMIT 1),
                    NULL::text,NULL::bigint,NULL::bigint,count(*) FILTER (WHERE n.kind='friction'),
                    min(n.written_at)
             FROM chapter_notes n WHERE {filter} GROUP BY n.node,n.chapter"
        ));
    }
    let topics = of(nodes, NodeKind::Topic);
    if !topics.is_empty() {
        let filter = keys(&mut binder, &topics, "t.topic_id");
        branches.push(format!(
            "SELECT 'topic'::text,''::text,t.topic_id,t.title,t.description,t.level,t.chats,NULL::bigint,
                    t.written_at
             FROM topics t WHERE {filter}"
        ));
    }
    let subjects = of(nodes, NodeKind::Subject);
    if !subjects.is_empty() {
        let filter = keys(&mut binder, &subjects, "s.subject_id");
        branches.push(format!(
            "SELECT 'subject'::text,''::text,s.subject_id,s.subject,s.variants,NULL::bigint,s.chats,
                    NULL::bigint,s.written_at
             FROM subjects s WHERE {filter}"
        ));
    }
    let references: Vec<&NodeRef> = nodes
        .iter()
        .filter(|node| is_reference(node.kind))
        .collect();
    if !references.is_empty() {
        // Keys are read with their kinds; the repository a commit or file
        // is under is matched by the caller against the scope it asked.
        let listed: Vec<String> = references
            .iter()
            .map(|node| {
                format!(
                    "({},{})",
                    binder.text(node.kind.as_str()),
                    binder.text(&node.key)
                )
            })
            .collect();
        branches.push(format!(
            "SELECT r.kind,{REFERENCE_SCOPE},r.key,r.key,
                    CASE WHEN r.kind IN ('commit','file') THEN min(r.repository) END,NULL::bigint,
                    count(DISTINCT (r.source_id,r.chat_id))::bigint,NULL::bigint,NULL::timestamptz
             FROM references r WHERE (r.kind,r.key) IN ({})
             GROUP BY r.kind,{REFERENCE_SCOPE},r.key",
            listed.join(",")
        ));
    }
    let memories = of(nodes, NodeKind::Memory);
    if !memories.is_empty() {
        let filter = pairs(&mut binder, &memories, "s.node", "m.id");
        branches.push(format!(
            "SELECT 'memory'::text,s.node,m.id,m.body,
                    m.kind || ' ' || coalesce(m.effective_state,m.state),
                    NULL::bigint,NULL::bigint,NULL::bigint,m.recorded_at
             FROM memory_records m JOIN sources s ON s.id=m.source_id WHERE {filter}"
        ));
    }
    if branches.is_empty() {
        return None;
    }
    Some(binder.read(format!(
        "SELECT kind,scope,key,label,detail,level,chats,friction,
                (extract(epoch FROM at)*1000)::bigint AS at
         FROM ({}) labelled(kind,scope,key,label,detail,level,chats,friction,at)",
        branches.join("\n UNION ALL\n")
    )))
}
