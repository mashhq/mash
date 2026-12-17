//! What each lookup is, as the model reads it: a plain description with a
//! few plain arguments.
use super::super::{Definition, Tool};
use serde_json::{Value, json};

/// Every lookup's name, in the order the model is offered them: the list the
/// service's gateway holds every request to.
pub(in crate::assistant) const NAMES: [&str; 13] = mash_app::shared::protocol::assistant::LOOKUPS;

/// One lookup the model may ask for.
fn tool(name: &str, description: &str, properties: &Value, required: &[&str]) -> Tool {
    Tool {
        r#type: "function",
        function: Definition {
            name: name.to_owned(),
            description: description.to_owned(),
            parameters: json!({
                "type": "object",
                "properties": properties,
                "required": required,
            }),
        },
    }
}

/// Everything the model may ask for.
pub(in crate::assistant) fn tools() -> Vec<Tool> {
    let day = "A day as YYYY-MM-DD on the reader's clock.";
    [
        tool(
            "search",
            "Search what was said in the reader's past chats. By default it searches by meaning. Each result gives the chat_id and title and the matching messages with their message_id, who wrote them and when.",
            &json!({
                "query": {"type": "string", "description": "The reader's own words, a question, or an identifier."},
                "exact": {"type": "boolean", "description": "True to match the words themselves instead of the meaning: every word must appear in one message. Put a phrase in double quotes to match it as written. Use it for names, numbers, identifiers and remembered phrases."},
                "by": {"type": "string", "enum": ["reader", "agent"], "description": "Only messages written by the reader, or only by their coding agent. Use reader for what they said, asked or decided."},
                "in_chat": {"type": "string", "description": "A chat_id, to search inside that chat only."},
                "from": {"type": "string", "description": format!("Only messages from this day on. {day}")},
                "to": {"type": "string", "description": format!("Only messages up to and including this day. {day}")},
                "more": {"type": "integer", "description": "The number a previous search gave for its next results."}
            }),
            &["query"],
        ),
        tool(
            "chats",
            "List chats with chat_id, title, agent, project, when each started and when it was last active. Newest activity first. A chat that ran over several days is listed by its last activity; use activity to see what happened on a given day.",
            &json!({
                "from": {"type": "string", "description": format!("Only chats active on or after this day. {day}")},
                "to": {"type": "string", "description": format!("Only chats last active on or before this day. {day}")},
                "oldest_first": {"type": "boolean", "description": "True to list by when chats started, oldest first."},
                "title_contains": {"type": "string", "description": "Only chats whose title contains this text."},
                "agent": {"type": "string", "enum": ["claude-code", "codex", "opencode", "copilot", "cursor", "antigravity"]},
                "more": {"type": "integer", "description": "The number a previous listing gave for its next chats."}
            }),
            &[],
        ),
        tool(
            "activity",
            "What the reader worked on in a period: every chat with messages in it, how many messages each had then, and totals by agent and project. Use it first for any question about a day, week or month, and for counting.",
            &json!({
                "from": {"type": "string", "description": format!("The first day. {day}")},
                "to": {"type": "string", "description": format!("The last day, included; leave out for the one day. {day}")}
            }),
            &["from"],
        ),
        tool(
            "read_chat",
            "Read one chat's dialogue in order: what the reader and the agent said, with tool activity left out. It says how long the chat is and where to read on. A long chat does not fit in one read.",
            &json!({
                "chat_id": {"type": "string"},
                "node": {"type": "string", "description": "The machine the chat is on, when it is not this one."},
                "offset": {"type": "integer", "description": "The position to start from; 0 is the beginning."},
                "from_end": {"type": "boolean", "description": "True to read the end of the chat: how it ended, the latest messages."},
                "on": {"type": "string", "description": format!("Start at the first message of this day. {day}")},
                "outline": {"type": "boolean", "description": "True to see only what the reader wrote, shortened, across thousands of messages. Use it first on a long chat to find the parts worth reading."}
            }),
            &["chat_id"],
        ),
        tool(
            "read_message",
            "Read one message in full with the dialogue around it, by a message_id from search.",
            &json!({
                "message_id": {"type": "string"},
                "context": {"type": "integer", "description": "Messages on each side, up to 10."}
            }),
            &["message_id"],
        ),
        tool(
            "status",
            "How Mash itself is doing on this machine: whether search is ready, how much is indexed and how recent the newest indexed chat is, whether background indexing runs, which agents are connected, and when the reader's other machines last synced. Use it when the reader asks whether Mash is working, or why a chat or something recent cannot be found.",
            &json!({}),
            &[],
        ),
        tool(
            "docs",
            "Read Mash's own guides: how to install and set it up, search, indexing, agents and the plugin, memory records, the dashboard, sharing across machines, configuration, upgrades and backups, privacy, troubleshooting and the commands. Use it for any question about how Mash works or how to do something with it.",
            &json!({
                "about": {"type": "string", "description": "A few words for what to read about, such as \"install qdrant\" or \"export a chat\". Leave it out to see what the guides cover."},
                "page": {"type": "string", "description": "Read one guide from its start: quick-start, installation, search, indexing, agents, plugin, records, mcp, dashboard, services, shared-index, synchronization, configuration, upgrades, privacy, troubleshooting or cli. Privacy covers credentials and private text; upgrades covers backups, export and import."},
            }),
            &[],
        ),
        tool(
            "memories",
            "List the decisions, preferences and notes saved from the reader's chats, newest first. Each has a short id such as m3, its kind, date, the project it applies to and the chat it came from.",
            &json!({
                "kind": {"type": "string", "enum": ["decision", "preference", "note"]},
                "about": {"type": "string", "description": "One or two words the memory or its project must contain, such as a project name."},
                "chat_id": {"type": "string", "description": "Only memories saved from this chat."},
                "more": {"type": "integer", "description": "The number a previous listing gave for its next memories."}
            }),
            &[],
        ),
    ]
    .into_iter()
    .chain(derived(day))
    .collect()
}

/// The lookups over what Mash derived and stored: notes, time, coverage.
fn derived(day: &str) -> Vec<Tool> {
    vec![
        tool(
            "notes",
            "Notes a model already wrote of the reader's chats, each citing a message: goals, outcomes, friction (where the work got stuck), the reader's choices (kind design, technology or process) and topics. Read these first for questions about habits, tendencies, where work got stuck or what the reader chose; they cover only annotated chats, and the answer says how many.",
            &json!({
                "kind": {"type": "string", "enum": ["goal", "outcome", "friction", "choice", "topic"]},
                "choice_kind": {"type": "string", "enum": ["design", "technology", "process"], "description": "For choices, which kind."},
                "about": {"type": "string", "description": "A few words a note must contain one of, separated by spaces."},
                "from": {"type": "string", "description": format!("Only chats active from this day. {day}")},
                "to": {"type": "string", "description": format!("Only chats active up to and including this day. {day}")}
            }),
            &["kind"],
        ),
        tool(
            "chapter_notes",
            "The notes of chats' chapters: a few summary sentences, friction and choices per chapter, in the order each chat went, each citing a message.",
            &json!({
                "about": {"type": "string", "description": "A few words a note must contain one of, separated by spaces."},
                "chat_id": {"type": "string", "description": "Only this chat's chapters."},
                "from": {"type": "string", "description": format!("Only chats active from this day. {day}")},
                "to": {"type": "string", "description": format!("Only chats active up to and including this day. {day}")}
            }),
            &[],
        ),
        tool(
            "time",
            "Measured time in a period: sessions and active minutes by agent, project or day, or the time tool calls ran by program (such as cargo or pytest). Numbers come from stored sessions and tool calls; time running a program stands in for time spent on what it does.",
            &json!({
                "from": {"type": "string", "description": format!("The first day. {day}")},
                "to": {"type": "string", "description": format!("The last day, included; leave out for the one day. {day}")},
                "by": {"type": "string", "enum": ["agent", "project", "day", "program"]}
            }),
            &["from", "by"],
        ),
        tool(
            "coverage",
            "How many of a period's chats have notes (annotations, chapter notes and topics) and how many have none or old ones. Use it to say what notes leave out.",
            &json!({
                "from": {"type": "string", "description": format!("The first day. {day}")},
                "to": {"type": "string", "description": format!("The last day, included. {day}")}
            }),
            &[],
        ),
        tool(
            "ask",
            "Ask Mash's question ladder a question about the reader's habits, tendencies, where work got stuck or how time went, when the other lookups would take many steps. Mash plans it, counts and reads stored notes, and answers with how each piece was made, what the notes cover and what it cost. It never reads chats themselves from here: when that is needed it says what it would cost, and the reader can add the question to a report to approve it.",
            &json!({
                "question": {"type": "string", "description": "The reader's question, in their words."},
                "from": {"type": "string", "description": format!("The first day it is about. Omit from and to for all history, including questions about whether something ever happened. {day}")},
                "to": {"type": "string", "description": format!("The last day, included. Omit from and to for all history. {day}")}
            }),
            &["question"],
        ),
    ]
}
