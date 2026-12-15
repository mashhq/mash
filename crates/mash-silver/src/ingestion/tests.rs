use super::*;

#[test]
fn ingestion_metadata_evidence_message_ids_preserve_the_4096_byte_bound() {
    use enrichment::{Boundary, Evidence, Origin, TimestampOrigin, Timestamps};
    for (message_id, accepted) in [
        (String::new(), false),
        ("x".repeat(4096), true),
        ("x".repeat(4097), false),
        ("é".repeat(2048), true),
        ("é".repeat(2049), false),
    ] {
        for field in ["title", "created_at", "updated_at"] {
            let mut chat = Chat {
                delivery: None,
                id: "chat".into(),
                source_session: None,
                title: None,
                project: None,
                main_project: None,
                repository: None,
                created_at: None,
                updated_at: None,
                subagent: None,
                ssh_copy: false,
                started: mash_model::chat_start::ChatStart::default(),
                enrichment: Evidence {
                    version: enrichment::VERSION,
                    title: None,
                    project: None,
                    repository: None,
                    timestamps: Some(Timestamps {
                        created_at: None,
                        updated_at: None,
                    }),
                },
            };
            if field == "title" {
                chat.title = Some("title".into());
                chat.enrichment.title = Some(Origin::FirstVisibleUserMessage {
                    message_id: message_id.clone(),
                    rule_version: enrichment::VERSION,
                });
            } else {
                let origin = TimestampOrigin::MessageBoundary {
                    message_id: message_id.clone(),
                    selection: if field == "created_at" {
                        Boundary::Minimum
                    } else {
                        Boundary::Maximum
                    },
                    rule_version: enrichment::VERSION,
                };
                let times = chat.enrichment.timestamps.as_mut().unwrap();
                if field == "created_at" {
                    chat.created_at = Some(1);
                    times.created_at = Some(origin);
                } else {
                    chat.updated_at = Some(1);
                    times.updated_at = Some(origin);
                }
            }
            let command = Command::BeginSource {
                base: None,
                scan: "scan".into(),
                attempt: "attempt".into(),
                source: Source {
                    provider: Provider::Codex,
                    key: "0".repeat(64),
                },
                stamp: Stamp {
                    size_bytes: 0,
                    modified_ns: 0,
                    fingerprint: "fingerprint".into(),
                    interpretation_version: crate::certificate::interpretation_version(
                        Provider::Codex,
                    ),
                },
                chat: Box::new(chat),
            };
            assert_eq!(Upload::new("instance".into(), 1, command).is_ok(), accepted);
        }
    }
}

#[test]
fn ingestion_rejects_a_chat_start_this_build_would_not_write() {
    use mash_model::chat_start::{ChatStart, StartMode};
    let begin = |started: ChatStart| Command::BeginSource {
        base: None,
        scan: "scan".into(),
        attempt: "attempt".into(),
        source: Source {
            provider: Provider::Codex,
            key: "0".repeat(64),
        },
        stamp: Stamp {
            size_bytes: 0,
            modified_ns: 0,
            fingerprint: "fingerprint".into(),
            interpretation_version: crate::certificate::interpretation_version(Provider::Codex),
        },
        chat: Box::new(Chat {
            delivery: None,
            id: "chat".into(),
            source_session: None,
            title: None,
            project: None,
            main_project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy: false,
            started,
            enrichment: enrichment::Evidence {
                version: enrichment::VERSION,
                title: None,
                project: None,
                repository: None,
                timestamps: Some(enrichment::Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        }),
    };
    let exec = ChatStart::new(StartMode::Headless, Some("exec"));
    assert!(Upload::new("instance".into(), 1, begin(exec)).is_ok());
    let odd = ChatStart {
        mode: StartMode::Headless,
        via: Some("x".repeat(65)),
    };
    assert!(Upload::new("instance".into(), 1, begin(odd)).is_err());
    // A start travels with the chat and an unknown one is left off the wire.
    let wire = serde_json::to_value(begin(ChatStart::default())).unwrap();
    assert!(wire["chat"].get("started").is_none());
}

fn upload() -> Upload {
    Upload::new(
        "client-instance".into(),
        1,
        Command::StartScan {
            scan: "scan-one".into(),
            provider: Provider::Codex,
            interpretation_version: crate::certificate::interpretation_version(Provider::Codex),
            authoritative: true,
            cutoff_modified_ns: None,
            selection: crate::ingestion::Selection::Everything,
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
fn ingestion_takes_only_each_agents_own_interpretation_version() {
    for &provider in Provider::ALL {
        let current = crate::certificate::interpretation_version(provider);
        for version in [current - 1, current, current + 1] {
            let scan = Command::StartScan {
                scan: "scan".into(),
                provider,
                interpretation_version: version,
                authoritative: true,
                cutoff_modified_ns: None,
                selection: crate::ingestion::Selection::Everything,
            };
            let observed = Command::ObserveSource {
                scan: "scan".into(),
                source: Source {
                    provider,
                    key: "0".repeat(64),
                },
                stamp: Stamp {
                    size_bytes: 1,
                    modified_ns: 1,
                    fingerprint: "source".into(),
                    interpretation_version: version,
                },
            };
            for command in [scan, observed] {
                assert_eq!(
                    Upload::new("instance".into(), 1, command).is_ok(),
                    version == current,
                    "{provider} at {version}"
                );
            }
        }
    }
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
        outcome: super::Outcome::Applied,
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
fn ingestion_rejection_receipt_requires_a_source_commit_and_bounded_reason() {
    let start = upload();
    let commit = Upload::new(
        start.instance.clone(),
        start.sequence,
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 0,
        },
    )
    .unwrap();
    for (request, message, accepted) in [
        (&start, "conflict".into(), false),
        (&commit, String::new(), false),
        (&commit, "x".repeat(4096), true),
        (&commit, "x".repeat(4097), false),
    ] {
        let receipt = Receipt {
            instance: request.instance.clone(),
            sequence: request.sequence,
            digest: request.digest.clone(),
            history_revision: 0,
            outcome: Outcome::Rejected { message },
        };
        assert_eq!(request.verify_receipt(&receipt).is_ok(), accepted);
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
        source: None,
        attachments: Vec::new(),
        id: "message".into(),
        ordinal: 0,
        context: crate::message_context::MessageContext::Root,
        role: crate::role::Role::User,
        content: "hello".into(),
        dialogue_text: None,
        created_at: None,
        tools: crate::tools::Activity::default(),
        origin: crate::MessageOrigin::Person,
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

#[test]
fn ingestion_observation_batches_are_bounded_and_name_each_source_once() {
    let observed = |index: usize| Observation {
        source: Source {
            provider: Provider::Codex,
            key: blake3::hash(&index.to_le_bytes()).to_hex().to_string(),
        },
        stamp: Stamp {
            size_bytes: 1,
            modified_ns: 1,
            fingerprint: "source".into(),
            interpretation_version: crate::certificate::interpretation_version(Provider::Codex),
        },
    };
    let batch = |sources: Vec<Observation>| Command::ObserveSources {
        scan: "scan".into(),
        sources,
    };
    let full = (0..MAX_OBSERVATIONS).map(observed).collect();
    assert!(Upload::new("instance".into(), 1, batch(full)).is_ok());
    for sources in [
        Vec::new(),
        (0..=MAX_OBSERVATIONS).map(observed).collect(),
        vec![observed(0), observed(1), observed(0)],
    ] {
        assert!(Upload::new("instance".into(), 1, batch(sources)).is_err());
    }
}

#[test]
fn a_scan_says_how_much_it_reads_and_one_of_sessions_removes_nothing() {
    let start = |authoritative, selection| Command::StartScan {
        scan: "scan".into(),
        provider: Provider::Codex,
        interpretation_version: crate::certificate::interpretation_version(Provider::Codex),
        authoritative,
        cutoff_modified_ns: None,
        selection,
    };
    // A scan of everything is sent as older clients sent it.
    let wire = serde_json::to_value(start(true, super::Selection::Everything)).unwrap();
    assert!(wire.get("selection").is_none());
    let decoded: Command = serde_json::from_value(wire).unwrap();
    assert!(matches!(
        decoded,
        Command::StartScan {
            selection: super::Selection::Everything,
            ..
        }
    ));
    let wire = serde_json::to_value(start(false, super::Selection::Sessions)).unwrap();
    assert_eq!(wire["selection"], "sessions");
    assert!(
        Upload::new(
            "instance".into(),
            1,
            start(false, super::Selection::Sessions)
        )
        .is_ok()
    );
    assert!(Upload::new("instance".into(), 1, start(true, super::Selection::Recent)).is_ok());
    assert!(
        Upload::new(
            "instance".into(),
            1,
            start(true, super::Selection::Sessions)
        )
        .is_err()
    );
}
