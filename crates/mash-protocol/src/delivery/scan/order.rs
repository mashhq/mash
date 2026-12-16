//! Which of an agent's sources a pass reads first, and how many it parses at
//! once.
//!
//! A pass reads the most recently changed sources first, so after an upgrade
//! that reads an agent's history again the chats in use are right within
//! minutes, however long the rest takes. It parses up to
//! `[index] parallel_reads` sources at once; each is queued in that same
//! order by the pass alone, so the upload queue keeps one writer and its
//! sequence.
use mash_ingest::HistorySource;

/// `sources`, the most recently changed first, each once: no two parses of
/// one source, and so of its parse cache, run at once. One whose stamp
/// cannot be read goes last, where its read reports why.
pub(super) fn recent_first(sources: Vec<HistorySource>) -> Vec<HistorySource> {
    let mut seen = std::collections::HashSet::new();
    let mut stamped: Vec<(Option<i64>, HistorySource)> = sources
        .into_iter()
        .filter(|history| seen.insert(history.identity.key()))
        .map(|history| {
            let changed = history
                .stamp()
                .ok()
                .map(|stamp| stamp.activity_ns.unwrap_or(stamp.modified_ns));
            (changed, history)
        })
        .collect();
    // Stable: sources changed at the same moment keep discovery's order.
    stamped.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    stamped.into_iter().map(|(_, history)| history).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_are_read_most_recently_changed_first_and_unreadable_last() {
        let root = tempfile::tempdir().unwrap();
        let base =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let mut sources = Vec::new();
        for (name, age) in [("old", 300), ("newest", 0), ("middle", 100)] {
            let path = root.path().join(name);
            std::fs::write(&path, name).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(base - std::time::Duration::from_secs(age))
                .unwrap();
            sources.push(HistorySource::file(path));
        }
        sources.insert(0, HistorySource::file(root.path().join("missing")));
        let names: Vec<String> = recent_first(sources)
            .iter()
            .map(|history| {
                history
                    .identity
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["newest", "middle", "old", "missing"]);
    }
}
