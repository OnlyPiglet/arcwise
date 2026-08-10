use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DerivationEdge, DomainEvent, ErrorCode,
    EventEnvelope, EventScope, IdempotencyKey, LineageNode, LineageNodeId, ModelDirective,
    ModelResponse, ModelUsage, RequestId, RunTerminationKind, SessionId, SubmitTextCommand,
    ThreadId,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, InMemoryKeyStore, LineageError, ProtectedPayloadStore, PublicationValidator,
    SqliteLedger,
};

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn unknown_origin_rejects_publication_and_closes_the_run_once() {
    let error = LineageError::UnknownParent(
        LineageNodeId::parse("lineage-node-missing-origin").into_valid(),
    );

    let (outcome, events, diagnostics) = rejected_publication(error);

    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::ProvenanceRejected
    );
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&ErrorCode::LineageUnknownParent)
    );
    assert_rejected_without_artifact(&events);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-PROV-001"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn origin_coverage_gap_rejects_partial_deliverable_and_closes_the_run_once() {
    let error = LineageError::CoverageGap {
        node_id: LineageNodeId::parse("lineage-node-partial-output").into_valid(),
        start: 2,
        end: 4,
    };

    let (outcome, events, diagnostics) = rejected_publication(error);

    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::ProvenanceRejected
    );
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&ErrorCode::ProvenanceCoverageGap)
    );
    assert_rejected_without_artifact(&events);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-PROV-002"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

fn rejected_publication(
    error: LineageError,
) -> (
    arcwise_runtime::RunOutcome,
    Vec<EventEnvelope>,
    Arc<arcwise_runtime::DiagnosticStore>,
) {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-provenance".to_owned(),
        directive: ModelDirective::FinalText {
            content: "must not publish".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_publication_validator(Arc::new(RejectPublication { error }));

    let outcome = engine
        .submit_text(&submit_command("provenance test"))
        .into_valid();
    let events = ledger.replay(None, 200).into_valid();
    (outcome, events, diagnostics)
}

fn assert_rejected_without_artifact(events: &[EventEnvelope]) {
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ModelCallCompleted { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ProvenanceRejected { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::RunTerminated(_)))
            .count(),
        1
    );
    assert!(!events.iter().any(|event| matches!(
        event.event,
        DomainEvent::ArtifactSealed { .. }
            | DomainEvent::ArtifactValidated { .. }
            | DomainEvent::ArtifactPublished { .. }
    )));
}

#[derive(Debug)]
struct RejectPublication {
    error: LineageError,
}

impl PublicationValidator for RejectPublication {
    fn validate(
        &self,
        _nodes: &[LineageNode],
        _edges: &[DerivationEdge],
        _deliverable_node_id: &LineageNodeId,
    ) -> Result<(), LineageError> {
        Err(self.error.clone())
    }
}

fn submit_command(text: &str) -> CommandEnvelope<SubmitTextCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::generate()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: SessionId::generate(),
            text: text.to_owned(),
        },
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
