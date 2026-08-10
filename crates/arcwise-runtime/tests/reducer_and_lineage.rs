use arcwise_contracts::{
    ActorRef, ClientInstanceId, CommandEnvelope, CommandId, DerivationEdge, DerivationEdgeId,
    DerivationRelation, DomainEvent, EventId, EventScope, ExternalSideEffectStatus, IdempotencyKey,
    LineageMapping, LineageNode, LineageNodeId, LineageNodeKind, LineageSelector, MessageId,
    RequestId, RunId, RunSnapshot, RunStatus, RunTermination, RunTerminationKind, Sha256Digest,
    TextRange, ThreadId, Timestamp, TraceEventId, TraceRef, TurnId,
};
use arcwise_runtime::{
    EventProposal, LedgerError, LineageError, LineageGraph, RunProjection, SqliteLedger,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn lineage_batches_are_atomic_when_a_parent_is_unknown() {
    let mut graph = LineageGraph::default();
    let root = node("root", LineageNodeKind::CapturedSource, 5);
    graph.apply_batch(vec![root], Vec::new()).into_valid();

    let child = node("child", LineageNodeKind::ModelGeneration, 5);
    let edge = edge("edge-1", "child", "missing", LineageSelector::Whole);
    let before = graph.node_count();

    assert!(graph.apply_batch(vec![child], vec![edge]).is_err());
    assert_eq!(graph.node_count(), before);
    assert!(!graph.contains_node(&LineageNodeId::parse("child").into_valid()));
}

#[test]
fn lineage_batches_reject_cycles() {
    let mut graph = LineageGraph::default();
    let left = node("left", LineageNodeKind::ModelGeneration, 5);
    let right = node("right", LineageNodeKind::ToolObservation, 5);
    let left_to_right = edge("edge-left", "left", "right", LineageSelector::Whole);
    let right_to_left = edge("edge-right", "right", "left", LineageSelector::Whole);

    assert!(
        graph
            .apply_batch(vec![left, right], vec![left_to_right, right_to_left])
            .is_err()
    );
    assert_eq!(graph.node_count(), 0);
}

#[test]
fn canonical_ledger_rejects_every_invalid_lineage_batch_without_partial_events() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    commit_valid_root(&ledger);
    let records = vec![
        assert_lineage_commit_rejected(
            &ledger,
            "unknown_parent",
            vec![
                lineage_proposal(node("unknown-child", LineageNodeKind::ModelGeneration, 5)),
                lineage_edge_proposal(edge(
                    "unknown-edge",
                    "unknown-child",
                    "missing-parent",
                    LineageSelector::Whole,
                )),
            ],
            |error| matches!(error, LineageError::UnknownParent(_)),
        ),
        assert_lineage_commit_rejected(
            &ledger,
            "future_parent",
            vec![
                lineage_proposal(node("future-child", LineageNodeKind::ModelGeneration, 5)),
                lineage_edge_proposal(edge(
                    "future-edge",
                    "future-child",
                    "future-parent",
                    LineageSelector::Whole,
                )),
                lineage_proposal(node("future-parent", LineageNodeKind::CapturedSource, 5)),
            ],
            |error| matches!(error, LineageError::UnknownParent(_)),
        ),
        assert_lineage_commit_rejected(
            &ledger,
            "self_edge",
            vec![lineage_edge_proposal(edge(
                "self-edge",
                "canonical-root",
                "canonical-root",
                LineageSelector::Whole,
            ))],
            |error| matches!(error, LineageError::SelfEdge(_)),
        ),
        assert_lineage_commit_rejected(
            &ledger,
            "cycle",
            vec![
                lineage_proposal(node("cycle-left", LineageNodeKind::ModelGeneration, 5)),
                lineage_proposal(node("cycle-right", LineageNodeKind::ToolObservation, 5)),
                lineage_edge_proposal(edge(
                    "cycle-left-edge",
                    "cycle-left",
                    "cycle-right",
                    LineageSelector::Whole,
                )),
                lineage_edge_proposal(edge(
                    "cycle-right-edge",
                    "cycle-right",
                    "cycle-left",
                    LineageSelector::Whole,
                )),
            ],
            |error| matches!(error, LineageError::Cycle(_)),
        ),
        assert_lineage_commit_rejected(
            &ledger,
            "invalid_root",
            vec![lineage_proposal(node(
                "invalid-root",
                LineageNodeKind::DeliverableArtifact,
                5,
            ))],
            |error| matches!(error, LineageError::InvalidRoot(_)),
        ),
    ];

    let events = ledger.replay(None, 20).into_valid();
    assert_eq!(events.len(), 1);
    let mut graph = LineageGraph::default();
    graph.apply_event_batch(&events).into_valid();
    assert_eq!(graph.node_count(), 1);
    assert!(
        graph
            .validate_publication(&LineageNodeId::parse("invalid-root").into_valid())
            .is_err()
    );
    evidence_support::write_non_run_validation_evidence(&["E2E-PROV-004"], &events, &records)
        .into_valid();
}

#[test]
fn publication_requires_complete_output_range_coverage_and_root_closure() {
    let mut graph = LineageGraph::default();
    let root = node("root", LineageNodeKind::CapturedSource, 5);
    let generated = node("generated", LineageNodeKind::ModelGeneration, 5);
    let deliverable = node("deliverable", LineageNodeKind::DeliverableArtifact, 5);
    let generated_edge = edge(
        "edge-generated",
        "generated",
        "root",
        LineageSelector::Whole,
    );
    let partial_edge = edge(
        "edge-deliverable",
        "deliverable",
        "generated",
        LineageSelector::Text(TextRange::new(0, 3, 5).into_valid()),
    );
    graph
        .apply_batch(
            vec![root, generated, deliverable],
            vec![generated_edge, partial_edge],
        )
        .into_valid();

    let deliverable_id = LineageNodeId::parse("deliverable").into_valid();
    assert!(graph.validate_publication(&deliverable_id).is_err());

    let complete = edge(
        "edge-complete",
        "deliverable",
        "generated",
        LineageSelector::Text(TextRange::new(3, 5, 5).into_valid()),
    );
    graph.apply_batch(Vec::new(), vec![complete]).into_valid();
    assert!(graph.validate_publication(&deliverable_id).is_ok());
}

#[test]
fn a_run_projection_accepts_exactly_one_termination() {
    let run_id = RunId::parse("run-1").into_valid();
    let thread_id = ThreadId::parse("thread-1").into_valid();
    let turn_id = TurnId::parse("turn-1").into_valid();
    let mut projection = RunProjection::new(run_id, thread_id, turn_id);
    let snapshot_hash = Sha256Digest::hash_bytes(b"snapshot");

    projection
        .fold(&DomainEvent::RunStarted { snapshot_hash })
        .into_valid();
    projection
        .fold(&DomainEvent::RunTerminated(normal_termination()))
        .into_valid();

    assert_eq!(projection.status(), RunStatus::Completed);
    assert!(
        projection
            .fold(&DomainEvent::RunTerminated(normal_termination()))
            .is_err()
    );
    assert_eq!(projection.termination_count(), 1);
}

#[test]
fn a_run_projection_rejects_snapshot_activation_hash_mismatch() {
    let run_id = RunId::parse("run-snapshot").into_valid();
    let mut projection = RunProjection::new(
        run_id,
        ThreadId::parse("thread-snapshot").into_valid(),
        TurnId::parse("turn-snapshot").into_valid(),
    );
    let snapshot = RunSnapshot {
        snapshot_version: 1,
        base_agent_policy_hash: Sha256Digest::hash_bytes(b"policy"),
        input_message_id: MessageId::parse("message-snapshot").into_valid(),
        input_content_hash: Sha256Digest::hash_bytes(b"input"),
        budgets: arcwise_contracts::ResolvedRunBudgets::unlimited(),
        retry_policy: arcwise_contracts::ResolvedRetryPolicy::no_retries(),
        continuation: None,
    };
    let snapshot_hash = snapshot.digest().into_valid();
    projection
        .fold(&DomainEvent::RunSnapshotResolved {
            snapshot,
            snapshot_hash,
        })
        .into_valid();

    assert!(
        projection
            .fold(&DomainEvent::RunStarted {
                snapshot_hash: Sha256Digest::hash_bytes(b"different"),
            })
            .is_err()
    );
    assert_eq!(projection.status(), RunStatus::Queued);
}

fn node(id: &str, kind: LineageNodeKind, length: u64) -> LineageNode {
    LineageNode {
        node_id: LineageNodeId::parse(id).into_valid(),
        kind,
        subject_ref: TraceRef::parse(format!("subject-{id}")).into_valid(),
        content_hash: Sha256Digest::hash_bytes(id.as_bytes()),
        content_code_point_length: Some(length),
        schema_ref: None,
        producer_trace_event_id: Some(TraceEventId::parse(format!("trace-{id}")).into_valid()),
        created_by_event_id: EventId::parse(format!("event-{id}")).into_valid(),
        created_at: Timestamp::from_unix_millis(1),
    }
}

fn edge(id: &str, child: &str, parent: &str, child_selector: LineageSelector) -> DerivationEdge {
    DerivationEdge {
        edge_id: DerivationEdgeId::parse(id).into_valid(),
        child_node_id: LineageNodeId::parse(child).into_valid(),
        parent_node_id: LineageNodeId::parse(parent).into_valid(),
        relation: DerivationRelation::DerivedFrom,
        mappings: vec![LineageMapping {
            child_selector,
            parent_selector: LineageSelector::Whole,
        }],
        producer_trace_event_id: TraceEventId::parse(format!("trace-{id}")).into_valid(),
        created_by_event_id: EventId::parse(format!("event-{id}")).into_valid(),
    }
}

fn lineage_proposal(node: LineageNode) -> EventProposal {
    EventProposal {
        event_id: node.created_by_event_id.clone(),
        scope: EventScope::Thread(ThreadId::parse("thread-lineage-validation").into_valid()),
        run_id: None,
        turn_id: None,
        payload_refs: Vec::new(),
        event: DomainEvent::LineageNodeCreated(node),
        occurred_at: Timestamp::from_unix_millis(2),
    }
}

fn lineage_edge_proposal(edge: DerivationEdge) -> EventProposal {
    EventProposal {
        event_id: edge.created_by_event_id.clone(),
        scope: EventScope::Thread(ThreadId::parse("thread-lineage-validation").into_valid()),
        run_id: None,
        turn_id: None,
        payload_refs: Vec::new(),
        event: DomainEvent::DerivationEdgeCreated(edge),
        occurred_at: Timestamp::from_unix_millis(2),
    }
}

fn assert_lineage_commit_rejected(
    ledger: &SqliteLedger,
    check_id: &str,
    proposals: Vec<EventProposal>,
    expected: impl FnOnce(&LineageError) -> bool,
) -> evidence_support::ValidationEvidenceRecord {
    let before_event_count = ledger.event_count().into_valid();
    let command = CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-lineage-validation").into_valid()),
        expected_scope_sequence: Some(before_event_count),
        session_control_lease: None,
        payload: json!({"operation": "invalid-lineage-fixture"}),
    };

    let error = match ledger.commit_command("lineage.test", "runtime", &command, proposals) {
        Ok(_) => {
            eprintln!("invalid lineage batch unexpectedly committed");
            std::process::abort();
        }
        Err(error) => error,
    };
    assert!(matches!(&error, LedgerError::Lineage(error) if expected(error)));
    let after_event_count = ledger.event_count().into_valid();
    assert_eq!(after_event_count, before_event_count);
    assert!(
        ledger
            .existing_command_receipt("lineage.test", "runtime", &command)
            .into_valid()
            .is_none()
    );
    evidence_support::ValidationEvidenceRecord {
        check_id: check_id.to_owned(),
        stable_code: lineage_stable_code(&error).to_owned(),
        before_event_count,
        after_event_count,
    }
}

fn commit_valid_root(ledger: &SqliteLedger) {
    let command = CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-lineage-validation").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: json!({"operation": "valid-lineage-root"}),
    };
    ledger
        .commit_command(
            "lineage.test",
            "runtime",
            &command,
            vec![lineage_proposal(node(
                "canonical-root",
                LineageNodeKind::CapturedSource,
                5,
            ))],
        )
        .into_valid();
}

fn lineage_stable_code(error: &LedgerError) -> &'static str {
    match error {
        LedgerError::Lineage(LineageError::UnknownParent(_)) => "LINEAGE_UNKNOWN_PARENT",
        LedgerError::Lineage(LineageError::SelfEdge(_)) => "LINEAGE_SELF_EDGE",
        LedgerError::Lineage(LineageError::Cycle(_)) => "LINEAGE_CYCLE",
        LedgerError::Lineage(LineageError::InvalidRoot(_)) => "LINEAGE_INVALID_ROOT",
        _ => "LINEAGE_UNEXPECTED_ERROR",
    }
}

fn normal_termination() -> RunTermination {
    RunTermination {
        kind: RunTerminationKind::NormalCompletion,
        terminal_status: RunStatus::Completed,
        initiator: ActorRef::Runtime,
        requested_at: None,
        effective_at: Timestamp::from_unix_millis(3),
        last_committed_event_id: EventId::parse("event-terminal").into_valid(),
        last_checkpoint_ref: None,
        error_ref: None,
        affected_call_refs: Vec::new(),
        partial_artifact_refs: Vec::new(),
        external_side_effect_status: ExternalSideEffectStatus::none(Timestamp::from_unix_millis(3)),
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
