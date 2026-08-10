use arcwise_contracts::{
    ActorRef, DerivationEdge, DerivationEdgeId, DerivationRelation, DomainEvent, EventId,
    ExternalSideEffectStatus, LineageMapping, LineageNode, LineageNodeId, LineageNodeKind,
    LineageSelector, MessageId, RunId, RunSnapshot, RunStatus, RunTermination, RunTerminationKind,
    Sha256Digest, TextRange, ThreadId, Timestamp, TraceEventId, TraceRef, TurnId,
};
use arcwise_runtime::{LineageGraph, RunProjection};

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
