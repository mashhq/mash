//! The topic icon to draw beside a text that carries none: the nearest label
//! of the fixed list by the embedding model Mash already has installed.
//!
//! Only a reader that draws icons asks (the dashboard); agents' reads carry
//! the icon a record's saver chose and nothing else. The match is local and
//! deterministic: the same text and model give the same icon. Without an
//! installed model, or when it fails, a text gets none and the reader draws
//! its own plain default. Nothing is downloaded and nothing is stored: each
//! match is kept in a small in-process cache.
use super::Paths;
use crate::records::{Record, TopicIcon};
use crate::semantic::Models;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// Texts matched in one call; more get no icon.
const MAX_TEXTS: usize = 256;
/// Characters of a text the model reads.
const MAX_CHARACTERS: usize = 400;
/// Matches kept; the cache starts over when it is full.
const KEPT: usize = 8192;

/// One model at a time: a second caller waits instead of loading its own.
static WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static KEPT_MATCHES: Mutex<Option<Matches>> = Mutex::new(None);

/// The matches made with one models directory.
struct Matches {
    models: PathBuf,
    icons: HashMap<[u8; 32], TopicIcon>,
}

fn key(text: &str) -> [u8; 32] {
    *blake3::hash(text.as_bytes()).as_bytes()
}

fn read(text: &str) -> String {
    text.trim().chars().take(MAX_CHARACTERS).collect()
}

fn kept(models: &Path, text: &str) -> Option<TopicIcon> {
    let matches = KEPT_MATCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let matches = matches.as_ref().filter(|kept| kept.models == models)?;
    matches.icons.get(&key(text)).copied()
}

fn keep(models: &Path, found: &[(String, TopicIcon)]) {
    let mut matches = KEPT_MATCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = matches
        .take()
        .filter(|kept| kept.models == models && kept.icons.len() + found.len() <= KEPT);
    let mut kept = kept.unwrap_or_else(|| Matches {
        models: models.to_path_buf(),
        icons: HashMap::new(),
    });
    for (text, icon) in found {
        kept.icons.insert(key(text), *icon);
    }
    *matches = Some(kept);
}

/// The icon whose label vector is nearest `vector` by cosine; the earlier of
/// the list on a tie, so the answer never depends on order of evaluation.
fn nearest(labels: &[Vec<f32>], vector: &[f32]) -> Option<TopicIcon> {
    let cosine = |label: &Vec<f32>| {
        let dot: f32 = label.iter().zip(vector).map(|(a, b)| a * b).sum();
        let norms = label.iter().map(|a| a * a).sum::<f32>().sqrt()
            * vector.iter().map(|a| a * a).sum::<f32>().sqrt();
        if norms > 0.0 { dot / norms } else { f32::MIN }
    };
    let mut best: Option<(f32, TopicIcon)> = None;
    for (icon, label) in TopicIcon::ALL.iter().zip(labels) {
        let score = cosine(label);
        if best.is_none_or(|(held, _)| score > held) {
            best = Some((score, *icon));
        }
    }
    best.map(|(_, icon)| icon)
}

/// Embed the list's labels and `texts` and match each text; `None` when no
/// model is installed.
fn matched(models: &Path, texts: &[String]) -> Result<Option<Vec<TopicIcon>>, crate::AppError> {
    let Some(mut backend) =
        Models::new(models.to_path_buf()).load_search(crate::views::config::Ranking::Fusion)?
    else {
        return Ok(None);
    };
    let labels: Vec<String> = TopicIcon::ALL
        .iter()
        .map(|icon| icon.description())
        .collect();
    let labels = backend.embed(&labels)?;
    let vectors = backend.embed(texts)?;
    Ok(vectors
        .iter()
        .map(|vector| nearest(&labels, vector))
        .collect())
}

/// The nearest icon for each text, in order; none for an empty text, for
/// texts beyond the bound, and for all of them without a usable model.
pub async fn nearest_labels(paths: &Paths, texts: &[&str]) -> Vec<Option<TopicIcon>> {
    let models = paths
        .models_dir
        .clone()
        .unwrap_or_else(super::default_models_path);
    let texts: Vec<String> = texts.iter().map(|text| read(text)).collect();
    let _one = WORK.lock().await;
    let mut icons: Vec<Option<TopicIcon>> = texts.iter().map(|text| kept(&models, text)).collect();
    let mut missing: Vec<String> = Vec::new();
    for (text, icon) in texts.iter().zip(&icons) {
        if icon.is_none() && !text.is_empty() && !missing.contains(text) {
            missing.push(text.clone());
        }
    }
    missing.truncate(MAX_TEXTS);
    if missing.is_empty() {
        return icons;
    }
    let directory = models.clone();
    let work = crate::blocking(move || {
        let found = matched(&directory, &missing)?;
        Ok(found.map(|found| missing.into_iter().zip(found).collect::<Vec<_>>()))
    });
    match work.await {
        Ok(Some(found)) => {
            keep(&models, &found);
            for (text, icon) in texts.iter().zip(&mut icons) {
                if icon.is_none() {
                    *icon = found
                        .iter()
                        .find(|(matched, _)| matched == text)
                        .map(|(_, icon)| *icon);
                }
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::debug!(error_kind = ?error.error.kind, "topic icons were not matched");
        }
    }
    icons
}

/// Give each record the icon to draw: its saver's at the current revision,
/// else the nearest label to its statement.
pub async fn draw(paths: &Paths, records: &mut [&mut Record]) {
    let current = |record: &Record| {
        let revisions = &record.revisions;
        let current = revisions
            .iter()
            .find(|revision| revision.revision == record.current_revision);
        current.or_else(|| revisions.first()).map(|revision| {
            (
                revision.body.icon.filter(|icon| icon.known()),
                revision.body.statement.clone(),
            )
        })
    };
    let read: Vec<_> = records.iter().map(|record| current(record)).collect();
    let unchosen: Vec<&str> = read
        .iter()
        .flatten()
        .filter(|(chosen, _)| chosen.is_none())
        .map(|(_, statement)| statement.as_str())
        .collect();
    let mut matched = if unchosen.is_empty() {
        Vec::new()
    } else {
        nearest_labels(paths, &unchosen).await
    }
    .into_iter();
    for (record, read) in records.iter_mut().zip(&read) {
        record.icon = match read {
            Some((Some(chosen), _)) => Some(*chosen),
            Some((None, _)) => matched.next().flatten(),
            None => None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_label_wins_and_a_tie_goes_to_the_earlier() {
        let mut labels = vec![vec![0.0, 1.0]; TopicIcon::ALL.len()];
        labels[3] = vec![1.0, 0.1];
        labels[7] = vec![1.0, 0.1];
        assert_eq!(nearest(&labels, &[1.0, 0.0]), Some(TopicIcon::ALL[3]));
        assert_eq!(nearest(&labels, &[0.0, 2.0]), Some(TopicIcon::ALL[0]));
        assert_eq!(nearest(&[], &[1.0]), None);
    }

    #[test]
    fn matches_are_kept_for_their_models_directory_only() {
        let here = Path::new("/models/here-for-the-icon-cache-test");
        keep(here, &[("Deploy from main".to_owned(), TopicIcon::Rocket)]);
        assert_eq!(kept(here, "Deploy from main"), Some(TopicIcon::Rocket));
        assert_eq!(kept(here, "Something else"), None);
        assert_eq!(kept(Path::new("/models/other"), "Deploy from main"), None);
    }

    #[tokio::test]
    async fn without_a_model_a_text_gets_no_icon() {
        let empty = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: None,
            models_dir: Some(empty.path().to_path_buf()),
        };
        let icons = nearest_labels(&paths, &["Deploy from main", ""]).await;
        assert_eq!(icons, vec![None, None]);
    }

    /// What the installed model picks for a few statements, to judge the
    /// labels' wording by hand: `MASH_TEST_MODELS_DIR=~/.mash/models`.
    #[tokio::test]
    #[ignore = "needs installed models"]
    async fn the_installed_model_matches_plain_statements() {
        let Some(models) = std::env::var_os("MASH_TEST_MODELS_DIR") else {
            return;
        };
        let paths = Paths {
            config: None,
            models_dir: Some(models.into()),
        };
        let texts = [
            "Atlas deploys from main once the checks pass.",
            "Prefer PostgreSQL over SQLite for new services.",
            "Password reset links expire after thirty minutes.",
            "Use pnpm for every JavaScript package.",
            "Keep answers short when the question is short.",
            "Integration tests run against a disposable database in containers.",
            "The public API allows 100 requests a minute per key.",
            "Write commit messages in the imperative mood.",
            "Orchard never caches search results.",
            "Dark only: never propose light and dark modes.",
        ];
        let icons = nearest_labels(&paths, &texts).await;
        for (text, icon) in texts.iter().zip(&icons) {
            println!("{:<22} {text}", icon.map_or("-", TopicIcon::name));
        }
        assert!(icons.iter().all(Option::is_some));
        assert_eq!(icons, nearest_labels(&paths, &texts).await);
    }
}
