use super::*;
use crate::{provider::Provider, resume::Kept};
use std::io::Write;

const LOG: &[u8] = include_bytes!("../../../../connector-sdk/tests/fixtures/append.jsonl");

fn paths(root: &std::path::Path) -> (std::path::PathBuf, Kept) {
    let folder = root.join("reference");
    std::fs::create_dir(&folder).unwrap();
    (
        folder.join("chat.jsonl"),
        Kept {
            manifest: root.join("manifest.json"),
            log: root.join("cache.jsonl"),
        },
    )
}

#[test]
fn inbox_append_resume_matches_whole_read_across_commits_and_partial_records() {
    let mut cuts = vec![0];
    let mut start = 0;
    for (index, byte) in LOG.iter().enumerate() {
        if *byte == b'\n' {
            cuts.extend([start + (index - start) / 2, index + 1]);
            start = index + 1;
        }
    }
    for cut in cuts {
        let directory = tempfile::tempdir().unwrap();
        let (path, kept) = paths(directory.path());
        std::fs::write(&path, &LOG[..cut]).unwrap();
        let mut stamp = crate::source_stamp(&path).unwrap();
        let first = crate::resume::parse(&path, Provider::Custom, &mut stamp, &kept);
        let cached = first.is_ok();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&LOG[cut..])
            .unwrap();
        let mut stamp = crate::source_stamp(&path).unwrap();
        let (resumed, reading) =
            crate::resume::parse(&path, Provider::Custom, &mut stamp, &kept).unwrap();
        assert_eq!(reading.resumed, cached, "cut {cut}");
        let whole = parse(&path).unwrap().chat.unwrap();
        let resumed = resumed.chat.unwrap();
        assert_eq!(resumed.id, whole.id, "cut {cut}");
        assert_eq!(resumed.title, whole.title);
        assert_eq!(resumed.created_at, whole.created_at);
        assert_eq!(
            resumed.messages.inline(),
            whole.messages.inline(),
            "cut {cut}"
        );
    }
}

#[test]
fn inbox_resume_appends_cache_and_discards_unpublished_tails() {
    let directory = tempfile::tempdir().unwrap();
    let (path, kept) = paths(directory.path());
    std::fs::write(&path, LOG).unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    crate::resume::parse(&path, Provider::Custom, &mut stamp, &kept).unwrap();
    let original = std::fs::read(&kept.log).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&kept.log)
        .unwrap()
        .write_all(b"torn")
        .unwrap();
    let message = serde_json::json!({"kind": "message", "message": {
        "id": "next", "ordinal": 4, "context": {"kind": "linear"},
        "role": "user", "content": "Next", "dialogue_text": null, "created_at": null
    }});
    let suffix = format!("{message}\n{{\"kind\":\"commit\",\"messages\":5}}\n");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(suffix.as_bytes())
        .unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let (parsed, reading) =
        crate::resume::parse(&path, Provider::Custom, &mut stamp, &kept).unwrap();
    assert!(reading.resumed);
    assert!(reading.kept_bytes < 2048);
    let saved = std::fs::read(&kept.log).unwrap();
    assert!(saved.starts_with(&original));
    assert!(!saved.windows(4).any(|bytes| bytes == b"torn"));
    assert_eq!(parsed.chat.unwrap().messages.len(), 5);
    // Same-size source edits cannot be hidden behind the retained cache.
    let rewritten = String::from_utf8(std::fs::read(&path).unwrap())
        .unwrap()
        .replace("Hello", "Hallo");
    std::fs::write(&path, rewritten).unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let (parsed, reading) =
        crate::resume::parse(&path, Provider::Custom, &mut stamp, &kept).unwrap();
    assert!(!reading.resumed);
    assert_eq!(parsed.chat.unwrap().messages.inline()[0].content, "Hallo");
}
