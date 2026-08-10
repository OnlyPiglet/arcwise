use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DerivationRelation, DomainEvent, ErrorCode,
    EventEnvelope, EventScope, IdempotencyKey, LineageNode, LineageNodeKind, LineageSelector,
    ModelDirective, ModelResponse, ModelUsage, RequestId, RunTerminationKind, SessionId,
    Sha256Digest, SubmitTextCommand, ThreadId, ToolEffectClass, ToolOutput,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger, ToolRegistry,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn one_tool_run_tracks_tool_result_and_calls_the_model_again() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-tool-intent".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "lookup".to_owned(),
                arguments: json!({"query": "arcwise"}),
            },
            usage: ModelUsage {
                input_tokens: 2,
                output_tokens: 2,
            },
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "tool-backed answer".to_owned(),
            },
            usage: ModelUsage {
                input_tokens: 4,
                output_tokens: 2,
            },
        }),
    ]));
    let tool = Arc::new(ScriptedTool::new(
        "lookup",
        json!({
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"],
            "additionalProperties": false
        }),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "source material"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry));

    let outcome = engine
        .submit_text(&submit_command("tool question"))
        .into_valid();

    assert_eq!(
        outcome.published_text.as_deref(),
        Some("tool-backed answer")
    );
    assert_eq!(provider.request_count(), 2);
    assert_eq!(tool.request_count(), 1);
    assert_eq!(
        outcome.termination.external_side_effect_status.state,
        arcwise_contracts::ExternalEffectState::NotApplicable
    );
    let events = ledger.replay(None, 200).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallStarted { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallCompleted { .. }))
            .count(),
        1
    );

    let user_hash = Sha256Digest::hash_bytes(b"tool question");
    let arguments = json!({"query": "arcwise"});
    let argument_hash = Sha256Digest::hash_bytes(&serde_json::to_vec(&arguments).into_valid());
    let intent = json!({"tool": "lookup", "arguments": arguments});
    let intent_hash = Sha256Digest::hash_bytes(&serde_json::to_vec(&intent).into_valid());
    let observation = json!({"result": "source material"});
    let observation_text = serde_json::to_string(&observation).into_valid();
    let observation_hash = Sha256Digest::hash_bytes(observation_text.as_bytes());
    let final_hash = Sha256Digest::hash_bytes(b"tool-backed answer");

    let (root_event, root) = node_for(&events, LineageNodeKind::CapturedSource, &user_hash);
    let (_, intent_node) = node_for(&events, LineageNodeKind::ModelGeneration, &intent_hash);
    let (_, observation_node) =
        node_for(&events, LineageNodeKind::ToolObservation, &observation_hash);
    let (_, final_generation) = node_for(&events, LineageNodeKind::ModelGeneration, &final_hash);
    let (_, deliverable) = node_for(&events, LineageNodeKind::DeliverableArtifact, &final_hash);

    assert_eq!(root.created_by_event_id, root_event.event_id);
    assert!(root.producer_trace_event_id.is_none());
    assert_eq!(root.content_code_point_length, Some(13));
    assert_tool_hashes(&events, &argument_hash, &observation_hash);
    assert_whole_edge(&events, intent_node, root);
    assert_whole_edge(&events, observation_node, intent_node);
    assert_whole_edge(&events, final_generation, observation_node);
    assert_whole_edge(&events, deliverable, final_generation);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RUN-002", "E2E-PROV-003"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn invalid_tool_arguments_fail_before_execution_and_never_publish() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-invalid-tool".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "lookup".to_owned(),
            arguments: json!({"wrong": true}),
        },
        usage: ModelUsage::default(),
    })]));
    let tool = Arc::new(ScriptedTool::new(
        "lookup",
        json!({
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"],
            "additionalProperties": false
        }),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "must not run"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry));

    let outcome = engine
        .submit_text(&submit_command("bad tool question"))
        .into_valid();

    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&ErrorCode::ToolArgumentInvalid)
    );
    assert_eq!(tool.request_count(), 0);
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    let events = ledger.replay(None, 200).into_valid();
    assert!(!events.iter().any(|event| matches!(
        event.event,
        DomainEvent::ToolAttemptStarted { .. }
            | DomainEvent::ToolCallCompleted { .. }
            | DomainEvent::ArtifactPublished { .. }
    )));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallFailed { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-FAIL-001"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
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

fn node_for<'a>(
    events: &'a [EventEnvelope],
    kind: LineageNodeKind,
    content_hash: &Sha256Digest,
) -> (&'a EventEnvelope, &'a LineageNode) {
    let found = events.iter().find_map(|event| match &event.event {
        DomainEvent::LineageNodeCreated(node)
            if node.kind == kind && &node.content_hash == content_hash =>
        {
            Some((event, node))
        }
        _ => None,
    });
    match found {
        Some(found) => found,
        None => {
            eprintln!("expected lineage node {kind:?} with hash {content_hash}");
            std::process::abort();
        }
    }
}

fn assert_whole_edge(events: &[EventEnvelope], child: &LineageNode, parent: &LineageNode) {
    let found = events.iter().find_map(|event| match &event.event {
        DomainEvent::DerivationEdgeCreated(edge)
            if edge.child_node_id == child.node_id && edge.parent_node_id == parent.node_id =>
        {
            Some((event, edge))
        }
        _ => None,
    });
    let (event, edge) = match found {
        Some(found) => found,
        None => {
            eprintln!(
                "expected lineage edge from {} to {}",
                child.node_id, parent.node_id
            );
            std::process::abort();
        }
    };
    assert_eq!(edge.created_by_event_id, event.event_id);
    assert_eq!(edge.relation, DerivationRelation::DerivedFrom);
    assert_eq!(
        edge.mappings.as_slice(),
        [arcwise_contracts::LineageMapping {
            child_selector: LineageSelector::Whole,
            parent_selector: LineageSelector::Whole,
        }]
    );
    assert_eq!(
        child.producer_trace_event_id.as_ref(),
        Some(&edge.producer_trace_event_id)
    );
}

fn assert_tool_hashes(
    events: &[EventEnvelope],
    expected_argument_hash: &Sha256Digest,
    expected_output_hash: &Sha256Digest,
) {
    let argument_hash = events.iter().find_map(|event| match &event.event {
        DomainEvent::ToolCallStarted { argument_hash, .. } => Some(argument_hash),
        _ => None,
    });
    let output_hash = events.iter().find_map(|event| match &event.event {
        DomainEvent::ToolCallCompleted { output_hash, .. } => Some(output_hash),
        _ => None,
    });
    assert_eq!(argument_hash, Some(expected_argument_hash));
    assert_eq!(output_hash, Some(expected_output_hash));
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
