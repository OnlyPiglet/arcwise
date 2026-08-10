use arcwise_contracts::{
    ArtifactAudience, ArtifactRef, ArtifactRole, ArtifactStatus, ClientInstanceId, CommandEnvelope,
    CommandId, CommitPosition, DomainEvent, EventEnvelope, EventId, EventScope, IdempotencyKey,
    KeyRef, LineageNodeId, PayloadDescriptor, PayloadPurpose, PayloadRef, RequestId, RunId,
    SessionId, Sha256Digest, ThreadId, Timestamp, TraceEventId, TurnId,
};
use arcwise_runtime::{ArtifactError, EventProposal, LedgerError, SqliteLedger, build_projection};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn canonical_ledger_rejects_publication_before_validation_without_partial_events() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-unvalidated").into_valid();
    let payload_ref = PayloadRef::parse("payload-unvalidated").into_valid();
    let content_hash = Sha256Digest::hash_bytes(b"unvalidated");
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain",
        b"unvalidated",
    );
    let command = command("publish-unvalidated", 0);

    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Deliverable,
                    audience: ArtifactAudience::User,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("text/plain".to_owned()),
                    byte_length: Some(11),
                    content_hash: content_hash.clone(),
                    lineage_node_id: LineageNodeId::parse("lineage-unvalidated").into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse("trace-unvalidated").into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactPublished {
                artifact_ref,
                content_hash,
            }),
        ],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(ArtifactError::InvalidTransition {
            from: ArtifactStatus::Sealed,
            to: ArtifactStatus::Published,
            ..
        }))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
    assert!(
        ledger
            .existing_command_receipt("artifact.test", "runtime", &command)
            .into_valid()
            .is_none()
    );
}

#[test]
fn canonical_ledger_rejects_an_unknown_artifact_payload() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-unknown-payload").into_valid();
    let payload_ref = PayloadRef::parse("payload-unknown-artifact").into_valid();
    let command = command("seal-unknown-payload", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![proposal_with_payload_refs(
            DomainEvent::ArtifactSealed {
                artifact_ref,
                role: ArtifactRole::Intermediate,
                audience: ArtifactAudience::Runtime,
                payload_ref: Some(payload_ref.clone()),
                media_type: Some("text/plain".to_owned()),
                byte_length: Some(7),
                content_hash: Sha256Digest::hash_bytes(b"missing"),
                lineage_node_id: LineageNodeId::parse("lineage-unknown-payload").into_valid(),
                producer_trace_event_id: Some(
                    TraceEventId::parse("trace-unknown-payload").into_valid(),
                ),
            },
            vec![payload_ref],
        )],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(
            ArtifactError::PayloadDescriptorUnknown { .. }
        ))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn canonical_ledger_rejects_a_non_artifact_payload() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-wrong-purpose").into_valid();
    let payload_ref = PayloadRef::parse("payload-wrong-purpose").into_valid();
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Message,
        "text/plain",
        b"message",
    );
    let command = command("seal-wrong-purpose", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![proposal_with_payload_refs(
            DomainEvent::ArtifactSealed {
                artifact_ref,
                role: ArtifactRole::Intermediate,
                audience: ArtifactAudience::Runtime,
                payload_ref: Some(payload_ref.clone()),
                media_type: Some("text/plain".to_owned()),
                byte_length: Some(7),
                content_hash: Sha256Digest::hash_bytes(b"message"),
                lineage_node_id: LineageNodeId::parse("lineage-wrong-purpose").into_valid(),
                producer_trace_event_id: Some(
                    TraceEventId::parse("trace-wrong-purpose").into_valid(),
                ),
            },
            vec![payload_ref],
        )],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(
            ArtifactError::PayloadPurposeMismatch { .. }
        ))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn canonical_ledger_rejects_artifact_payload_descriptor_mismatches() {
    for (suffix, media_type, byte_length, content_hash) in [
        (
            "media-type",
            "application/json",
            7,
            Sha256Digest::hash_bytes(b"content"),
        ),
        (
            "byte-length",
            "text/plain",
            8,
            Sha256Digest::hash_bytes(b"content"),
        ),
        (
            "content-hash",
            "text/plain",
            7,
            Sha256Digest::hash_bytes(b"changed"),
        ),
    ] {
        let ledger = SqliteLedger::open_in_memory().into_valid();
        let artifact_ref = ArtifactRef::parse(format!("artifact-mismatch-{suffix}")).into_valid();
        let payload_ref = PayloadRef::parse(format!("payload-mismatch-{suffix}")).into_valid();
        register_payload(
            &ledger,
            &payload_ref,
            PayloadPurpose::Artifact,
            "text/plain",
            b"content",
        );
        let command = command(&format!("seal-mismatch-{suffix}"), 0);
        let result = ledger.commit_command(
            "artifact.test",
            "runtime",
            &command,
            vec![proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref,
                    role: ArtifactRole::Intermediate,
                    audience: ArtifactAudience::Runtime,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some(media_type.to_owned()),
                    byte_length: Some(byte_length),
                    content_hash,
                    lineage_node_id: LineageNodeId::parse(format!("lineage-mismatch-{suffix}"))
                        .into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse(format!("trace-mismatch-{suffix}")).into_valid(),
                    ),
                },
                vec![payload_ref],
            )],
        );

        assert!(matches!(
            result,
            Err(LedgerError::Artifact(
                ArtifactError::PayloadDescriptorMismatch { .. }
            ))
        ));
        assert_eq!(ledger.event_count().into_valid(), 0);
    }
}

#[test]
fn canonical_ledger_rejects_publishing_an_intermediate_without_partial_events() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-intermediate").into_valid();
    let payload_ref = PayloadRef::parse("payload-intermediate").into_valid();
    let content_hash = Sha256Digest::hash_bytes(b"intermediate");
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain",
        b"intermediate",
    );
    let command = command("publish-intermediate", 0);

    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Intermediate,
                    audience: ArtifactAudience::Runtime,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("text/plain".to_owned()),
                    byte_length: Some(12),
                    content_hash: content_hash.clone(),
                    lineage_node_id: LineageNodeId::parse("lineage-intermediate").into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse("trace-intermediate").into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactValidationStarted {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactValidated {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactPublished {
                artifact_ref,
                content_hash,
            }),
        ],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(
            ArtifactError::PublicationRequiresDeliverable(_)
        ))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
    assert!(
        ledger
            .existing_command_receipt("artifact.test", "runtime", &command)
            .into_valid()
            .is_none()
    );
}

#[test]
fn canonical_ledger_rejects_publishing_a_non_user_deliverable() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-team-deliverable").into_valid();
    let payload_ref = PayloadRef::parse("payload-team-deliverable").into_valid();
    let content_hash = Sha256Digest::hash_bytes(b"team deliverable");
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain",
        b"team deliverable",
    );
    let command = command("publish-team-deliverable", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Deliverable,
                    audience: ArtifactAudience::Team,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("text/plain".to_owned()),
                    byte_length: Some(16),
                    content_hash: content_hash.clone(),
                    lineage_node_id: LineageNodeId::parse("lineage-team-deliverable").into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse("trace-team-deliverable").into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactValidationStarted {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactValidated {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactPublished {
                artifact_ref,
                content_hash,
            }),
        ],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(
            ArtifactError::PublicationRequiresUserAudience(_)
        ))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn canonical_ledger_rejects_a_changed_publication_hash() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-hash-mismatch").into_valid();
    let payload_ref = PayloadRef::parse("payload-hash-mismatch").into_valid();
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain",
        b"sealed",
    );
    let command = command("publish-hash-mismatch", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Deliverable,
                    audience: ArtifactAudience::User,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("text/plain".to_owned()),
                    byte_length: Some(6),
                    content_hash: Sha256Digest::hash_bytes(b"sealed"),
                    lineage_node_id: LineageNodeId::parse("lineage-hash-mismatch").into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse("trace-hash-mismatch").into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactValidationStarted {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactValidated {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactPublished {
                artifact_ref,
                content_hash: Sha256Digest::hash_bytes(b"changed"),
            }),
        ],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(ArtifactError::ContentHashMismatch(_)))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn canonical_lifecycle_publishes_a_complete_immutable_artifact_revision() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-current").into_valid();
    let payload_ref = PayloadRef::parse("payload-artifact-current").into_valid();
    let content_hash = Sha256Digest::hash_bytes(b"current artifact");
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain; charset=utf-8",
        b"current artifact",
    );
    let publish_command = command("publish-current", 0);
    let sealed = DomainEvent::ArtifactSealed {
        artifact_ref: artifact_ref.clone(),
        role: ArtifactRole::Deliverable,
        audience: ArtifactAudience::User,
        payload_ref: Some(payload_ref.clone()),
        media_type: Some("text/plain; charset=utf-8".to_owned()),
        byte_length: Some(16),
        content_hash: content_hash.clone(),
        lineage_node_id: LineageNodeId::parse("lineage-current").into_valid(),
        producer_trace_event_id: Some(TraceEventId::parse("trace-current").into_valid()),
    };

    ledger
        .commit_command(
            "artifact.test",
            "runtime",
            &publish_command,
            vec![
                proposal_with_payload_refs(sealed, vec![payload_ref.clone()]),
                proposal(DomainEvent::ArtifactValidationStarted {
                    artifact_ref: artifact_ref.clone(),
                }),
                proposal(DomainEvent::ArtifactValidated {
                    artifact_ref: artifact_ref.clone(),
                }),
                proposal(DomainEvent::ArtifactPublished {
                    artifact_ref: artifact_ref.clone(),
                    content_hash: content_hash.clone(),
                }),
            ],
        )
        .into_valid();

    let projection = build_projection(&ledger.replay(None, 20).into_valid()).into_valid();
    assert_eq!(projection.artifacts.len(), 1);
    let artifact = &projection.artifacts[0];
    assert_eq!(artifact.artifact_ref, artifact_ref);
    assert_eq!(artifact.payload_ref.as_ref(), Some(&payload_ref));
    assert_eq!(artifact.content_hash, content_hash);
    assert_eq!(artifact.role, ArtifactRole::Deliverable);
    assert_eq!(artifact.audience, ArtifactAudience::User);
    assert_eq!(artifact.status, ArtifactStatus::Published);
    assert!(artifact.rejection.is_none());
    assert!(artifact.superseded_by.is_none());

    let before_event_count = ledger.event_count().into_valid();
    let replacement_payload_ref = PayloadRef::parse("payload-artifact-resealed").into_valid();
    register_payload(
        &ledger,
        &replacement_payload_ref,
        PayloadPurpose::Artifact,
        "application/json",
        b"{}",
    );
    let reseal_command = command("reseal-current", before_event_count);
    let reseal_result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &reseal_command,
        vec![proposal_with_payload_refs(
            DomainEvent::ArtifactSealed {
                artifact_ref,
                role: ArtifactRole::Intermediate,
                audience: ArtifactAudience::Runtime,
                payload_ref: Some(replacement_payload_ref.clone()),
                media_type: Some("application/json".to_owned()),
                byte_length: Some(2),
                content_hash: Sha256Digest::hash_bytes(b"{}"),
                lineage_node_id: LineageNodeId::parse("lineage-resealed").into_valid(),
                producer_trace_event_id: Some(TraceEventId::parse("trace-resealed").into_valid()),
            },
            vec![replacement_payload_ref],
        )],
    );
    assert!(matches!(
        reseal_result,
        Err(LedgerError::Artifact(ArtifactError::DuplicateArtifact(_)))
    ));
    let after_event_count = ledger.event_count().into_valid();
    assert_eq!(after_event_count, before_event_count);
    let events = ledger.replay(None, 20).into_valid();
    evidence_support::write_non_run_validation_evidence(
        &["E2E-ART-002"],
        &events,
        &[
            evidence_support::ValidationEvidenceRecord {
                check_id: "sealed_validating_validated_published".to_owned(),
                stable_code: "ARTIFACT_LIFECYCLE_PUBLISHED".to_owned(),
                before_event_count: 0,
                after_event_count: before_event_count,
            },
            evidence_support::ValidationEvidenceRecord {
                check_id: "immutable_revision_reseal_rejected".to_owned(),
                stable_code: "ARTIFACT_REVISION_ALREADY_SEALED".to_owned(),
                before_event_count,
                after_event_count,
            },
        ],
    )
    .into_valid();
}

#[test]
fn current_artifact_revision_requires_an_explicit_validating_state() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let artifact_ref = ArtifactRef::parse("artifact-skips-validating").into_valid();
    let payload_ref = PayloadRef::parse("payload-skips-validating").into_valid();
    register_payload(
        &ledger,
        &payload_ref,
        PayloadPurpose::Artifact,
        "text/plain",
        b"content",
    );
    let command = command("skip-validating", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Deliverable,
                    audience: ArtifactAudience::User,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("text/plain".to_owned()),
                    byte_length: Some(7),
                    content_hash: Sha256Digest::hash_bytes(b"content"),
                    lineage_node_id: LineageNodeId::parse("lineage-skips-validating").into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse("trace-skips-validating").into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactValidated {
                artifact_ref: artifact_ref.clone(),
            }),
        ],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(ArtifactError::InvalidTransition {
            from: ArtifactStatus::Sealed,
            to: ArtifactStatus::Validated,
            ..
        }))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn new_commits_cannot_use_the_phase_zero_artifact_compatibility_shape() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let command = command("submit-legacy-shape", 0);
    let result = ledger.commit_command(
        "artifact.test",
        "runtime",
        &command,
        vec![proposal(DomainEvent::ArtifactSealed {
            artifact_ref: ArtifactRef::parse("artifact-new-legacy-shape").into_valid(),
            role: ArtifactRole::Deliverable,
            audience: ArtifactAudience::User,
            payload_ref: None,
            media_type: None,
            byte_length: None,
            content_hash: Sha256Digest::hash_bytes(b"legacy shape"),
            lineage_node_id: LineageNodeId::parse("lineage-new-legacy-shape").into_valid(),
            producer_trace_event_id: None,
        })],
    );

    assert!(matches!(
        result,
        Err(LedgerError::Artifact(ArtifactError::LegacyEventNotAllowed(
            _
        )))
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);
}

#[test]
fn phase_zero_artifact_events_replay_into_an_explicit_status() {
    let artifact_ref = ArtifactRef::parse("artifact-phase-zero-replay").into_valid();
    let content_hash = Sha256Digest::hash_bytes(b"phase zero");
    let events = vec![
        legacy_envelope(
            1,
            DomainEvent::ArtifactSealed {
                artifact_ref: artifact_ref.clone(),
                role: ArtifactRole::Deliverable,
                audience: ArtifactAudience::User,
                payload_ref: None,
                media_type: None,
                byte_length: None,
                content_hash: content_hash.clone(),
                lineage_node_id: LineageNodeId::parse("lineage-phase-zero-replay").into_valid(),
                producer_trace_event_id: None,
            },
        ),
        legacy_envelope(
            2,
            DomainEvent::ArtifactValidated {
                artifact_ref: artifact_ref.clone(),
            },
        ),
        legacy_envelope(
            3,
            DomainEvent::ArtifactPublished {
                artifact_ref: artifact_ref.clone(),
                content_hash,
            },
        ),
    ];

    let projection = build_projection(&events).into_valid();
    assert_eq!(projection.artifacts.len(), 1);
    assert_eq!(projection.artifacts[0].artifact_ref, artifact_ref);
    assert_eq!(projection.artifacts[0].status, ArtifactStatus::Published);
    assert!(projection.artifacts[0].payload_ref.is_none());
}

#[test]
fn intermediate_artifacts_preserve_runtime_and_team_audiences_without_publication() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let command = command("validate-intermediates", 0);
    let mut events = Vec::new();
    for (suffix, audience) in [
        ("runtime", ArtifactAudience::Runtime),
        ("team", ArtifactAudience::Team),
    ] {
        let artifact_ref = ArtifactRef::parse(format!("artifact-{suffix}")).into_valid();
        let payload_ref = PayloadRef::parse(format!("payload-{suffix}")).into_valid();
        register_payload(
            &ledger,
            &payload_ref,
            PayloadPurpose::Artifact,
            "application/json",
            b"{}",
        );
        events.extend([
            proposal_with_payload_refs(
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Intermediate,
                    audience,
                    payload_ref: Some(payload_ref.clone()),
                    media_type: Some("application/json".to_owned()),
                    byte_length: Some(2),
                    content_hash: Sha256Digest::hash_bytes(b"{}"),
                    lineage_node_id: LineageNodeId::parse(format!("lineage-{suffix}")).into_valid(),
                    producer_trace_event_id: Some(
                        TraceEventId::parse(format!("trace-{suffix}")).into_valid(),
                    ),
                },
                vec![payload_ref],
            ),
            proposal(DomainEvent::ArtifactValidationStarted {
                artifact_ref: artifact_ref.clone(),
            }),
            proposal(DomainEvent::ArtifactValidated { artifact_ref }),
        ]);
    }
    ledger
        .commit_command("artifact.test", "runtime", &command, events)
        .into_valid();

    let projection = build_projection(&ledger.replay(None, 20).into_valid()).into_valid();
    assert_eq!(projection.artifacts.len(), 2);
    assert!(projection.artifacts.iter().all(|artifact| {
        artifact.role == ArtifactRole::Intermediate
            && artifact.status == ArtifactStatus::Validated
            && !matches!(artifact.audience, ArtifactAudience::User)
    }));
    assert!(
        projection
            .artifacts
            .iter()
            .any(|artifact| artifact.audience == ArtifactAudience::Runtime)
    );
    assert!(
        projection
            .artifacts
            .iter()
            .any(|artifact| artifact.audience == ArtifactAudience::Team)
    );
}

fn command(name: &str, expected_scope_sequence: u64) -> CommandEnvelope<serde_json::Value> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-artifact-lifecycle").into_valid()),
        expected_scope_sequence: Some(expected_scope_sequence),
        session_control_lease: None,
        payload: json!({"operation": name}),
    }
}

fn proposal(event: DomainEvent) -> EventProposal {
    proposal_with_payload_refs(event, Vec::new())
}

fn proposal_with_payload_refs(event: DomainEvent, payload_refs: Vec<PayloadRef>) -> EventProposal {
    EventProposal {
        event_id: EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-artifact-lifecycle").into_valid()),
        run_id: Some(RunId::parse("run-artifact-lifecycle").into_valid()),
        turn_id: Some(TurnId::parse("turn-artifact-lifecycle").into_valid()),
        payload_refs,
        event,
        occurred_at: Timestamp::from_unix_millis(1),
    }
}

fn register_payload(
    ledger: &SqliteLedger,
    payload_ref: &PayloadRef,
    purpose: PayloadPurpose,
    media_type: &str,
    body: &[u8],
) {
    ledger
        .register_payload(&PayloadDescriptor {
            payload_ref: payload_ref.clone(),
            owner_session_id: SessionId::parse("session-artifact-lifecycle").into_valid(),
            purpose,
            key_ref: KeyRef::parse(format!("key-{}", payload_ref.as_str())).into_valid(),
            media_type: media_type.to_owned(),
            byte_length: u64::try_from(body.len()).into_valid(),
            content_hash: Sha256Digest::hash_bytes(body),
            ciphertext_hash: Sha256Digest::hash_bytes(payload_ref.as_str().as_bytes()),
            nonce: [7; 24],
        })
        .into_valid();
}

fn legacy_envelope(position: u64, event: DomainEvent) -> EventEnvelope {
    EventEnvelope {
        event_id: EventId::generate(),
        commit_position: CommitPosition::new(position).into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-artifact-lifecycle").into_valid()),
        run_id: Some(RunId::parse("run-artifact-lifecycle").into_valid()),
        turn_id: Some(TurnId::parse("turn-artifact-lifecycle").into_valid()),
        scope_sequence: position,
        causation_command_id: None,
        payload_refs: Vec::new(),
        event,
        occurred_at: Timestamp::from_unix_millis(1),
        previous_hash: None,
        event_hash: Sha256Digest::hash_bytes(format!("legacy-{position}").as_bytes()),
    }
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: core::fmt::Debug> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => {
                eprintln!("unexpected error: {error:?}");
                std::process::abort();
            }
        }
    }
}
