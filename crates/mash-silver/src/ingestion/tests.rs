use super::*;

fn upload() -> Upload {
    Upload::new(
        "client-instance".into(),
        1,
        Command::StartScan {
            scan: "scan-one".into(),
            provider: Provider::Codex,
            interpretation_version: crate::certificate::INTERPRETATION_VERSION,
            authoritative: true,
            cutoff_modified_ns: None,
        },
    )
    .unwrap()
}

#[test]
fn ingestion_upload_round_trip_preserves_digest_and_typed_command() {
    let upload = upload();
    let bytes = serde_json::to_vec(&upload).unwrap();
    let decoded: Upload = serde_json::from_slice(&bytes).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.digest, upload.digest);
    assert_eq!(serde_json::to_vec(&decoded).unwrap(), bytes);
}

#[test]
fn ingestion_digest_detects_payload_changes() {
    let mut upload = upload();
    upload.command = Command::FinishScan {
        scan: "scan-one".into(),
        complete: true,
    };
    assert!(upload.validate().is_err());
}

#[test]
fn ingestion_receipt_must_match_instance_sequence_and_payload() {
    let upload = upload();
    let receipt = Receipt {
        instance: upload.instance.clone(),
        sequence: upload.sequence,
        digest: upload.digest.clone(),
        history_revision: 0,
    };
    upload.verify_receipt(&receipt).unwrap();
    for changed in [
        Receipt {
            instance: "another".into(),
            ..receipt.clone()
        },
        Receipt {
            sequence: 2,
            ..receipt.clone()
        },
        Receipt {
            digest: "0".repeat(64),
            ..receipt
        },
    ] {
        assert!(upload.verify_receipt(&changed).is_err());
    }
}

#[test]
fn ingestion_rejects_empty_or_out_of_bounds_chunks() {
    for command in [
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![],
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: MAX_SOURCE_MESSAGES + 1,
        },
        Command::AbortSource {
            attempt: String::new(),
        },
    ] {
        assert!(Upload::new("instance".into(), 1, command).is_err());
    }
}

#[test]
fn ingestion_lineage_chunks_preserve_parent_only_nodes_and_reject_cycles() {
    let parents = [
        ("message".into(), Some("hidden-parent".into())),
        ("hidden-parent".into(), None),
    ]
    .into_iter()
    .collect();
    let upload = Upload::new(
        "instance".into(),
        1,
        Command::AppendLineage {
            attempt: "attempt".into(),
            parents,
        },
    )
    .unwrap();
    let decoded: Upload = serde_json::from_slice(&serde_json::to_vec(&upload).unwrap()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.digest, upload.digest);
    let parents = [("self".into(), Some("self".into()))].into_iter().collect();
    assert!(
        Upload::new(
            "instance".into(),
            1,
            Command::AppendLineage {
                attempt: "attempt".into(),
                parents,
            }
        )
        .is_err()
    );
}

#[test]
fn ingestion_source_identity_hides_path_and_preserves_sessions() {
    let first = crate::SourceIdentity::file("/private/agent/history.sqlite");
    let second = crate::SourceIdentity {
        session: Some("session".into()),
        ..first.clone()
    };
    let first = Source::from_native(Provider::Codex, &first);
    let second = Source::from_native(Provider::Codex, &second);
    assert_ne!(first.key, second.key);
    assert_eq!(first.key.len(), 64);
    assert!(!serde_json::to_string(&first).unwrap().contains("private"));
}

fn message() -> crate::NormalizedMessage {
    crate::NormalizedMessage {
        attachments: Vec::new(),
        id: "message".into(),
        ordinal: 0,
        context: crate::message_context::MessageContext::Root,
        role: crate::role::Role::User,
        content: "hello".into(),
        dialogue_text: None,
        created_at: None,
        tools: crate::tools::Activity::default(),
    }
}

#[test]
fn ingestion_rejects_native_attachment_paths_and_duplicate_messages() {
    let mut native = message();
    native.attachments.push(crate::attachments::Source::File {
        name: "file".into(),
        media_type: "text/plain".into(),
        path: "/private/history".into(),
    });
    for messages in [vec![native], vec![message(), message()]] {
        assert!(
            Upload::new(
                "instance".into(),
                1,
                Command::AppendMessages {
                    attempt: "attempt".into(),
                    offset: 0,
                    messages,
                }
            )
            .is_err()
        );
    }
}

#[test]
fn ingestion_attachment_is_bounded_and_integrity_checked() {
    use base64::Engine;
    let bytes = b"attachment";
    let metadata = crate::attachments::Metadata {
        id: "0".repeat(64),
        name: "example.txt".into(),
        media_type: "text/plain".into(),
        availability: crate::attachments::Availability::Retained,
        bytes: Some(bytes.len() as u64),
        digest: Some(blake3::hash(bytes).to_hex().to_string()),
        redacted: true,
    };
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Upload::new(
        "instance".into(),
        1,
        Command::AppendAttachment {
            attempt: "attempt".into(),
            metadata: metadata.clone(),
            data: data.clone(),
        },
    )
    .unwrap();
    let mut corrupt = metadata;
    corrupt.bytes = Some(0);
    assert!(
        Upload::new(
            "instance".into(),
            1,
            Command::AppendAttachment {
                attempt: "attempt".into(),
                metadata: corrupt,
                data,
            }
        )
        .is_err()
    );
}
