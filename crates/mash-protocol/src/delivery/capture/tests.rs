use super::*;
use std::fmt::Write as _;

fn chat() -> Chat {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut records = String::new();
    for ordinal in 0..=ingestion::MAX_CHUNK_MESSAGES {
        writeln!(records,
            "{{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"message-{ordinal}\",\"message\":{{\"role\":\"user\",\"content\":\"hello <private>hidden</private>\"}}}}"
        ).unwrap();
    }
    std::fs::write(file.path(), records).unwrap();
    mash_ingest::parsers::parse_claude(file.path())
        .unwrap()
        .chat
        .unwrap()
}

#[test]
fn delivery_capture_chunks_messages_masks_private_text_and_checkpoints_final_receipt() {
    let directory = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(directory.path(), "target").unwrap();
    let chat = chat();
    let source = Source::from_native(chat.provider, &chat.source);
    let stamp = Stamp {
        size_bytes: 100,
        modified_ns: 10,
        fingerprint: String::new(),
        interpretation_version: mash_ingest::certificate::interpretation_version(chat.provider),
    };
    enqueue(
        &mut queue,
        "scan".into(),
        "attempt".into(),
        chat,
        stamp.clone(),
        Reading {
            attachments: attachments::Configuration::default(),
            policy: redaction::Policy::new(false),
            recipe: String::new(),
            base: None,
        },
    )
    .unwrap();
    let mut total = 0;
    let mut chunks = 0;
    while let Some(upload) = queue.front().unwrap() {
        assert!(!queue.checkpoint_matches(&source, &stamp).unwrap());
        match &upload.command {
            Command::AppendMessages {
                offset, messages, ..
            } => {
                assert_eq!(*offset, total);
                assert!(messages.len() <= ingestion::MAX_CHUNK_MESSAGES);
                for message in messages {
                    assert!(!message.content.contains("hidden"));
                }
                total += messages.len() as u64;
                chunks += 1;
            }
            Command::CommitSource { messages, .. } => {
                assert_eq!(*messages, ingestion::MAX_CHUNK_MESSAGES as u64 + 1);
            }
            _ => {}
        }
        queue
            .acknowledge(&ingestion::Receipt {
                instance: upload.instance,
                sequence: upload.sequence,
                digest: upload.digest,
                history_revision: 10,
                outcome: mash_ingest::ingestion::Outcome::Applied,
            })
            .unwrap();
    }
    assert_eq!(total, ingestion::MAX_CHUNK_MESSAGES as u64 + 1);
    assert_eq!(chunks, 2);
    assert!(queue.checkpoint_matches(&source, &stamp).unwrap());
}

#[test]
fn delivery_capture_starts_another_chunk_before_crossing_the_byte_target() {
    let directory = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(directory.path(), "target").unwrap();
    let mut chat = chat();
    let messages = chat.messages.inline_mut();
    messages.truncate(2);
    for message in messages {
        message.content = "x".repeat(CHUNK_BYTES / 2);
    }
    let stamp = Stamp {
        size_bytes: CHUNK_BYTES as u64,
        modified_ns: 10,
        fingerprint: String::new(),
        interpretation_version: mash_ingest::certificate::interpretation_version(chat.provider),
    };
    enqueue(
        &mut queue,
        "scan".into(),
        "attempt".into(),
        chat,
        stamp,
        Reading {
            attachments: attachments::Configuration::default(),
            policy: redaction::Policy::new(false),
            recipe: String::new(),
            base: None,
        },
    )
    .unwrap();
    let batch = queue.batch().unwrap();
    let chunks: Vec<_> = batch
        .uploads
        .iter()
        .filter_map(|upload| {
            if let Command::AppendMessages {
                offset, messages, ..
            } = &upload.command
            {
                Some((*offset, messages.len()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(chunks, [(0, 1), (1, 1)]);
}

#[test]
fn delivery_capture_converts_attachments_and_respects_upload_opt_in() {
    use base64::Engine;
    for share_files in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(directory.path(), "target").unwrap();
        let mut chat = chat();
        chat.messages.inline_mut().truncate(1);
        chat.messages.inline_mut()[0]
            .attachments
            .push(attachments::Source::Base64 {
                name: "file.txt".into(),
                media_type: "text/plain".into(),
                data: base64::engine::general_purpose::STANDARD.encode(b"file content"),
            });
        let stamp = Stamp {
            size_bytes: 100,
            modified_ns: 10,
            fingerprint: String::new(),
            interpretation_version: mash_ingest::certificate::interpretation_version(chat.provider),
        };
        enqueue(
            &mut queue,
            "scan".into(),
            "attempt".into(),
            chat,
            stamp,
            Reading {
                attachments: attachments::Configuration {
                    share_files,
                    ..Default::default()
                },
                policy: redaction::Policy::ON,
                recipe: String::new(),
                base: None,
            },
        )
        .unwrap();
        let mut blobs = 0;
        while let Some(upload) = queue.front().unwrap() {
            match &upload.command {
                Command::AppendAttachment { .. } => blobs += 1,
                Command::AppendMessages { messages, .. } => {
                    let attachments::Source::Retained { metadata } = &messages[0].attachments[0]
                    else {
                        panic!("native reference escaped");
                    };
                    assert_eq!(
                        metadata.availability,
                        if share_files {
                            attachments::Availability::Retained
                        } else {
                            attachments::Availability::NotUploaded
                        }
                    );
                }
                _ => {}
            }
            queue
                .acknowledge(&ingestion::Receipt {
                    instance: upload.instance,
                    sequence: upload.sequence,
                    digest: upload.digest,
                    history_revision: 10,
                    outcome: mash_ingest::ingestion::Outcome::Applied,
                })
                .unwrap();
        }
        assert_eq!(blobs, usize::from(share_files));
    }
}
