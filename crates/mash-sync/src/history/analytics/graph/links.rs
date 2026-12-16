//! One node's links: for each kind of link it can have, a read of the
//! relation that holds them, filtered by the node's key, then at most
//! `limit` per kind of link, direction and kind of neighbour, latest first,
//! with how many there are in all.
use super::{Binder, REFERENCE_SCOPE, Read, STRONGEST};
use crate::shared::protocol::graph::{NodeKind, NodeRef};

/// The columns every branch gives, in order: relation, detail, outward,
/// neighbour kind, scope and key, the evidence's node, chat and message,
/// and a time to order by.
const ROW: &str = "relation,detail,outward,kind,scope,key,node,chat_id,message_id,at";

/// The chats one key reaches through `references`, each with its strongest
/// relation and first message, timed by the chat's start. The fence (OFFSET
/// 0) groups the key's rows before chats are joined, so the join meets a
/// handful of chats, never every reference.
fn chats_touching(filter: &str) -> String {
    format!(
        "SELECT 'references'::text,g.detail,false,'chat'::text,g.node,g.chat_id,g.node,g.chat_id,
                g.message_id,c.started_at
         FROM (SELECT r.node,r.source_id,r.chat_id,{STRONGEST} AS detail,min(r.message_id) AS message_id
               FROM references r WHERE {filter}
               GROUP BY r.node,r.source_id,r.chat_id OFFSET 0) g
         LEFT JOIN chats c ON (c.source_id,c.id)=(g.source_id,g.chat_id)"
    )
}

/// A chat's links: its project, what it referenced, the subjects of its
/// choices, its topics, its chapters and the memories citing it.
fn chat_links(focus: &NodeRef, key: &str, binder: &mut Binder) -> Vec<String> {
    let node = binder.text(&focus.scope);
    let chat = |alias: &str| format!("{alias}.node={node} AND {alias}.chat_id={key}");
    let (chat_r, chat_s, chat_p, chat_n) = (chat("r"), chat("s"), chat("p"), chat("n"));
    vec![
        format!(
            "SELECT 'in_project'::text,NULL::text,true,'project'::text,''::text,c.project_key,
                        c.node,c.id,NULL::text,c.started_at
                 FROM chats c WHERE c.node={node} AND c.id={key} AND c.project_key IS NOT NULL"
        ),
        format!(
            "SELECT 'references',{STRONGEST},true,r.kind,{REFERENCE_SCOPE},r.key,r.node,
                        r.chat_id,min(r.message_id),NULL::timestamptz
                 FROM references r WHERE {chat_r}
                 GROUP BY r.node,r.chat_id,r.kind,{REFERENCE_SCOPE},r.key"
        ),
        format!(
            "SELECT 'choice',min(f.value),true,'subject','',s.subject_id,s.node,s.chat_id,
                        min(f.message_id),min(s.added_at)
                 FROM subject_mentions s
                 LEFT JOIN annotation_facts f
                   ON (f.source_id,f.chat_id,f.subject)=(s.source_id,s.chat_id,s.variant)
                  AND f.facet='choice' AND f.latest
                 WHERE {chat_s} AND s.subject_id IS NOT NULL
                 GROUP BY s.node,s.chat_id,s.subject_id"
        ),
        format!(
            "SELECT 'in_topic',min(p.phrase),true,'topic','',p.topic_id,p.node,p.chat_id,
                        min(f.message_id),min(p.added_at)
                 FROM topic_phrases p
                 LEFT JOIN annotation_facts f
                   ON (f.source_id,f.chat_id,f.subject)=(p.source_id,p.chat_id,p.phrase)
                  AND f.facet='topic' AND f.latest
                 WHERE {chat_p} AND p.topic_id IS NOT NULL
                 GROUP BY p.node,p.chat_id,p.topic_id"
        ),
        format!(
            "SELECT 'chapter_of',NULL,false,'chapter',n.node,n.chapter,n.node,n.chat_id,
                        n.chapter,min(n.written_at)
                 FROM chapter_notes n WHERE {chat_n}
                 GROUP BY n.node,n.chat_id,n.chapter"
        ),
        format!(
            "SELECT 'cites',NULL,false,'memory',{node},e.record_id,{node},e.chat_id,
                        min(e.message_id),max(m.recorded_at)
                 FROM evidence e
                 LEFT JOIN memory_records m ON (m.source_id,m.id)=(e.source_id,e.record_id)
                 WHERE e.chat_id={key} AND e.source_id IN (SELECT id FROM sources WHERE node={node})
                 GROUP BY e.record_id,e.chat_id"
        ),
    ]
}

/// The branches for a focus of each kind.
fn branches(focus: &NodeRef, binder: &mut Binder) -> Vec<String> {
    let key = binder.text(&focus.key);
    match focus.kind {
        NodeKind::Chat => chat_links(focus, &key, binder),
        NodeKind::Project => vec![format!(
            "SELECT 'in_project'::text,NULL::text,false,'chat'::text,c.node,c.id,c.node,c.id,
                    NULL::text,c.started_at
             FROM chats c WHERE c.project_key={key}"
        )],
        NodeKind::Chapter => {
            let node = binder.text(&focus.scope);
            let chapter = format!("n.node={node} AND n.chapter={key}");
            vec![
                format!(
                    "SELECT 'chapter_of'::text,NULL::text,true,'chat'::text,n.node,n.chat_id,n.node,
                            n.chat_id,n.chapter,min(n.written_at)
                     FROM chapter_notes n WHERE {chapter}
                     GROUP BY n.node,n.chat_id,n.chapter"
                ),
                format!(
                    "SELECT 'choice',min(n.value),true,'subject','',s.subject_id,n.node,n.chat_id,
                            min(n.message_id),min(n.written_at)
                     FROM chapter_notes n
                     JOIN subject_mentions s
                       ON (s.source_id,s.chat_id,s.variant)=(n.source_id,n.chat_id,n.subject)
                     WHERE {chapter} AND n.kind='choice' AND s.subject_id IS NOT NULL
                     GROUP BY n.node,n.chat_id,s.subject_id"
                ),
            ]
        }
        NodeKind::Topic => vec![
            format!(
                "SELECT 'in_topic'::text,min(p.phrase),false,'chat'::text,p.node,p.chat_id,p.node,
                        p.chat_id,NULL::text,max(p.added_at)
                 FROM topic_phrases p WHERE p.topic_id={key}
                 GROUP BY p.node,p.chat_id"
            ),
            format!(
                "SELECT 'within',NULL,true,'topic','',t.parent_id,NULL,NULL,NULL,t.written_at
                 FROM topics t WHERE t.topic_id={key} AND t.parent_id IS NOT NULL"
            ),
            format!(
                "SELECT 'within',NULL,false,'topic','',t.topic_id,NULL,NULL,NULL,t.written_at
                 FROM topics t WHERE t.parent_id={key}"
            ),
        ],
        NodeKind::Subject => vec![
            format!(
                "SELECT 'choice'::text,min(f.value),false,'chat'::text,s.node,s.chat_id,s.node,
                        s.chat_id,min(f.message_id),max(s.added_at)
                 FROM subject_mentions s
                 LEFT JOIN annotation_facts f
                   ON (f.source_id,f.chat_id,f.subject)=(s.source_id,s.chat_id,s.variant)
                  AND f.facet='choice' AND f.latest
                 WHERE s.subject_id={key}
                 GROUP BY s.node,s.chat_id"
            ),
            format!(
                "SELECT 'choice',min(n.value),false,'chapter',n.node,n.chapter,n.node,n.chat_id,
                        min(n.message_id),min(n.written_at)
                 FROM subject_mentions s
                 JOIN chapter_notes n
                   ON (n.source_id,n.chat_id,n.subject)=(s.source_id,s.chat_id,s.variant)
                  AND n.kind='choice'
                 WHERE s.subject_id={key}
                 GROUP BY n.node,n.chat_id,n.chapter"
            ),
        ],
        NodeKind::PullRequest | NodeKind::Issue | NodeKind::Commit | NodeKind::File => {
            let kind = binder.text(focus.kind.as_str());
            let mut filter = format!("r.kind={kind} AND r.key={key}");
            if matches!(focus.kind, NodeKind::Commit | NodeKind::File) {
                let repository = binder.text(&focus.scope);
                filter = format!("{filter} AND coalesce(r.repository,'')={repository}");
            }
            vec![chats_touching(&filter)]
        }
        NodeKind::Memory => {
            let node = binder.text(&focus.scope);
            let held = format!("l.source_id IN (SELECT id FROM sources WHERE node={node})");
            vec![
                format!(
                    "SELECT 'cites'::text,NULL::text,true,'chat'::text,{node},e.chat_id,{node},
                            e.chat_id,min(e.message_id),NULL::timestamptz
                     FROM evidence e
                     WHERE e.record_id={key} AND e.source_id IN (SELECT id FROM sources WHERE node={node})
                     GROUP BY e.chat_id"
                ),
                format!(
                    "SELECT l.relation,NULL,true,'memory',{node},l.target_id,NULL,NULL,NULL,l.linked_at
                     FROM memory_links l WHERE l.record_id={key} AND {held}"
                ),
                format!(
                    "SELECT l.relation,NULL,false,'memory',{node},l.record_id,NULL,NULL,NULL,l.linked_at
                     FROM memory_links l WHERE l.target_id={key} AND {held}"
                ),
            ]
        }
    }
}

/// One node's links, at most `limit` per kind of link, direction and kind
/// of neighbour, latest first, each row with `rank` and the group's `total`.
pub fn links(focus: &NodeRef, limit: u32) -> Read {
    let mut binder = Binder::default();
    let union = branches(focus, &mut binder).join("\n UNION ALL\n");
    let limit = binder.integer(i64::from(limit));
    binder.read(format!(
        "WITH linked({ROW}) AS ({union}),
         ranked AS (
            SELECT l.*,
                   row_number() OVER (PARTITION BY relation,kind,outward
                                      ORDER BY at DESC NULLS LAST,scope,key) AS rank,
                   count(*) OVER (PARTITION BY relation,kind,outward) AS total
            FROM linked l)
         SELECT {ROW},total FROM ranked WHERE rank <= {limit}
         ORDER BY relation,kind,outward,rank"
    ))
}
