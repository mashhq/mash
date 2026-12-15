//! Where one session's history is, found as indexing finds it.
//!
//! A memory save may cite the agent's own session by its ID before that
//! session is in history. Indexing every configured history to publish it
//! can take minutes (after an upgrade that changes how history is read,
//! every source is read again), so the save indexes only the sources that
//! hold the session: its own transcript file, or, from the store that keeps
//! it beside the agent's other sessions, that session alone.
use super::{HistorySource, discover_history_files};
use crate::{AppError, ingestion::Selection, provider::Provider};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// How much of each agent's history an indexing pass reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    /// Everything in the configured range, or more.
    #[default]
    Everything,
    /// A more recent range than the configured one (`--since-days`).
    Recent,
    /// Only these sessions: the files `session_paths` names, and of a store
    /// that keeps several sessions, only these.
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

    /// Whether the pass reads `source`, discovered under its roots. A store
    /// shared by several sessions discovers each as a source of its own,
    /// carrying its ID; a transcript of one session was chosen by its path.
    #[must_use]
    pub fn reads(&self, source: &HistorySource) -> bool {
        match (self, &source.identity.session) {
            (Self::Sessions(sessions), Some(session)) => sessions.contains(session),
            _ => true,
        }
    }
}

/// The history files under `roots` that hold `session`, as paths indexing
/// discovers them at, so a scan of only these paths reads the same sources
/// under the same identities as a scan of every root. Roots that are missing
/// are skipped, as a scan that is not authoritative skips them.
pub fn session_paths(
    provider: Provider,
    roots: &[PathBuf],
    session: &str,
) -> Result<Vec<PathBuf>, AppError> {
    let discovered = discover_history_files(provider, roots, false)?;
    let mut paths: Vec<PathBuf> = discovered
        .sources
        .iter()
        .filter(|source| holds(provider, source, session))
        .map(|source| source.identity.path.clone())
        .collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// The length of the time a Codex rollout's name gives before the session.
const ROLLOUT_TIME: &str = "2026-12-15T10-00-00-";

/// Whether `source` is `session`'s: a session inside a shared store carries
/// its ID, and a transcript file is named after it as its agent names it.
fn holds(provider: Provider, source: &HistorySource, session: &str) -> bool {
    if let Some(own) = &source.identity.session {
        return own == session;
    }
    let path = &source.identity.path;
    let stem = path.file_stem().and_then(OsStr::to_str);
    match provider {
        // `projects/<project>/<session>.jsonl`
        Provider::ClaudeCode => stem == Some(session),
        // `sessions/YYYY/MM/DD/rollout-YYYY-MM-DDThh-mm-ss-<session>.jsonl`
        Provider::Codex => stem
            .and_then(|stem| stem.strip_prefix("rollout-"))
            .and_then(|rest| rest.split_at_checked(ROLLOUT_TIME.len()))
            .is_some_and(|(time, id)| time.ends_with('-') && id == session),
        // `session-state/<session>/events.jsonl`
        Provider::Copilot => {
            path.parent()
                .and_then(Path::file_name)
                .and_then(OsStr::to_str)
                == Some(session)
        }
        Provider::Opencode | Provider::Cursor | Provider::Antigravity | Provider::Custom => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
            )
            .unwrap(),
            vec![own]
        );
        assert_eq!(
            session_paths(Provider::ClaudeCode, &[claude], "0b7c").unwrap(),
            Vec::<PathBuf>::new()
        );

        let codex = root.path().join("codex");
        let rollout = codex.join("2026/12/15/rollout-2026-12-15T10-00-00-019b-thread.jsonl");
        touch(&rollout);
        touch(&codex.join("2026/12/15/rollout-2026-12-15T10-00-00-another.jsonl"));
        assert_eq!(
            session_paths(Provider::Codex, std::slice::from_ref(&codex), "019b-thread").unwrap(),
            vec![rollout]
        );
        assert_eq!(
            session_paths(Provider::Codex, &[codex], "thread").unwrap(),
            Vec::<PathBuf>::new(),
            "only a whole session ID after the time names the rollout"
        );

        let copilot = root.path().join("copilot");
        let events = copilot.join("5f1e/events.jsonl");
        touch(&events);
        touch(&copilot.join("6a2b/events.jsonl"));
        assert_eq!(
            session_paths(Provider::Copilot, &[copilot], "5f1e").unwrap(),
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
        assert!(holds(Provider::Opencode, &source(Some("ses_1")), "ses_1"));
        assert!(!holds(Provider::Opencode, &source(Some("ses_2")), "ses_1"));
        assert!(!holds(Provider::Opencode, &source(None), "opencode"));
        assert!(!holds(Provider::Codex, &source(Some("thread")), "opencode"));
    }
}
