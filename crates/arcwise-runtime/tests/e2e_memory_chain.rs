use std::sync::Arc;

use arcwise_contracts::{
    AcceptThreadContextProposalCommand, ActorRef, AssembleRecalledModelContextCommand, CallRef,
    ClientInstanceId, CommandEnvelope, CommandId, CommitPosition,
    CreateThreadContextProposalCommand, DerivationRelation, DomainEvent, EventId, EventScope,
    ForkThreadContextCommand, IdempotencyKey, LineageNode, LineageNodeId, LineageNodeKind,
    ModelContextSnapshotId, ModelInput, ModelInputRole, ModelRequestValidationError,
    PayloadPurpose, PutThreadContextCommand, RecallThreadContextCommand,
    RejectThreadContextProposalCommand, RequestId, ResourceRef, RunId, SchemaRef, SessionId,
    Sha256Digest, SourceRevisionRef, TextRange, ThreadContextCapability,
    ThreadContextIndexReadiness, ThreadContextIndexStatus, ThreadContextKey, ThreadContextModelUse,
    ThreadContextNamespaceGrant, ThreadContextProposalKind, ThreadContextRecallCandidate,
    ThreadContextRecallDecision, ThreadContextRecallDisposition, ThreadContextRecallId,
    ThreadContextRecallRecord, ThreadContextRecallRequirement, ThreadContextValue, ThreadId,
    Timestamp, TraceRef, TurnId,
};
use arcwise_runtime::{
    EventProposal, InMemoryKeyStore, LedgerError, MemoryValidationError, ProtectedPayloadStore,
    SqliteLedger, ThreadContextAccessPolicy, ThreadContextError, ThreadContextIndexKey,
    ThreadContextRuntime, ThreadContextSearchIndex,
};
use serde_json::json;

#[test]
fn saved_source_extraction_index_recall_and_model_context_form_one_auditable_chain() {
    let fixture = Fixture::new();
    let source_text = "前缀 e\u{301} 🧑‍💻 约束：只支持 macOS 26+ 后缀";
    let exact_origin = "约束：只支持 macOS 26+";
    let (source_revision_ref, source_node_id) = fixture.capture_source(source_text);
    let origin_range = code_point_range(source_text, exact_origin);

    let proposal = fixture
        .runtime
        .propose(&command(
            "propose",
            &fixture.thread_id,
            CreateThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                kind: ThreadContextProposalKind::ExtractedPut,
                key: ThreadContextKey::new("project", "platform").into_valid(),
                schema_ref: SchemaRef::parse("schema-project-platform-v1").into_valid(),
                expected_revision: None,
                proposed_value: ThreadContextValue::Inline(json!("只支持 macOS 26+")),
                model_use: ThreadContextModelUse::Allowed,
                origin_source_revision_ref: source_revision_ref.clone(),
                origin_range,
                evidence_refs: Vec::new(),
                extractor_resource_ref: ResourceRef::parse("extractor-project-facts-v1")
                    .into_valid(),
                extractor_resource_hash: Sha256Digest::hash_bytes(b"extractor-project-facts-v1"),
                proposed_by: fixture.expert.clone(),
            },
        ))
        .into_valid();
    assert_eq!(proposal.origins.len(), 1);
    assert_eq!(proposal.origins[0].source_range, origin_range);
    assert_eq!(proposal.origins[0].source_lineage_node_id, source_node_id);
    assert_eq!(
        proposal.safety,
        arcwise_contracts::ThreadContextSafetyClassification::Safe
    );
    assert!(
        fixture
            .runtime
            .snapshot(&fixture.thread_id)
            .into_valid()
            .entries
            .is_empty()
    );

    let accepted = fixture
        .runtime
        .accept_proposal(&command(
            "accept",
            &fixture.thread_id,
            AcceptThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                proposal_id: proposal.proposal_id.clone(),
                accepted_by: local_user(),
            },
        ))
        .into_valid();
    assert_eq!(
        accepted.entry.proposal_id.as_ref(),
        Some(&proposal.proposal_id)
    );
    assert!(accepted.entry.lineage_node_id.is_some());
    assert!(accepted.entry.evidence_refs.is_empty());
    assert!(
        fixture
            .ledger
            .replay_all()
            .into_valid()
            .iter()
            .any(|event| matches!(
                &event.event,
                DomainEvent::ThreadContextNamespaceAuthorized {
                    actor,
                    namespace,
                    proposal_id,
                    ..
                } if actor == &fixture.expert
                    && namespace == "project"
                    && proposal_id == &proposal.proposal_id
            ))
    );

    let accepted_again = fixture
        .runtime
        .accept_proposal(&command(
            "accept",
            &fixture.thread_id,
            AcceptThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                proposal_id: proposal.proposal_id.clone(),
                accepted_by: local_user(),
            },
        ))
        .into_valid();
    assert_eq!(
        accepted_again.entry.revision_ref,
        accepted.entry.revision_ref
    );
    assert_eq!(
        fixture
            .runtime
            .history(
                &fixture.thread_id,
                &ThreadContextKey::new("project", "platform").into_valid(),
            )
            .into_valid()
            .len(),
        1
    );

    let first_index_status = fixture.index.rebuild().into_valid();
    assert!(first_index_status.complete);
    assert_eq!(
        first_index_status.readiness,
        arcwise_contracts::ThreadContextIndexReadiness::Ready
    );
    let rebuilt_index = ThreadContextSearchIndex::new(
        fixture.ledger.clone(),
        fixture.payloads.clone(),
        ThreadContextIndexKey::from_bytes([7_u8; 32]),
    );
    assert_eq!(
        rebuilt_index.rebuild().into_valid().state_hash,
        first_index_status.state_hash
    );

    let recall = fixture
        .runtime
        .recall(
            &fixture.index,
            &command(
                "recall",
                &fixture.thread_id,
                RecallThreadContextCommand {
                    session_id: fixture.session_id.clone(),
                    run_id: RunId::parse("run-memory-chain").into_valid(),
                    turn_id: TurnId::parse("turn-memory-chain").into_valid(),
                    query: "macOS 平台约束".to_owned(),
                    principal: fixture.expert.clone(),
                    allowed_namespaces: vec!["project".to_owned()],
                    requirement: ThreadContextRecallRequirement::Required,
                    top_k: 5,
                    ranking_policy_ref: ResourceRef::parse("ranking-context-v1").into_valid(),
                    ranking_policy_hash: Sha256Digest::hash_bytes(b"ranking-context-v1"),
                },
            ),
        )
        .into_valid();
    recall.validate_hash().into_valid();
    assert!(recall.index_status.complete);
    assert_eq!(recall.decisions.len(), 1);
    assert!(matches!(
        recall.decisions[0].disposition,
        ThreadContextRecallDisposition::Adopted
    ));
    assert_eq!(
        recall.decisions[0].candidate.revision_ref,
        accepted.entry.revision_ref
    );

    let assembly_payload = AssembleRecalledModelContextCommand {
        session_id: fixture.session_id.clone(),
        recall_id: recall.recall_id.clone(),
        model_call_ref: CallRef::parse("call-memory-chain").into_valid(),
        run_id: RunId::parse("run-memory-chain").into_valid(),
        turn_id: TurnId::parse("turn-memory-chain").into_valid(),
        run_snapshot_hash: Sha256Digest::hash_bytes(b"run-snapshot-memory-chain"),
        assembly_policy_ref: ResourceRef::parse("assembly-context-v1").into_valid(),
        assembly_policy_hash: Sha256Digest::hash_bytes(b"assembly-context-v1"),
        token_estimator_ref: ResourceRef::parse("unicode-estimator-v1").into_valid(),
        token_estimator_hash: Sha256Digest::hash_bytes(b"unicode-estimator-v1"),
        token_budget: 100,
        inputs: vec![model_input("请说明平台要求")],
        tool_rounds: Vec::new(),
        assembled_by: fixture.expert.clone(),
    };
    let snapshot = fixture
        .runtime
        .assemble_recalled_model_context(&command(
            "assemble",
            &fixture.thread_id,
            assembly_payload.clone(),
        ))
        .into_valid();
    snapshot.validate_hash().into_valid();
    assert_eq!(snapshot.ordered_segments.len(), 1);
    assert_eq!(
        snapshot.ordered_segments[0].context_revision_ref,
        accepted.entry.revision_ref
    );
    let provider_parts = fixture
        .runtime
        .open_committed_model_context(&snapshot.snapshot_id, &fixture.session_id)
        .into_valid();
    assert_eq!(
        provider_parts[0].value,
        ThreadContextValue::Inline(json!("只支持 macOS 26+"))
    );
    let provider_request = fixture
        .runtime
        .open_committed_model_request(
            &snapshot.snapshot_id,
            &fixture.session_id,
            vec![model_input("请说明平台要求")],
            Vec::new(),
        )
        .into_valid();
    provider_request
        .validate_for_snapshot(&snapshot)
        .into_valid();
    assert_eq!(provider_request.inputs.len(), 2);
    assert_eq!(provider_request.inputs[0].role, ModelInputRole::System);
    assert_eq!(provider_request.inputs[1].content, "请说明平台要求");
    let mut tampered_request = provider_request.clone();
    tampered_request.inputs[1].content.push_str("（已篡改）");
    assert!(matches!(
        tampered_request.validate_for_snapshot(&snapshot),
        Err(ModelRequestValidationError::InputContentHashMismatch)
    ));
    let rebuilt_snapshot = fixture
        .runtime
        .assemble_recalled_model_context(&command(
            "assemble-repeated",
            &fixture.thread_id,
            assembly_payload,
        ))
        .into_valid();
    assert_ne!(rebuilt_snapshot.snapshot_id, snapshot.snapshot_id);
    assert_eq!(rebuilt_snapshot.snapshot_hash, snapshot.snapshot_hash);
    assert_eq!(
        rebuilt_snapshot.provider_request_hash,
        snapshot.provider_request_hash
    );

    let events = fixture.ledger.replay_all().into_valid();
    let recall_position = events
        .iter()
        .find(|event| {
            matches!(
                event.event,
                DomainEvent::ThreadContextRecallCompleted { .. }
            )
        })
        .into_valid()
        .commit_position;
    let assembly_position = events
        .iter()
        .find(|event| matches!(event.event, DomainEvent::ModelContextAssembled { .. }))
        .into_valid()
        .commit_position;
    assert!(recall_position < assembly_position);

    let context_node_id = accepted.entry.lineage_node_id.into_valid();
    let model_node_id = snapshot.ordered_segments[0]
        .lineage_node_id
        .clone()
        .into_valid();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::DerivationEdgeCreated(edge)
            if edge.child_node_id == context_node_id
                && edge.parent_node_id == source_node_id
                && edge.relation == DerivationRelation::ExtractedFrom
    )));
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::DerivationEdgeCreated(edge)
            if edge.child_node_id == model_node_id
                && edge.parent_node_id == context_node_id
                && edge.relation == DerivationRelation::DerivedFrom
    )));
}

#[test]
fn child_branch_recall_adopts_the_inherited_parent_revision() {
    let fixture = Fixture::new();
    let key = ThreadContextKey::new("project", "platform").into_valid();
    let parent_entry = fixture
        .runtime
        .put(&command(
            "branch-parent-put",
            &fixture.thread_id,
            PutThreadContextCommand {
                session_id: fixture.session_id.clone(),
                key,
                schema_ref: SchemaRef::parse("schema-project-platform-v1").into_valid(),
                value: ThreadContextValue::Inline(json!("只支持 macOS 26+")),
                expected_revision: None,
                model_use: ThreadContextModelUse::Allowed,
                evidence_refs: Vec::new(),
                written_by: local_user(),
            },
        ))
        .into_valid()
        .entry;
    let child_thread_id = ThreadId::parse("thread-memory-chain-child").into_valid();
    fixture
        .runtime
        .fork(&command(
            "branch-fork",
            &child_thread_id,
            ForkThreadContextCommand {
                session_id: fixture.session_id.clone(),
                parent_thread_id: fixture.thread_id.clone(),
                forked_by: local_user(),
            },
        ))
        .into_valid();
    fixture.index.rebuild().into_valid();
    let recalled_context_snapshot_ref = fixture
        .runtime
        .snapshot(&child_thread_id)
        .into_valid()
        .as_ref();

    let run_id = RunId::parse("run-branch-recall").into_valid();
    let turn_id = TurnId::parse("turn-branch-recall").into_valid();
    let recall = fixture
        .runtime
        .recall(
            &fixture.index,
            &command(
                "branch-recall",
                &child_thread_id,
                RecallThreadContextCommand {
                    session_id: fixture.session_id.clone(),
                    run_id: run_id.clone(),
                    turn_id: turn_id.clone(),
                    query: "macOS 平台约束".to_owned(),
                    principal: fixture.expert.clone(),
                    allowed_namespaces: vec!["project".to_owned()],
                    requirement: ThreadContextRecallRequirement::Required,
                    top_k: 5,
                    ranking_policy_ref: ResourceRef::parse("ranking-context-v1").into_valid(),
                    ranking_policy_hash: Sha256Digest::hash_bytes(b"ranking-context-v1"),
                },
            ),
        )
        .into_valid();
    assert_eq!(recall.decisions.len(), 1);
    assert!(matches!(
        recall.decisions[0].disposition,
        ThreadContextRecallDisposition::Adopted
    ));
    assert_eq!(
        recall.decisions[0].candidate.revision_ref,
        parent_entry.revision_ref
    );

    fixture
        .runtime
        .put(&command(
            "branch-unrelated-put-after-recall",
            &child_thread_id,
            PutThreadContextCommand {
                session_id: fixture.session_id.clone(),
                key: ThreadContextKey::new("project", "deadline").into_valid(),
                schema_ref: SchemaRef::parse("schema-project-deadline-v1").into_valid(),
                value: ThreadContextValue::Inline(json!("本月底")),
                expected_revision: None,
                model_use: ThreadContextModelUse::Allowed,
                evidence_refs: Vec::new(),
                written_by: local_user(),
            },
        ))
        .into_valid();

    let snapshot = fixture
        .runtime
        .assemble_recalled_model_context(&command(
            "branch-assemble",
            &child_thread_id,
            AssembleRecalledModelContextCommand {
                session_id: fixture.session_id.clone(),
                recall_id: recall.recall_id,
                model_call_ref: CallRef::parse("call-branch-recall").into_valid(),
                run_id,
                turn_id,
                run_snapshot_hash: Sha256Digest::hash_bytes(b"run-snapshot-branch-recall"),
                assembly_policy_ref: ResourceRef::parse("assembly-context-v1").into_valid(),
                assembly_policy_hash: Sha256Digest::hash_bytes(b"assembly-context-v1"),
                token_estimator_ref: ResourceRef::parse("unicode-estimator-v1").into_valid(),
                token_estimator_hash: Sha256Digest::hash_bytes(b"unicode-estimator-v1"),
                token_budget: 100,
                inputs: vec![model_input("分支的平台要求是什么")],
                tool_rounds: Vec::new(),
                assembled_by: fixture.expert.clone(),
            },
        ))
        .into_valid();
    assert_eq!(
        snapshot.thread_context_snapshot_ref,
        Some(recalled_context_snapshot_ref)
    );
    assert_eq!(snapshot.ordered_segments.len(), 1);
    assert_eq!(
        snapshot.ordered_segments[0].context_revision_ref,
        parent_entry.revision_ref
    );
}

#[test]
fn stale_or_incomplete_index_cannot_turn_old_memory_into_model_input() {
    let fixture = Fixture::new();
    let (source_revision_ref, _) = fixture.capture_source("平台要求 macOS 26+");
    let proposal = fixture
        .runtime
        .propose(&command(
            "stale-propose",
            &fixture.thread_id,
            CreateThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                kind: ThreadContextProposalKind::ExtractedPut,
                key: ThreadContextKey::new("project", "platform").into_valid(),
                schema_ref: SchemaRef::parse("schema-platform-v1").into_valid(),
                expected_revision: None,
                proposed_value: ThreadContextValue::Inline(json!("macOS 26+")),
                model_use: ThreadContextModelUse::Allowed,
                origin_source_revision_ref: source_revision_ref,
                origin_range: TextRange::new(0, 14, 14).into_valid(),
                evidence_refs: Vec::new(),
                extractor_resource_ref: ResourceRef::parse("extractor-v1").into_valid(),
                extractor_resource_hash: Sha256Digest::hash_bytes(b"extractor-v1"),
                proposed_by: fixture.expert.clone(),
            },
        ))
        .into_valid();
    fixture
        .runtime
        .accept_proposal(&command(
            "stale-accept",
            &fixture.thread_id,
            AcceptThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                proposal_id: proposal.proposal_id,
                accepted_by: local_user(),
            },
        ))
        .into_valid();
    fixture.index.rebuild().into_valid();

    fixture
        .runtime
        .put(&CommandEnvelope {
            request_id: RequestId::parse("request-stale-update").into_valid(),
            command_id: CommandId::parse("command-stale-update").into_valid(),
            idempotency_key: IdempotencyKey::parse("idempotency-stale-update").into_valid(),
            client_instance_id: ClientInstanceId::parse("client-memory-chain").into_valid(),
            scope: EventScope::Thread(fixture.thread_id.clone()),
            expected_scope_sequence: None,
            session_control_lease: None,
            payload: arcwise_contracts::PutThreadContextCommand {
                session_id: fixture.session_id.clone(),
                key: ThreadContextKey::new("project", "platform").into_valid(),
                schema_ref: SchemaRef::parse("schema-platform-v1").into_valid(),
                value: ThreadContextValue::Inline(json!("macOS 27+")),
                expected_revision: Some(1),
                model_use: ThreadContextModelUse::Allowed,
                evidence_refs: Vec::new(),
                written_by: local_user(),
            },
        })
        .into_valid();

    let optional = fixture
        .runtime
        .recall(
            &fixture.index,
            &command(
                "stale-optional",
                &fixture.thread_id,
                recall_command(&fixture, "macOS", ThreadContextRecallRequirement::Optional),
            ),
        )
        .into_valid();
    assert!(!optional.index_status.complete);
    assert!(optional.decisions.iter().all(|decision| matches!(
        &decision.disposition,
        ThreadContextRecallDisposition::Omitted { reason_code }
            if reason_code == "stale_revision" || reason_code == "index_incomplete"
    )));

    let required = fixture.runtime.recall(
        &fixture.index,
        &command(
            "stale-required",
            &fixture.thread_id,
            recall_command(&fixture, "macOS", ThreadContextRecallRequirement::Required),
        ),
    );
    assert!(matches!(
        required,
        Err(ThreadContextError::RecallIncomplete { .. })
    ));
    assert!(
        fixture
            .ledger
            .replay_all()
            .into_valid()
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ThreadContextRecallFailed { .. }))
    );
}

#[test]
fn background_reflection_can_only_create_a_rejectable_proposal() {
    let fixture = Fixture::new();
    let source_text = "项目约束可能已经过时";
    let (source_revision_ref, _) = fixture.capture_source(source_text);
    let proposal = fixture
        .runtime
        .propose(&command(
            "reflection-propose",
            &fixture.thread_id,
            CreateThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                kind: ThreadContextProposalKind::ReflectionReplace,
                key: ThreadContextKey::new("project", "constraint").into_valid(),
                schema_ref: SchemaRef::parse("schema-project-constraint-v1").into_valid(),
                expected_revision: None,
                proposed_value: ThreadContextValue::Inline(json!("建议复核项目约束")),
                model_use: ThreadContextModelUse::Allowed,
                origin_source_revision_ref: source_revision_ref,
                origin_range: TextRange::new(
                    0,
                    source_text.chars().count() as u64,
                    source_text.chars().count() as u64,
                )
                .into_valid(),
                evidence_refs: Vec::new(),
                extractor_resource_ref: ResourceRef::parse("reflection-worker-v1").into_valid(),
                extractor_resource_hash: Sha256Digest::hash_bytes(b"reflection-worker-v1"),
                proposed_by: fixture.expert.clone(),
            },
        ))
        .into_valid();
    assert!(
        fixture
            .runtime
            .snapshot(&fixture.thread_id)
            .into_valid()
            .entries
            .is_empty()
    );

    fixture
        .runtime
        .reject_proposal(&command(
            "reflection-reject",
            &fixture.thread_id,
            RejectThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                proposal_id: proposal.proposal_id.clone(),
                reason_code: "not_current".to_owned(),
                rejected_by: local_user(),
            },
        ))
        .into_valid();
    assert!(
        fixture
            .runtime
            .snapshot(&fixture.thread_id)
            .into_valid()
            .entries
            .is_empty()
    );
    assert!(
        fixture
            .ledger
            .replay_all()
            .into_valid()
            .iter()
            .any(|event| matches!(
                &event.event,
                DomainEvent::ThreadContextProposalRejected { proposal_id, .. }
                    if proposal_id == &proposal.proposal_id
            ))
    );
}

#[test]
fn ledger_rejects_forged_adoption_from_an_incomplete_index() {
    let fixture = Fixture::new();
    let source_text = "平台要求 macOS 26+";
    let (source_revision_ref, _) = fixture.capture_source(source_text);
    let proposal = fixture
        .runtime
        .propose(&command(
            "forged-propose",
            &fixture.thread_id,
            CreateThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                kind: ThreadContextProposalKind::ExtractedPut,
                key: ThreadContextKey::new("project", "platform").into_valid(),
                schema_ref: SchemaRef::parse("schema-platform-v1").into_valid(),
                expected_revision: None,
                proposed_value: ThreadContextValue::Inline(json!("macOS 26+")),
                model_use: ThreadContextModelUse::Allowed,
                origin_source_revision_ref: source_revision_ref,
                origin_range: TextRange::new(
                    0,
                    source_text.chars().count() as u64,
                    source_text.chars().count() as u64,
                )
                .into_valid(),
                evidence_refs: Vec::new(),
                extractor_resource_ref: ResourceRef::parse("extractor-v1").into_valid(),
                extractor_resource_hash: Sha256Digest::hash_bytes(b"extractor-v1"),
                proposed_by: fixture.expert.clone(),
            },
        ))
        .into_valid();
    let accepted = fixture
        .runtime
        .accept_proposal(&command(
            "forged-accept",
            &fixture.thread_id,
            AcceptThreadContextProposalCommand {
                session_id: fixture.session_id.clone(),
                proposal_id: proposal.proposal_id,
                accepted_by: local_user(),
            },
        ))
        .into_valid();
    let before = fixture.ledger.event_count().into_valid();
    let last_position = fixture
        .ledger
        .replay_all()
        .into_valid()
        .last()
        .into_valid()
        .commit_position;
    let run_id = RunId::parse("run-forged-recall").into_valid();
    let turn_id = TurnId::parse("turn-forged-recall").into_valid();
    let mut forged = ThreadContextRecallRecord {
        recall_id: ThreadContextRecallId::generate(),
        session_id: fixture.session_id.clone(),
        thread_id: fixture.thread_id.clone(),
        run_id: run_id.clone(),
        turn_id: turn_id.clone(),
        query_hash: Sha256Digest::hash_bytes(b"macOS"),
        principal: fixture.expert.clone(),
        allowed_namespaces: vec!["project".to_owned()],
        requirement: ThreadContextRecallRequirement::Optional,
        top_k: 1,
        ranking_policy_ref: ResourceRef::parse("ranking-v1").into_valid(),
        ranking_policy_hash: Sha256Digest::hash_bytes(b"ranking-v1"),
        index_status: ThreadContextIndexStatus {
            target_commit_position: Some(last_position),
            applied_commit_position: Some(
                CommitPosition::new(last_position.get().saturating_sub(1)).into_valid(),
            ),
            readiness: ThreadContextIndexReadiness::Lagging,
            complete: false,
            projection_version: 1,
            tokenizer_version: 1,
            state_hash: Sha256Digest::hash_bytes(b"forged-index-state"),
        },
        decisions: vec![ThreadContextRecallDecision {
            candidate: ThreadContextRecallCandidate {
                revision_ref: accepted.entry.revision_ref,
                value_hash: accepted.entry.value_hash,
                rank: 1,
                score_micros: 1_000_000,
            },
            disposition: ThreadContextRecallDisposition::Adopted,
        }],
        created_at: Timestamp::from_unix_millis(2),
        record_hash: Sha256Digest::hash_bytes(b"pending"),
    };
    forged.finalize_hash().into_valid();
    let result = fixture.ledger.commit_command(
        "test.forge_recall",
        "test-user",
        &command("forged-recall", &fixture.thread_id, json!({"forged": true})),
        vec![EventProposal {
            event_id: EventId::generate(),
            scope: EventScope::Thread(fixture.thread_id),
            run_id: Some(run_id),
            turn_id: Some(turn_id),
            payload_refs: Vec::new(),
            event: DomainEvent::ThreadContextRecallCompleted { record: forged },
            occurred_at: Timestamp::from_unix_millis(2),
        }],
    );
    assert!(matches!(
        result,
        Err(LedgerError::Memory(
            MemoryValidationError::IncompleteRecallAdopted(_)
        ))
    ));
    assert_eq!(fixture.ledger.event_count().into_valid(), before);
}

#[test]
fn ledger_rejects_a_model_call_that_forges_an_unknown_context_snapshot() {
    let fixture = Fixture::new();
    let before = fixture.ledger.event_count().into_valid();
    let result = fixture.ledger.commit_command(
        "test.forge_model_call",
        "runtime",
        &command(
            "forged-model-call",
            &fixture.thread_id,
            json!({"forged": true}),
        ),
        vec![EventProposal {
            event_id: EventId::generate(),
            scope: EventScope::Thread(fixture.thread_id),
            run_id: Some(RunId::parse("run-forged-model-call").into_valid()),
            turn_id: Some(TurnId::parse("turn-forged-model-call").into_valid()),
            payload_refs: Vec::new(),
            event: DomainEvent::ModelCallStarted {
                call_ref: CallRef::parse("call-forged-model-call").into_valid(),
                model_context_snapshot_id: ModelContextSnapshotId::parse(
                    "model-context-snapshot-forged",
                )
                .into_valid(),
                model_context_snapshot_hash: Sha256Digest::hash_bytes(b"forged"),
            },
            occurred_at: Timestamp::from_unix_millis(3),
        }],
    );
    assert!(matches!(
        result,
        Err(LedgerError::Memory(
            MemoryValidationError::ModelCallSnapshotUnknown(_)
        ))
    ));
    assert_eq!(fixture.ledger.event_count().into_valid(), before);
}

struct Fixture {
    ledger: Arc<SqliteLedger>,
    payloads: Arc<ProtectedPayloadStore<InMemoryKeyStore>>,
    runtime: ThreadContextRuntime<InMemoryKeyStore>,
    index: ThreadContextSearchIndex<InMemoryKeyStore>,
    session_id: SessionId,
    thread_id: ThreadId,
    expert: ActorRef,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().into_valid().keep();
        let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
        let payloads = Arc::new(
            ProtectedPayloadStore::new(
                directory,
                ledger.clone(),
                Arc::new(InMemoryKeyStore::new()),
            )
            .into_valid(),
        );
        let session_id = SessionId::parse("session-memory-chain").into_valid();
        let thread_id = ThreadId::parse("thread-memory-chain").into_valid();
        let expert = ActorRef::Model {
            resource_ref: "expert-memory-v1".to_owned(),
        };
        let policy = ThreadContextAccessPolicy::new(vec![ThreadContextNamespaceGrant {
            session_id: session_id.clone(),
            actor: expert.clone(),
            namespace: "project".to_owned(),
            capabilities: vec![
                ThreadContextCapability::Read,
                ThreadContextCapability::Extract,
                ThreadContextCapability::ModelUse,
            ],
        }])
        .into_valid();
        let runtime =
            ThreadContextRuntime::new_with_policy(ledger.clone(), payloads.clone(), policy);
        let index = ThreadContextSearchIndex::new(
            ledger.clone(),
            payloads.clone(),
            ThreadContextIndexKey::from_bytes([7_u8; 32]),
        );
        Self {
            ledger,
            payloads,
            runtime,
            index,
            session_id,
            thread_id,
            expert,
        }
    }

    fn capture_source(&self, text: &str) -> (SourceRevisionRef, LineageNodeId) {
        let payload = self
            .payloads
            .seal(
                &self.session_id,
                PayloadPurpose::Source,
                "text/plain; charset=utf-8",
                text.as_bytes(),
            )
            .into_valid();
        let source_revision_ref = SourceRevisionRef::generate();
        let node_id = LineageNodeId::generate();
        let node_event_id = EventId::generate();
        let node = LineageNode {
            node_id: node_id.clone(),
            kind: LineageNodeKind::CapturedSource,
            subject_ref: TraceRef::parse(source_revision_ref.as_str()).into_valid(),
            content_hash: payload.content_hash.clone(),
            content_code_point_length: Some(text.chars().count() as u64),
            schema_ref: None,
            producer_trace_event_id: None,
            created_by_event_id: node_event_id.clone(),
            created_at: Timestamp::from_unix_millis(1),
        };
        self.ledger
            .commit_command(
                "test.capture_source",
                "test-user",
                &command(
                    "capture",
                    &self.thread_id,
                    json!({"textHash": payload.content_hash}),
                ),
                vec![
                    EventProposal {
                        event_id: EventId::generate(),
                        scope: EventScope::Thread(self.thread_id.clone()),
                        run_id: None,
                        turn_id: None,
                        payload_refs: vec![payload.payload_ref.clone()],
                        event: DomainEvent::SourceCaptured {
                            source_revision_ref: source_revision_ref.clone(),
                            payload_ref: payload.payload_ref,
                            media_type: "text/plain; charset=utf-8".to_owned(),
                            content_hash: payload.content_hash,
                            content_code_point_length: text.chars().count() as u64,
                            captured_by: local_user(),
                        },
                        occurred_at: Timestamp::from_unix_millis(1),
                    },
                    EventProposal {
                        event_id: node_event_id,
                        scope: EventScope::Thread(self.thread_id.clone()),
                        run_id: None,
                        turn_id: None,
                        payload_refs: Vec::new(),
                        event: DomainEvent::LineageNodeCreated(node),
                        occurred_at: Timestamp::from_unix_millis(1),
                    },
                ],
            )
            .into_valid();
        (source_revision_ref, node_id)
    }
}

fn recall_command(
    fixture: &Fixture,
    query: &str,
    requirement: ThreadContextRecallRequirement,
) -> RecallThreadContextCommand {
    RecallThreadContextCommand {
        session_id: fixture.session_id.clone(),
        run_id: RunId::parse(format!("run-{query}-{requirement:?}")).into_valid(),
        turn_id: TurnId::parse(format!("turn-{query}-{requirement:?}")).into_valid(),
        query: query.to_owned(),
        principal: fixture.expert.clone(),
        allowed_namespaces: vec!["project".to_owned()],
        requirement,
        top_k: 5,
        ranking_policy_ref: ResourceRef::parse("ranking-context-v1").into_valid(),
        ranking_policy_hash: Sha256Digest::hash_bytes(b"ranking-context-v1"),
    }
}

fn code_point_range(content: &str, selected: &str) -> TextRange {
    let byte_start = content.find(selected).into_valid();
    let byte_end = byte_start + selected.len();
    TextRange::new(
        content[..byte_start].chars().count() as u64,
        content[..byte_end].chars().count() as u64,
        content.chars().count() as u64,
    )
    .into_valid()
}

fn model_input(content: &str) -> ModelInput {
    ModelInput {
        role: ModelInputRole::User,
        content: content.to_owned(),
        content_hash: Sha256Digest::hash_bytes(content.as_bytes()),
    }
}

fn command<T>(id: &str, thread_id: &ThreadId, payload: T) -> CommandEnvelope<T> {
    CommandEnvelope {
        request_id: RequestId::parse(format!("request-{id}")).into_valid(),
        command_id: CommandId::parse(format!("command-{id}")).into_valid(),
        idempotency_key: IdempotencyKey::parse(format!("idempotency-{id}")).into_valid(),
        client_instance_id: ClientInstanceId::parse("client-memory-chain").into_valid(),
        scope: EventScope::Thread(thread_id.clone()),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload,
    }
}

fn local_user() -> ActorRef {
    ActorRef::User {
        subject_id: "local-user".to_owned(),
    }
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: std::fmt::Debug> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => {
                eprintln!("expected valid result, got {error:?}");
                std::process::abort();
            }
        }
    }
}

impl<T> IntoValid<T> for Option<T> {
    fn into_valid(self) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("expected value");
                std::process::abort();
            }
        }
    }
}
