//! Where one session's history is, found as indexing finds it.
//!
//! A memory save may cite the agent's own session by its ID before that
//! session is in history. Indexing every configured history to publish it
//! can take minutes (after an upgrade that changes how history is read,
//! every source is read again), so the save indexes only the sources that
//! hold the session: its own transcript file, or, from the store that keeps
//! it beside the agent's other sessions, that session alone.
use super::HistorySource;
use crate::{ingestion::Selection, provider::Provider};
use std::{collections::BTreeSet, ffi::OsStr, path::Path};

/// How much of each agent's history an indexing pass reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    /// Everything in the configured range, or more.
    #[default]
    Everything,
    /// A more recent range than the configured one (`--since-days`).
    Recent,
    /// Only these sessions, whether stored as transcripts or in a shared store.
    Sessions(BTreeSet<String>),
}

impl Reach {
    /// What the scan tells the service it reads.
    #[must_use]
    pub const fn selection(&self) -> Selection {
        match self {
            Self::Everything => Selection::Everything,
            Self::Recent => Selection::Recent,
            Self::Sessions(_) => Selection::Sessions,
        }
    }

    /// Whether the pass reads a discovered transcript or store session.
    #[must_use]
    pub fn reads(&self, provider: Provider, source: &HistorySource) -> bool {
        match self {
            Self::Sessions(sessions) => {
                session_id(provider, source).is_some_and(|id| sessions.contains(id))
            }
            Self::Everything | Self::Recent => true,
        }
    }
}

/// The length of the time a Codex rollout's name gives before the session.
const ROLLOUT_TIME: &str = "2026-12-15T10-00-00-";

/// A session inside a shared store carries its ID. A transcript file is
/// named after its session in the agent's own format.
fn session_id(provider: Provider, source: &HistorySource) -> Option<&str> {
    if let Some(own) = &source.identity.session {
        return Some(own);
    }
    let path = &source.identity.path;
    let stem = path.file_stem().and_then(OsStr::to_str);
    match provider {
        // `projects/<project>/<session>.jsonl`
        Provider::ClaudeCode => stem,
        // `sessions/YYYY/MM/DD/rollout-YYYY-MM-DDThh-mm-ss-<session>.jsonl`
        Provider::Codex => stem
            .and_then(|stem| stem.strip_prefix("rollout-"))
            .and_then(|rest| rest.split_at_checked(ROLLOUT_TIME.len()))
            .and_then(|(time, id)| time.ends_with('-').then_some(id)),
        // `session-state/<session>/events.jsonl`
        Provider::Copilot => path
            .parent()
            .and_then(Path::file_name)
            .and_then(OsStr::to_str),
        Provider::Opencode
        | Provider::Cursor
        | Provider::Grok
        | Provider::Antigravity
        | Provider::Custom => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn session_paths(provider: Provider, roots: &[PathBuf], session: &str) -> Vec<PathBuf> {
        let reach = Reach::Sessions([session.to_owned()].into());
        let mut paths = Vec::new();
        for root in roots {
            for entry in walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(Result::ok)
            {
                if entry.file_type().is_file() {
                    let source = crate::HistorySource::file(entry.path());
                    if reach.reads(provider, &source) {
                        paths.push(source.identity.path);
                    }
                }
            }
        }
        paths
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}\n").unwrap();
    }

    #[test]
    fn a_session_is_found_by_the_name_its_agent_gives_its_transcript() {
        let root = tempfile::tempdir().unwrap();
        let claude = root.path().join("claude");
        let own = claude.join("-home-me-project/0b7c-session.jsonl");
        touch(&own);
        touch(&claude.join("-home-me-project/other.jsonl"));
        touch(&claude.join("-home-me-project/0b7c-session/subagents/agent-1.jsonl"));
        let missing = root.path().join("missing");
        assert_eq!(
            session_paths(
                Provider::ClaudeCode,
                &[claude.clone(), missing],
                "0b7c-session"
            ),
            vec![own]
        );
        assert_eq!(
            session_paths(Provider::ClaudeCode, &[claude], "0b7c"),
            Vec::<PathBuf>::new()
        );

        let codex = root.path().join("codex");
        let rollout = codex.join("2026/12/15/rollout-2026-12-15T10-00-00-019b-thread.jsonl");
        touch(&rollout);
        touch(&codex.join("2026/12/15/rollout-2026-12-15T10-00-00-another.jsonl"));
        assert_eq!(
            session_paths(Provider::Codex, std::slice::from_ref(&codex), "019b-thread"),
            vec![rollout]
        );
        assert_eq!(
            session_paths(Provider::Codex, &[codex], "thread"),
            Vec::<PathBuf>::new(),
            "only a whole session ID after the time names the rollout"
        );

        let copilot = root.path().join("copilot");
        let events = copilot.join("5f1e/events.jsonl");
        touch(&events);
        touch(&copilot.join("6a2b/events.jsonl"));
        assert_eq!(
            session_paths(Provider::Copilot, &[copilot], "5f1e"),
            vec![events]
        );
    }

    #[test]
    fn a_session_in_a_shared_store_is_found_by_its_own_id() {
        let source = |session: Option<&str>| HistorySource {
            identity: super::super::SourceIdentity {
                path: PathBuf::from("/home/me/.local/share/opencode/opencode.db"),
                session: session.map(str::to_owned),
            },
            ..HistorySource::file("/unused")
        };
        let reach = Reach::Sessions(["ses_1".to_owned()].into());
        assert!(reach.reads(Provider::Opencode, &source(Some("ses_1"))));
        assert!(!reach.reads(Provider::Opencode, &source(Some("ses_2"))));
        assert!(!reach.reads(Provider::Opencode, &source(None)));
        assert!(!reach.reads(Provider::Codex, &source(Some("thread"))));
    }
}
