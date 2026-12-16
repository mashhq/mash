//! History an upgrade asks to be read again. A release that changes how Mash
//! reads an agent's history leaves every source of that agent read by the
//! earlier rules unverified until `mash index` reads it again, and search is
//! not ready until then. This says which machines, how many sources of which
//! agents remain and what to run.
use serde::Serialize;

/// One machine whose history an earlier release read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Reread {
    pub node_id: String,
    /// Sources read by an earlier release.
    pub sources: u64,
    /// Every source the machine has contributed.
    pub total: u64,
    /// The sources read by an earlier release, by agent; empty when the
    /// service does not say.
    pub agents: std::collections::BTreeMap<crate::provider::Provider, u64>,
    /// Whether it is this computer's history; another machine's is read
    /// again on that machine.
    pub here: bool,
    /// What to run, on that machine.
    pub command: String,
    /// The same in a sentence a person reads.
    pub summary: String,
}

/// What to run so this computer reads again what an earlier release read.
/// Plain `mash index` reads again every source it last read with an earlier
/// release, whatever its age. It does not know of sources it never read
/// itself (an imported history), so when the service holds more of them than
/// this computer remembers and indexing is limited to recent history, only
/// `--all-history` reaches the older ones.
fn command(limited: bool, sources: u64, remembered: u64) -> &'static str {
    if limited && sources > remembered {
        "mash index --all-history"
    } else {
        "mash index"
    }
}

/// Every machine with sources an earlier release read, this computer (`here`)
/// first. `limited` says this computer indexes only recent history.
pub(in crate::core) fn advice(
    here: Option<&str>,
    limited: bool,
    history: &crate::shared::Freshness,
    uploads: Option<&mash_protocol::delivery::Status>,
) -> Vec<Reread> {
    let mut advice: Vec<Reread> = history
        .nodes
        .iter()
        .filter_map(|node| {
            let reread = node.reread.as_ref()?;
            let agents = agents(reread);
            let here = here == Some(node.node_id.as_str());
            let command = if here {
                let remembered = uploads.map_or(0, |uploads| uploads.reread_sources);
                command(limited, reread.sources, remembered)
            } else {
                "mash index"
            };
            let summary = if here {
                format!(
                    "{} of {} sources on this computer{agents} were read by an earlier release of Mash, so search is not ready until they are read again. Run `{command}`; it reads the most recently changed first.",
                    reread.sources, reread.total
                )
            } else {
                format!(
                    "{} of {} sources on {}{agents} were read by an earlier release of Mash. Upgrade Mash on that computer and run `{command}` there.",
                    reread.sources, reread.total, node.node_id
                )
            };
            Some(Reread {
                node_id: node.node_id.clone(),
                sources: reread.sources,
                total: reread.total,
                agents: reread.agents.clone(),
                here,
                command: command.to_owned(),
                summary,
            })
        })
        .collect();
    advice.sort_by_key(|reread| !reread.here);
    advice
}

/// Which agents' sources remain, for the sentence: ` (claude-code 312,
/// codex 4)`, or nothing when the service does not say.
fn agents(reread: &crate::shared::Reread) -> String {
    if reread.agents.is_empty() {
        return String::new();
    }
    let named: Vec<String> = reread
        .agents
        .iter()
        .map(|(agent, sources)| format!("{agent} {sources}"))
        .collect();
    format!(" ({})", named.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::{Freshness, NodeFreshness, Reread as Count};

    fn node(id: &str, reread: Option<&Count>) -> NodeFreshness {
        serde_json::from_value(serde_json::json!({
            "node_id": id,
            "instance": "instance",
            "revision": 1,
            "last_synced_at": null,
            "last_updated_at": null,
            "chats": 1,
            "messages": 1,
            "reread": reread,
        }))
        .unwrap()
    }

    fn history(nodes: Vec<NodeFreshness>) -> Freshness {
        serde_json::from_value(serde_json::json!({
            "group_id": "group",
            "nodes": serde_json::to_value(nodes).unwrap(),
        }))
        .unwrap()
    }

    fn uploads(reread_sources: u64) -> mash_protocol::delivery::Status {
        mash_protocol::delivery::Status {
            pending_commands: 0,
            pending_sources: 0,
            acknowledged: 1,
            history_revision: 1,
            reread_sources,
        }
    }

    #[test]
    fn reread_names_each_machine_its_sources_and_the_command() {
        let count = Count {
            sources: 3,
            total: 10,
            agents: [(crate::provider::Provider::ClaudeCode, 3)].into(),
        };
        let history = history(vec![
            node("other", Some(&count)),
            node("here", Some(&count)),
            node("current", None),
        ]);
        let advice = advice(Some("here"), true, &history, Some(&uploads(3)));
        assert_eq!(
            advice.len(),
            2,
            "a machine read by this release needs nothing"
        );
        assert!(advice[0].here, "this computer comes first");
        assert_eq!(advice[0].command, "mash index");
        assert!(
            advice[0]
                .summary
                .contains("3 of 10 sources on this computer (claude-code 3)")
        );
        assert!(advice[0].summary.contains("Run `mash index`"));
        assert!(!advice[1].here);
        assert!(advice[1].summary.contains("on other (claude-code 3)"));
        assert!(advice[1].summary.contains("run `mash index` there"));
    }

    #[test]
    fn imported_history_outside_the_indexing_range_needs_all_history() {
        let history = history(vec![node(
            "here",
            Some(&Count {
                sources: 204,
                total: 1519,
                agents: std::collections::BTreeMap::new(),
            }),
        )]);
        // Imported: this computer never read those sources itself.
        let limited = advice(Some("here"), true, &history, Some(&uploads(0)));
        assert_eq!(limited[0].command, "mash index --all-history");
        // A service that does not name the agents leaves them out.
        assert!(
            limited[0]
                .summary
                .starts_with("204 of 1519 sources on this computer were")
        );
        assert!(limited[0].summary.contains("`mash index --all-history`"));
        let unlimited = advice(Some("here"), false, &history, Some(&uploads(0)));
        assert_eq!(unlimited[0].command, "mash index");
        let queue_unreadable = advice(Some("here"), true, &history, None);
        assert_eq!(queue_unreadable[0].command, "mash index --all-history");
    }
}
