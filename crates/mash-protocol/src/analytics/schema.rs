use super::{Column, Schema, Table};

#[expect(
    clippy::too_many_lines,
    reason = "the flat table catalogue keeps each view's meaning beside its columns"
)]
pub fn schema() -> Schema {
    let descriptions = [
        (
            "references",
            "Exact identifiers derived from a chat's dialogue and allowlisted tool arguments/results. kind is pull_request, issue, commit or file; relation is made, edited, read or mentioned. repository is the normalized repository address or recorded main folder. GitHub keys are github.com/owner/repo#number; files are repository-relative paths; commits are hex SHAs (possibly abbreviated). Join messages by source_id and message_id. Tool output text is never searched. Ambiguous bare numbers and shell file reads are skipped.",
            "source_id,chat_id,message_id,kind,repository,key,relation,node",
        ),
        (
            "annotations",
            "Annotations a model wrote of chats when the person asked, one row per chat, annotator, version (annotator_version with model) and chat content (input_digest is the chat's fingerprint when its dialogue was read). state is current while the chat keeps that content, stale after it changed, failed when the reply failed Mash's checks or the request failed (reason says why), or excluded for a subagent chat or one with no dialogue from the person; latest marks the chat's row that counts and coverage should read: the person's correction of the chat's current content (source person) if there is one, else the row most recently written for the chat by its annotator. source is model, or person for the person's correction: a changed goal or outcome, a friction moment or choice removed, or the whole annotation marked wrong (state excluded, reason saying so). A chat in scope with no row is missing. goal is the chat's goal category (build_feature, fix_bug, refactor, investigate, review, test, document, deploy_release, configure_tooling, research, plan_design, analyze_data, other), outcome done, partly, abandoned, blocked or unclear; friction_count and choice_count count its friction and choice facts. A derived cache: never exported, deleted when the chat is forgotten.",
            "source_id,chat_id,annotator,annotator_version,model,input_digest,state,latest,source,reason,run_id,written_at,goal,outcome,friction_count,choice_count,input_tokens,output_tokens,node",
        ),
        (
            "annotation_facts",
            "One row per claim of an annotation, each citing a message: join messages on (source_id, message_id); quote is the cited message's words that show the claim. facet is goal, outcome, friction, choice or topic. value is the goal category or outcome, or for a choice its kind: design (how something looks, reads or behaves for its users), technology (a language, library, tool, service or platform) or process (how the work is done: release steps, checks, conventions); subject names what a choice is about. statement is one sentence a model wrote. state and latest are the annotation's: read latest current rows for answers, such as choices grouped by kind and subject for the person's tendencies, and cite their messages. source is the annotation's: person when the person corrected it. Annotations of annotator_version 2 and later are written over chapter notes: friction and choices are items of a chapter's note citing messages directly; goal, outcome and topic (a 2 to 6 word noun phrase naming what the chat was about, in subject, for grouping chats by topic) cite chapter note items (summary sentences in version 2, any item from version 3), listed in sources, separated by spaces, as '<chapter's first message>#<ordinal>' (chapter_notes.item), and message_id and quote are those of the first such item: for an outcome from version 3, the message that shows the result. Version 1 annotations, written from excerpts, are superseded but kept.",
            "source_id,chat_id,annotator,annotator_version,model,state,latest,written_at,ordinal,facet,value,subject,statement,message_id,quote,source,sources,node",
        ),
        (
            "chat_summaries",
            "The summary an annotator (annotator_version 2 or later) wrote of a chat over its chapter notes, one row per sentence in order (ordinal): statement, and sources, the chapter_notes items it rests on (item ids separated by spaces), through which it cites messages. Kept while the chat's chapters stand; deleted when the chat is forgotten.",
            "source_id,chat_id,written_at,ordinal,statement,sources,node",
        ),
        (
            "chapter_notes",
            "The notes an annotator (annotator_version 2 or later) wrote of chats' chapters, one row per item: chapter is the chapter's first message, with last_ordinal and messages the boundaries it was written for (a chapter whose boundaries moved, as a growing chat's last does, is noted again); status ok or failed (reason). item is '<chapter>#<ordinal>', how annotation_facts.sources name it. kind is sentence (of the chapter's summary), friction, or choice (value its kind, subject what it is about); message_id is the cited message (join messages on (source_id, message_id)), cited_by who wrote it (person, prompt or agent) and quote its words. A derived cache: never exported, deleted when the chat is forgotten.",
            "source_id,chat_id,chapter,last_ordinal,messages,annotator_version,model,status,reason,written_at,ordinal,item,kind,value,subject,statement,message_id,cited_by,quote,node",
        ),
        (
            "topics",
            "Topics grouped from the topic phrases of chats' latest annotations (annotation_facts with facet topic), one row per topic with a selected chat under it. level 0 is a base topic, a group of similar phrases; each level above groups the one below (parent_id names the topic one level up; top is true for a topic without one, so a history with few topics may have one level only). title and description were written by the annotation service from the topic's phrases (null while it is unnamed: it was never named, or a chat its naming was shown was forgotten). chats counts the selected chats with a phrase under the topic, phrases those phrases. Group chats by topic through chat_topics. A derived cache: never exported, rebuilt by annotation runs as phrases change; a topic keeps its topic_id across rebuilds while it keeps most of its phrases.",
            "topic_id,level,parent_id,title,description,top,chats,phrases,written_at",
        ),
        (
            "chat_topics",
            "One row per selected chat and topic it falls under, at every level: the base topics of its phrases and their ancestors. level, title, parent_id and top are the topic's (see topics); phrases counts the chat's phrases under it. Count distinct (source_id, chat_id) grouped by topic_id and title at one level (WHERE level = 1, or top) for chats by topic; join chats or other relations on (source_id, chat_id) to measure work by topic. Chats whose phrases are not yet placed are absent: read coverage field topic_hierarchy.",
            "source_id,chat_id,level,topic_id,title,parent_id,top,phrases,node",
        ),
        (
            "topic_phrases",
            "The topic phrases of selected chats' latest annotations, one row each, with the base topic it was placed in (topic_id, null until the next annotation run places it) and its cosine similarity to that topic's centre.",
            "source_id,chat_id,phrase,topic_id,similarity,added_at,node",
        ),
        (
            "subjects",
            "Subjects of the choices chats' latest annotations name (annotation_facts with facet choice, in subject), one row per subject with a selected chat naming it: spellings that name the same thing (\"pg\", \"Postgres\", \"PostgreSQL 19\") merged into one subject_id with a canonical name in subject (null while unnamed), written by the annotation service, and variants, its spellings separated by ' | '. chats and mentions count the selected chats naming it and how often. Count choices by subject through chat_subjects. A derived cache like topics: never exported; a subject keeps its subject_id while it keeps most of its spellings' mentions.",
            "subject_id,subject,description,chats,mentions,variants,written_at",
        ),
        (
            "chat_subjects",
            "One row per selected chat and subject its choices name: subject_id, the canonical subject, the chat's own spellings (variants) and mentions. Chats whose subjects are not yet merged are absent: read coverage field subjects.",
            "source_id,chat_id,subject_id,subject,variants,mentions,node",
        ),
        (
            "subject_mentions",
            "One row per choice subject of selected chats' latest annotations as spelled (variant), with the subject it was merged into (subject_id and subject, null until the next annotation run merges it) and its cosine similarity to that subject's centre.",
            "source_id,chat_id,variant,subject_id,subject,similarity,added_at,node",
        ),
        (
            "annotation_runs",
            "The annotation runs the person started from the dashboard or their agent started for them (requested_by person or agent), by the machine that asked: what each planned (chats_planned) and estimated, what it did (chats_done, chats_failed, chats_excluded, and chapters_planned and chapters_done of chapter notes) and the tokens the model service reported, with approximate costs in US dollars where the service lists its prices. state is running, finished, cancelled, stopped (a request failed or a limit was reached) or interrupted (the service stopped). service is the model service's host.",
            "source_id,id,annotator,annotator_version,model,service,requested_by,state,started_at,finished_at,chats_planned,chats_done,chats_failed,chats_excluded,estimated_input_tokens,estimated_output_tokens,estimated_cost_usd,input_tokens,output_tokens,cost_usd,chapters_planned,chapters_done,node",
        ),
        (
            "graph_edges",
            "The links Mash already stores between things, as the dashboard's graph explorer draws them, one row per pair and kind of link: a node is (kind, scope, key). kind is project (key project_key), chat (scope the machine node, key the chat id), chapter (scope the node, key its first message, chapter_notes.chapter), topic (key topic_id, any level), subject (key subject_id), pull_request or issue (key as in references), commit or file (scope the repository, key as in references) or memory (scope the node, key the record id). relation is in_project (chat to project), chapter_of (chapter to chat), choice (chat or chapter to the subject of a choice it made; detail the choice's kind), references (chat to a pull request, issue, commit or file; detail the strongest of made, edited, read, mentioned), in_topic (chat to the base topic of a topic phrase; detail the phrase), within (topic to its parent), cites (memory to a chat its current revision cites) or supersedes, supports, contradicts (memory to memory). source_id, chat_id and message_id are the evidence a link rests on, where it has one (join messages on (source_id, message_id)); at orders links (null for references: join chats on chat_id for when). A derived reading of the other views: the selection, the machines and forgetting apply as they do there. Expand one node with WHERE (from_kind, from_scope, from_key) = (...) or (to_kind, to_scope, to_key) = (...), one direction per query; join graph_nodes for labels. Whole-history counts read every link; for one node's links the explore_links tool is faster.",
            "relation,detail,from_kind,from_scope,from_key,to_kind,to_scope,to_key,source_id,chat_id,message_id,at,node",
        ),
        (
            "graph_nodes",
            "One row per node graph_edges can name, by (kind, scope, key) as there: label is what to show (a project's name, a chat's title, a chapter's first summary sentence, a topic's or subject's name, a reference's key, a memory's body), detail a line more (a chat's agent, a chapter's chat title, a topic's description, a subject's spellings, a commit's or file's repository, a memory's kind and state), level a topic's level, chats the selected chats under a project, topic, subject or reference, friction a chat's or chapter's friction moments, and at a time (when a chat started, a memory was saved). Labels are history: they may hold anything the chats did.",
            "kind,scope,key,label,detail,level,chats,friction,at",
        ),
        (
            "sources",
            "Machine revisions and ingestion coverage.",
            "id,node,revision,record_revision,schema_version,coverage",
        ),
        (
            "chats",
            "Conversations identified by source_id and id. project_key and project_name resolve the recorded address or folder through current aliases: group by key, display the name.",
            "source_id,id,agent,title,project,repository,started_at,updated_at,is_subagent,node,started,started_via,project_key,project_name",
        ),
        (
            "messages",
            "Canonical messages identified by source_id and id. context_parent is the native parent message ID: null means linear, empty means an explicit root. turn_id names a semantic turn; empty projections and injected instruction records deliberately have none. Follow context_parent (or the preceding ordinal for a linear message) to associate skipped activity with its ancestor turn.",
            "source_id,id,chat_id,turn_id,ordinal,role,content,dialogue_text,created_at,model_id,requested_model_id,dialogue_characters,has_dialogue,node,origin,content_fingerprint,context_parent",
        ),
        (
            "turns",
            "Conversation turns derived from canonical messages.",
            "source_id,id,chat_id,revision,boundary,closed,created_at,updated_at",
        ),
        (
            "tool_calls",
            "Tool invocations with measured durations and pairing evidence. program is what a shell call ran: the first word of its command once cd, env, export, source, set, NAME=value, timeout, sudo, nice, nohup, time and bash -c wrappers are taken away, as its last path segment; program_status is named, or unclassified when the command could not be read literally (a loop, a condition, an expansion), and null for tools other than a shell. exit_status is the exit code the result recorded, where it records one (Codex does; Claude Code does not). outcome is failed for a nonzero exit or explicit failure status, succeeded for a zero exit or explicit success status, cancelled for an explicit cancellation without an exit code, and null for ambiguous pairings or no recognized outcome. Failure wins when the status and exit code disagree. Only selected endpoints contribute.",
            "source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,status,duration_ms,started_at,completed_at,duration_source,duration_message_id,pairing_status,duration_status,program,program_status,exit_status,outcome",
        ),
        (
            "sessions",
            "Working sessions, stored when each chat is written: a run of the chat's dated messages with no gap longer than 30 minutes. A session belongs to the period its start falls in and is never clipped to it. session_number counts from 1 within the chat; id is its first message. active_ms runs from its first to its last message; busy_ms is the time within it when a tool call was running, overlaps merged. messages, turns and tool_calls count what it holds (a tool call by its calling message).",
            "source_id,chat_id,id,session_number,started_at,ended_at,active_ms,busy_ms,messages,turns,tool_calls,node",
        ),
        (
            "activity_spans",
            "A chat's busy time without overlaps, stored when the chat is written. kind tool: a tool call was running (a recorded start, else the calling message's time, plus a measured or derived duration); agent: from a prompt the person wrote to the agent's last message before the next one; person: from that last message to the next prompt. Overlaps of one kind within a chat are merged and items counts what each span merges; agent and person spans stop at a gap longer than 30 minutes. A span belongs to the period its start falls in. Spans of different chats may overlap; for wall-clock time across chats, merge them again (order by started_at and start a new island where started_at passes the running max(ended_at) of the rows before).",
            "source_id,chat_id,id,kind,started_at,ended_at,duration_ms,items,node",
        ),
        (
            "coverage",
            "Coverage of derived and annotated fields: one row per selected chat and field (sessions, activity_spans, programs, references, annotations, chapter_notes, topics, topic_hierarchy, subjects). For a derived field state is current when the service's current rule derived it, stale when an older rule did, missing when none has yet; version is the rule that derived it (0 for none) and current_version the service's. For annotations state comes from the chat's latest annotation (annotations.latest): current, stale (the chat changed since, or it was written by annotator version 1, from excerpts), failed or excluded, or missing when it has none; version is its annotator version and current_version 2. chapter_notes is current when the chat's chapter notes reach its last message, stale when it has grown past them, failed when a chapter's note failed, missing when it has none. topics is current when the latest annotation names topic phrases for the chat as it is, stale for content it no longer has, missing otherwise. topic_hierarchy is current when every topic phrase of the latest annotation is placed in a topic, stale while some wait for the next annotation run to place them, missing when it names none; current_version 1. subjects is the same for the subjects of its choices. Count states by field to say how much of a period an answer covers.",
            "source_id,chat_id,field,state,version,current_version,node",
        ),
        (
            "memories",
            "Current memory records with valid canonical evidence.",
            "source_id,id,kind,scope,revision,body,recorded_at,agent,machine,state,review",
        ),
        (
            "evidence",
            "Canonical passages supporting current memory revisions.",
            "source_id,record_id,revision,chat_id,message_id,quote",
        ),
        (
            "usage",
            "The usage log: each search, view or list of history the service answered, and each analytics request (operation analytics_measures, analytics_query or analytics_source, whose parameters name its measures or relations and window, never its text), by the machine that asked.",
            "source_id,id,occurred_at,operation,caller,client,client_version,mash_version,caller_session,query,parameters,outcome,error_kind,result_count,latency_ms,node,call_id",
        ),
        (
            "usage_client",
            "Final usage observations reported by the requesting machine. Join with usage by source_id and call_id to inspect a call's service reads alongside its client outcome. A call can cause several service reads. Diagnostics contains the client surface and optional ranking scores.",
            "source_id,call_id,occurred_at,operation,diagnostics,outcome,error_kind,result_count,latency_ms,node",
        ),
        (
            "usage_client_results",
            "Chat and memory references reported by the requesting machine, restricted to machines in the selection. Match usage_source_id and call_id to usage_client. A diagnostic rank's subject_index gives its position here.",
            "usage_source_id,call_id,position,source_id,node,chat_id,record_id",
        ),
        (
            "usage_results",
            "The chats, messages and memories each usage event named, in answer order; rank is null for one the request named.",
            "usage_source_id,usage_id,position,source_id,node,chat_id,message_id,record_id,rank,via",
        ),
        (
            "memory_records",
            "Every saved memory record at its current revision, including candidate, stale, superseded and withdrawn ones; forgotten records are absent. state is the kind's lifecycle state and review candidate or established. scope_kind is personal, repository, local_project or chat, and project the repository or path it names. project_key and project_name resolve it through current project aliases. ended_at is when a superseded or withdrawn record stopped applying. evidence_current is false when a cited message changed or was forgotten; memories holds only those where it is true. conflicted marks an active contradiction. chat_id is the chat whose message the first revision cites, agent that chat's agent, machine the machine that saved it. state and review are what the record's owner wrote; effective_state and effective_review are how it reads once the person's reviews of its current revision are applied (a kept candidate is established, a withdrawn record withdrawn), and review_action and reviewed_at the latest such review.",
            "source_id,id,kind,scope,revision,body,recorded_at,state,review,decided_by,scope_kind,project,rationale,effective_at,ended_at,first_saved_at,evidence_current,conflicted,chat_id,agent,machine,review_action,reviewed_at,effective_state,effective_review,project_key,project_name",
        ),
        (
            "memory_events",
            "One row per change to a live memory record: saved, revised, accepted, superseded, withdrawn, confirmed or linked. related_id names the record a supersession replaced or was replaced by, or a link's target. chat_id and agent are the chat whose message the change cites; linked rows have none, and links made before schema 28 have no occurred_at.",
            "source_id,record_id,occurred_at,event,revision,chat_id,agent,machine,related_id",
        ),
        (
            "memory_links",
            "Links between live memory records: record_id supersedes, supports or contradicts target_id. linked_at is null for support and contradiction links made before schema 28.",
            "source_id,record_id,target_id,relation,linked_at,machine",
        ),
        (
            "memory_reviews",
            "The person's reviews of live memory records, one row each: action is keep, withdraw, holds, both_hold or still_holds, made via the dashboard or an agent from reviewer_machine. applies is true while the reviewed revision is the record's current one, so the review still decides how it reads; related_id is the other record of a holds, both_hold or implied withdraw, and related_machine the machine that holds it, which for a pair that may conflict can be another.",
            "source_id,record_id,revision,action,reviewed_at,via,reviewer_machine,related_id,applies,machine,related_machine",
        ),
        (
            "memory_reads",
            "The read signal: one row each time a list, lookup or recall the service answered named a live memory record, taken from the usage log and kept only as long as it is. Join memory_records on (source_id, record_id) = (source_id, id); machine holds the record and node asked. tool is session_start or file_hint (Mash's plugin hook showed it unasked), recall, list_records, get_record or dashboard. asked is false for the hook's reads. opened is true when the same calling chat later looked the record up or viewed a message it cites. chat_id is the chat the read was made from and agent that chat's agent, else the calling program's name. There is no query text; join usage on (usage_source_id, usage_id) = (source_id, id) for the rest of the event. Reads of forgotten records and reads made from forgotten chats are absent.",
            "usage_source_id,usage_id,source_id,record_id,machine,read_at,tool,asked,opened,agent,chat_id,node",
        ),
        (
            "memory_misses",
            "Recalls that came back empty, one row each, from the usage log. tool and asked read as in memory_reads; queried is true when the recall carried words, which are not shown. scope_kind is personal, repository, local_project or chat, and project the repository or path the recall named. project_key and project_name resolve it through current project aliases.",
            "usage_source_id,usage_id,read_at,tool,asked,queried,scope_kind,project,agent,chat_id,node,project_key,project_name",
        ),
    ];
    Schema {
        format_version: 1,
        tables: descriptions
            .into_iter()
            .map(|(name, description, fields)| Table {
                name: name.into(),
                description: description.into(),
                columns: fields
                    .split(',')
                    .map(|field| Column {
                        name: field.into(),
                        kind: kind(name, field).into(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// The SQL type of `field` in table `table`.
fn kind(table: &str, field: &str) -> &'static str {
    match field {
        "started_at" | "completed_at" | "updated_at" | "created_at" | "recorded_at"
        | "effective_at" | "ended_at" | "first_saved_at" | "occurred_at" | "linked_at"
        | "read_at" | "written_at" | "added_at" | "at" => "TIMESTAMP WITH TIME ZONE",
        // A usage event's id is a number; every other id is text.
        "id" if table == "usage" => "BIGINT",
        "duration_ms" if table == "activity_spans" => "BIGINT",
        "exit_status" => "INTEGER",
        "revision"
        | "ordinal"
        | "schema_version"
        | "dialogue_characters"
        | "usage_id"
        | "position"
        | "rank"
        | "result_count"
        | "latency_ms"
        | "annotator_version"
        | "friction_count"
        | "choice_count"
        | "input_tokens"
        | "output_tokens"
        | "chats_planned"
        | "chats_done"
        | "chats_failed"
        | "chats_excluded"
        | "estimated_input_tokens"
        | "estimated_output_tokens"
        | "session_number"
        | "version"
        | "current_version"
        | "active_ms"
        | "busy_ms"
        | "messages"
        | "turns"
        | "tool_calls"
        | "items"
        | "level"
        | "chats"
        | "phrases"
        | "mentions"
        | "friction" => "BIGINT",
        "estimated_cost_usd" | "cost_usd" | "similarity" => "DOUBLE PRECISION",
        "duration_ms" => "NUMERIC",
        "closed" | "is_subagent" | "has_dialogue" | "evidence_current" | "conflicted" | "asked"
        | "opened" | "queried" | "latest" | "top" => "BOOLEAN",
        _ => "TEXT",
    }
}
