//! Nodes whose label contains a text, read per kind with the text matched
//! before anything is grouped, those under the most chats first.
use super::{Binder, REFERENCE_SCOPE, Read, is_reference};
use crate::shared::protocol::graph::NodeKind;

/// Nodes of `kinds` whose label contains `text` (matched lower-cased), at
/// most `limit`, in the columns of [`super::labels`].
pub fn find(text: &str, kinds: &[NodeKind], limit: u32) -> Option<Read> {
    let mut binder = Binder::default();
    let text = binder.text(&text.to_lowercase());
    let has = |kind: NodeKind| kinds.contains(&kind);
    let matches = |column: &str| format!("position({text} IN lower({column})) > 0");
    let mut branches = Vec::new();
    if has(NodeKind::Project) {
        branches.push(format!(
            "SELECT 'project'::text AS kind,''::text AS scope,c.project_key AS key,
                    max(c.project_name) AS label,NULL::text AS detail,NULL::bigint AS level,
                    count(*)::bigint AS chats,NULL::bigint AS friction,max(c.updated_at) AS at
             FROM chats c WHERE c.project_key IS NOT NULL AND {} GROUP BY c.project_key",
            matches("c.project_name")
        ));
    }
    if has(NodeKind::Chat) {
        branches.push(format!(
            "SELECT 'chat',c.node,c.id,c.title,c.agent,NULL,NULL,NULL,c.started_at
             FROM chats c WHERE {}",
            matches("c.title")
        ));
    }
    if has(NodeKind::Chapter) {
        branches.push(format!(
            "SELECT 'chapter',n.node,n.chapter,min(n.statement),NULL,NULL,NULL,NULL,min(n.written_at)
             FROM chapter_notes n WHERE n.kind='sentence' AND {} GROUP BY n.node,n.chapter",
            matches("n.statement")
        ));
    }
    if has(NodeKind::Topic) {
        branches.push(format!(
            "SELECT 'topic','',t.topic_id,t.title,t.description,t.level,t.chats,NULL,t.written_at
             FROM topics t WHERE {}",
            matches("t.title")
        ));
    }
    if has(NodeKind::Subject) {
        branches.push(format!(
            "SELECT 'subject','',s.subject_id,s.subject,s.variants,NULL,s.chats,NULL,s.written_at
             FROM subjects s WHERE {}",
            matches("s.subject")
        ));
    }
    let references: Vec<String> = kinds
        .iter()
        .filter(|kind| is_reference(**kind))
        .map(|kind| binder.text(kind.as_str()))
        .collect();
    if !references.is_empty() {
        branches.push(format!(
            "SELECT r.kind,{REFERENCE_SCOPE},r.key,r.key,
                    CASE WHEN r.kind IN ('commit','file') THEN min(r.repository) END,NULL,
                    count(DISTINCT (r.source_id,r.chat_id))::bigint,NULL,NULL::timestamptz
             FROM references r WHERE r.kind IN ({}) AND {}
             GROUP BY r.kind,{REFERENCE_SCOPE},r.key",
            references.join(","),
            matches("r.key")
        ));
    }
    if has(NodeKind::Memory) {
        branches.push(format!(
            "SELECT 'memory',s.node,m.id,m.body,m.kind || ' ' || coalesce(m.effective_state,m.state),
                    NULL,NULL,NULL,m.recorded_at
             FROM memory_records m JOIN sources s ON s.id=m.source_id WHERE {}",
            matches("m.body")
        ));
    }
    if branches.is_empty() {
        return None;
    }
    Some(binder.read(format!(
        "SELECT kind,scope,key,label,detail,level,chats,friction,
                (extract(epoch FROM at)*1000)::bigint AS at
         FROM ({}) found(kind,scope,key,label,detail,level,chats,friction,at)
         ORDER BY chats DESC NULLS LAST,at DESC NULLS LAST,kind,scope,key
         LIMIT {limit}",
        branches.join("\n UNION ALL\n")
    )))
}
