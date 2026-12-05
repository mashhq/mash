use super::*;
use crate::{
    HistorySource, Parser, SOURCE_ATTEMPTS, parse_source_with_retries, parse_stable_source,
    source_stamp,
};

fn write_claude_session(path: &Path, session: &str, message: &str) {
    fs::write(path, format!("{{\"type\":\"user\",\"sessionId\":\"{session}\",\"uuid\":\"{session}-m1\",\"message\":{{\"role\":\"user\",\"content\":\"{message}\"}}}}\n")).unwrap();
}

fn parse_then_append(source: &HistorySource) -> Result<ParsedFile, AppError> {
    let path = &source.identity.path;
    let parsed = parse_claude(path)?;
    fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(b"\n"))
        .map_err(AppError::io)?;
    Ok(parsed)
}

#[test]
fn a_changed_discovered_stamp_is_rejected_before_parsing() {
    fn must_not_parse(_: &HistorySource) -> Result<ParsedFile, AppError> {
        panic!("changed source must be rejected before the parser runs")
    }
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("session.jsonl");
    write_claude_session(&source, "session", "initial");
    let mut stamp = source_stamp(&source).unwrap();
    write_claude_session(&source, "session", "changed after discovery");
    let error = parse_stable_source(
        &HistorySource::file(&source),
        &mut stamp,
        Parser::Custom(must_not_parse),
    )
    .err()
    .expect("discovery stamp is stale");
    assert!(error.error.message.contains("history changed"));
}

#[test]
fn stable_retry_refreshes_discovery_and_recovers_a_single_append() {
    fn append_once(source: &HistorySource) -> Result<ParsedFile, AppError> {
        let marker = source.identity.path.with_extension("appended");
        if !marker.exists() {
            fs::write(marker, b"done").map_err(AppError::io)?;
            return parse_then_append(source);
        }
        parse_claude(&source.identity.path)
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.jsonl");
    write_claude_session(&path, "session", "old content");
    let mut stamp = source_stamp(&path).unwrap();
    write_claude_session(&path, "session", "current content after discovery");
    let source = HistorySource::file(&path);
    let parsed =
        parse_source_with_retries(&source, &mut stamp, Parser::Custom(append_once)).unwrap();
    assert_eq!(
        parsed.chat.unwrap().messages.inline()[0].content,
        "current content after discovery"
    );
    stamp.verify(&source.identity).unwrap();
    assert_eq!(stamp, source.stamp().unwrap());
}

#[test]
fn unstable_source_retries_are_bounded_and_actionable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.jsonl");
    write_claude_session(&path, "session", "content");
    let initial_size = fs::metadata(&path).unwrap().len();
    let source = HistorySource::file(&path);
    let mut stamp = source.stamp().unwrap();
    let error = parse_source_with_retries(&source, &mut stamp, Parser::Custom(parse_then_append))
        .err()
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        initial_size + SOURCE_ATTEMPTS
    );
    assert_eq!(error.error.kind, mash_model::ErrorKind::SourceChanged);
    assert!(error.error.retryable);
    assert!(matches!(
        error.error.recommended_action,
        Some(mash_model::Action::Index)
    ));
}

#[test]
fn stable_retry_reads_atomic_replacement_instead_of_retired_content() {
    fn replace_once(source: &HistorySource) -> Result<ParsedFile, AppError> {
        let path = &source.identity.path;
        let marker = path.with_extension("replaced");
        let parsed = parse_claude(path)?;
        if !marker.exists() {
            let replacement = path.with_extension("new");
            write_claude_session(&replacement, "session", "replacement dialogue");
            fs::rename(replacement, path).map_err(AppError::io)?;
            fs::write(marker, b"done").map_err(AppError::io)?;
        }
        Ok(parsed)
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.jsonl");
    write_claude_session(&path, "session", "retired content");
    let source = HistorySource::file(&path);
    let mut stamp = source.stamp().unwrap();
    let parsed =
        parse_source_with_retries(&source, &mut stamp, Parser::Custom(replace_once)).unwrap();
    assert_eq!(
        parsed.chat.unwrap().messages.inline()[0].content,
        "replacement dialogue"
    );
    stamp.verify(&source.identity).unwrap();
}

#[test]
fn missing_source_exhausts_retries_without_parsing_or_claiming_success() {
    fn must_not_parse(_: &HistorySource) -> Result<ParsedFile, AppError> {
        panic!("missing source must not reach the parser")
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.jsonl");
    write_claude_session(&path, "session", "content");
    let source = HistorySource::file(&path);
    let mut stamp = source.stamp().unwrap();
    fs::remove_file(path).unwrap();
    let error = parse_source_with_retries(&source, &mut stamp, Parser::Custom(must_not_parse))
        .err()
        .unwrap();
    assert_eq!(error.error.kind, mash_model::ErrorKind::SourceChanged);
    assert!(error.error.retryable);
    assert!(matches!(
        error.error.recommended_action,
        Some(mash_model::Action::Index)
    ));
}

#[test]
fn retries_distinguish_mutation_during_parse_errors_from_stable_bad_input() {
    fn interrupted_once(source: &HistorySource) -> Result<ParsedFile, AppError> {
        let marker = source.identity.path.with_extension("interrupted");
        if !marker.exists() {
            fs::write(marker, b"done").map_err(AppError::io)?;
            parse_then_append(source)?;
            return Err(AppError::configuration("transient partial record"));
        }
        parse_claude(&source.identity.path)
    }
    fn invalid(source: &HistorySource) -> Result<ParsedFile, AppError> {
        let marker = source.identity.path.with_extension("invalid");
        assert!(!marker.exists(), "stable invalid input must not be retried");
        fs::write(marker, b"done").map_err(AppError::io)?;
        Err(AppError::configuration("invalid history"))
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.jsonl");
    write_claude_session(&path, "session", "content");
    let source = HistorySource::file(&path);
    let mut stamp = source.stamp().unwrap();
    parse_source_with_retries(&source, &mut stamp, Parser::Custom(interrupted_once)).unwrap();
    let error = parse_source_with_retries(&source, &mut stamp, Parser::Custom(invalid))
        .err()
        .unwrap();
    assert_eq!(error.error.kind, mash_model::ErrorKind::Configuration);
    assert!(!error.error.retryable);
}
