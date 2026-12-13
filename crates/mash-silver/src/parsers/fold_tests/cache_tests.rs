//! On-disk recovery and write volume, independently compared with a full parse.
use super::*;

struct Fixture {
    _directory: tempfile::TempDir,
    source: std::path::PathBuf,
    kept: resume::Kept,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("history.jsonl");
        let kept = cache(directory.path());
        std::fs::write(&source, "").unwrap();
        let fixture = Self {
            _directory: directory,
            source,
            kept,
        };
        fixture.append(0..count);
        fixture
    }

    fn append(&self, range: std::ops::Range<usize>) {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.source)
            .unwrap();
        for index in range {
            writeln!(file, "{}", claude_record(index, 0, usize::MAX)).unwrap();
        }
    }

    fn read(&self) -> resume::Read {
        let mut stamp = crate::source_stamp(&self.source).unwrap();
        let (parsed, read) =
            resume::parse(&self.source, Provider::ClaudeCode, &mut stamp, &self.kept).unwrap();
        assert_eq!(
            described(&parsed),
            whole(&self.source, Provider::ClaudeCode)
        );
        read
    }
}

#[test]
fn an_interior_rewrite_cannot_hide_behind_unchanged_boundary_windows() {
    let fixture = Fixture::new(2000);
    fixture.read();
    let text = std::fs::read_to_string(&fixture.source).unwrap();
    let at = text.find("request 1000").unwrap();
    assert!(at > 64 * 1024 && at + 64 * 1024 < text.len());
    let rewritten = text.replace("request 1000", "changed 1000");
    assert_eq!(text.len(), rewritten.len());
    std::fs::write(&fixture.source, rewritten).unwrap();
    fixture.append(2000..2001);
    let mut stamp = crate::source_stamp(&fixture.source).unwrap();
    let (parsed, _) = resume::parse(
        &fixture.source,
        Provider::ClaudeCode,
        &mut stamp,
        &fixture.kept,
    )
    .unwrap();
    let chat = parsed.chat.unwrap();
    assert!(
        chat.messages
            .rows()
            .unwrap()
            .any(|message| message.unwrap().content == "changed 1000")
    );
    // A later pass resumes successfully, then the source changes while that
    // captured result is being prepared for upload. Its proof must refuse it.
    let mut stamp = crate::source_stamp(&fixture.source).unwrap();
    let (_, read) = resume::parse(
        &fixture.source,
        Provider::ClaudeCode,
        &mut stamp,
        &fixture.kept,
    )
    .unwrap();
    assert!(read.resumed);
    let text = std::fs::read_to_string(&fixture.source).unwrap();
    std::fs::write(
        &fixture.source,
        text.replace("changed 1000", "altered 1000"),
    )
    .unwrap();
    assert_eq!(
        stamp
            .verify(&crate::SourceIdentity::file(&fixture.source))
            .unwrap_err()
            .error
            .kind,
        crate::ErrorKind::SourceChanged
    );
}

#[test]
fn growing_sources_append_only_the_new_cache_entries() {
    let fixture = Fixture::new(1000);
    let first = fixture.read();
    assert!(!first.resumed);
    let before = std::fs::read(&fixture.kept.log).unwrap();
    fixture.append(1000..1014);
    let next = fixture.read();
    assert!(next.resumed);
    let after = std::fs::read(&fixture.kept.log).unwrap();
    assert!(after.starts_with(&before));
    assert!(next.kept_bytes < first.kept_bytes / 10);
    assert_eq!(
        next.kept_bytes,
        (after.len() - before.len()) as u64
            + std::fs::metadata(&fixture.kept.manifest).unwrap().len()
    );
    let unchanged = fixture.read();
    assert!(unchanged.resumed);
    assert_eq!(std::fs::read(&fixture.kept.log).unwrap(), after);
    assert_eq!(
        unchanged.kept_bytes,
        std::fs::metadata(&fixture.kept.manifest).unwrap().len()
    );
}

#[test]
fn interrupted_appends_recover_from_the_published_manifest() {
    for complete_tail in [false, true] {
        let fixture = Fixture::new(4);
        fixture.read();
        let manifest = std::fs::read(&fixture.kept.manifest).unwrap();
        fixture.append(4..8);
        fixture.read();
        let finished_log = std::fs::read(&fixture.kept.log).unwrap();
        // Simulate interruption after appending the log but before publishing
        // its manifest. A torn log append is allowed too.
        std::fs::write(&fixture.kept.manifest, manifest).unwrap();
        if !complete_tail {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&fixture.kept.log)
                .unwrap()
                .set_len(finished_log.len() as u64 - 17)
                .unwrap();
        }
        assert!(fixture.read().resumed);
        assert_eq!(std::fs::read(&fixture.kept.log).unwrap(), finished_log);
    }
}

#[test]
fn damaged_missing_and_stale_caches_fall_back_to_the_source() {
    for damage in [
        "manifest",
        "log",
        "truncated",
        "missing",
        "unpublished",
        "build",
        "age",
    ] {
        let fixture = Fixture::new(4);
        fixture.read();
        match damage {
            "manifest" => std::fs::write(&fixture.kept.manifest, "{").unwrap(),
            "log" => {
                let mut bytes = std::fs::read(&fixture.kept.log).unwrap();
                bytes[0] = b'!';
                std::fs::write(&fixture.kept.log, bytes).unwrap();
            }
            "truncated" => {
                let length = std::fs::metadata(&fixture.kept.log).unwrap().len();
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&fixture.kept.log)
                    .unwrap()
                    .set_len(length - 1)
                    .unwrap();
            }
            "missing" => std::fs::remove_file(&fixture.kept.log).unwrap(),
            // Replacement removes the old manifest before replacing the log.
            "unpublished" => std::fs::remove_file(&fixture.kept.manifest).unwrap(),
            "build" | "age" => {
                let mut manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&fixture.kept.manifest).unwrap())
                        .unwrap();
                if damage == "build" {
                    manifest["position"]["reader"] = "older-build".into();
                } else {
                    manifest["position"]["whole_at"] = 0.into();
                }
                std::fs::write(
                    &fixture.kept.manifest,
                    serde_json::to_vec(&manifest).unwrap(),
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        fixture.append(4..8);
        assert!(!fixture.read().resumed, "{damage}");
        assert!(fixture.read().resumed, "{damage}");
    }
}
