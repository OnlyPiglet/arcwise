use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DerivationRelation, DomainEvent, ErrorCode,
    EventEnvelope, EventScope, ExternalEffectState, IdempotencyKey, LineageNode, LineageNodeKind,
    LineageSelector, ModelDirective, ModelResponse, ModelToolCall, ModelUsage, PayloadPurpose,
    PermissionDecision, RequestId, RunTerminationKind, SessionId, Sha256Digest, SubmitTextCommand,
    ThreadId, ToolEffectClass, ToolFailure, ToolOutput,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger,
    StaticToolPermissionPolicy, ToolRegistry,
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
            usage: ModelUsage::known(2, 2, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "tool-backed answer".to_owned(),
            },
            usage: ModelUsage::known(4, 2, 0),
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
    let requests = provider.recorded_requests().into_valid();
    assert_eq!(requests.len(), 2);
    assert_ne!(
        requests[0].model_context_snapshot_id,
        requests[1].model_context_snapshot_id
    );
    assert_eq!(tool.request_count(), 1);
    assert_eq!(
        outcome.termination.external_side_effect_status.state,
        arcwise_contracts::ExternalEffectState::NotApplicable
    );
    let events = ledger.replay(None, 200).into_valid();
    let snapshots = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ModelContextAssembled { snapshot } => Some(snapshot),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(snapshots.len(), 2);
    requests[0].validate_for_snapshot(snapshots[0]).into_valid();
    requests[1].validate_for_snapshot(snapshots[1]).into_valid();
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
fn one_model_response_executes_multiple_tool_calls_and_returns_all_results_together() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-tool-batch".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![
                    ModelToolCall {
                        provider_call_id: "provider-call-a".to_owned(),
                        tool_name: "lookup_alpha".to_owned(),
                        arguments: json!({"query": "alpha"}),
                    },
                    ModelToolCall {
                        provider_call_id: "provider-call-b".to_owned(),
                        tool_name: "lookup_beta".to_owned(),
                        arguments: json!({"query": "beta"}),
                    },
                ],
            },
            usage: ModelUsage::known(3, 4, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-batch-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "combined answer".to_owned(),
            },
            usage: ModelUsage::known(7, 2, 0),
        }),
    ]));
    let alpha = Arc::new(ScriptedTool::new(
        "lookup_alpha",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "alpha source"}),
        })],
    ));
    let beta = Arc::new(ScriptedTool::new(
        "lookup_beta",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "beta source"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(alpha.clone()).into_valid();
    registry.register(beta.clone()).into_valid();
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
        .submit_text(&submit_command("compare alpha and beta"))
        .into_valid();

    assert_eq!(outcome.published_text.as_deref(), Some("combined answer"));
    assert_eq!(provider.request_count(), 2);
    assert_eq!(alpha.request_count(), 1);
    assert_eq!(beta.request_count(), 1);
    assert_eq!(outcome.tool_results.len(), 2);
    assert_eq!(outcome.tool_results[0].tool_name, "lookup_alpha");
    assert_eq!(outcome.tool_results[1].tool_name, "lookup_beta");
    assert_ne!(
        outcome.tool_results[0].call_ref,
        outcome.tool_results[1].call_ref
    );
    let requests = provider.recorded_requests().into_valid();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].tool_rounds.is_empty());
    assert_eq!(requests[1].tool_rounds.len(), 1);
    assert_eq!(requests[1].tool_rounds[0].results.len(), 2);
    assert_eq!(
        requests[1].tool_rounds[0].results[0].provider_call_id,
        "provider-call-a"
    );
    assert_eq!(
        requests[1].tool_rounds[0].results[1].provider_call_id,
        "provider-call-b"
    );
    assert_eq!(
        requests[1].tool_rounds[0].results[0].content,
        r#"{"result":"alpha source"}"#
    );
    assert_eq!(
        requests[1].tool_rounds[0].results[1].content,
        r#"{"result":"beta source"}"#
    );
    let events = ledger.replay(None, 300).into_valid();
    let provider_ids: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallStarted {
                provider_call_id, ..
            } => Some(provider_call_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(provider_ids, ["provider-call-a", "provider-call-b"]);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallCompleted { .. }))
            .count(),
        2
    );
    for event in &events {
        if let DomainEvent::ToolCallStarted {
            model_call_ref,
            argument_payload_ref,
            argument_hash,
            ..
        } = &event.event
        {
            assert!(model_call_ref.is_some());
            let payload_ref = match argument_payload_ref.as_ref() {
                Some(payload_ref) => payload_ref,
                None => abort_with("Tool call argument payload is missing"),
            };
            assert!(event.payload_refs.contains(payload_ref));
            let descriptor = match ledger.payload_descriptor(payload_ref).into_valid() {
                Some(descriptor) => descriptor,
                None => abort_with("Tool call argument descriptor is missing"),
            };
            assert_eq!(descriptor.purpose, PayloadPurpose::ToolIntent);
            assert_eq!(&descriptor.content_hash, argument_hash);
        }
    }
    evidence_support::write_runtime_domain_evidence(
        &["E2E-TOOL-001"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn model_can_request_tools_across_multiple_rounds_with_complete_history_and_lineage() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-round-one".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![ModelToolCall {
                    provider_call_id: "provider-call-round-one".to_owned(),
                    tool_name: "lookup_alpha".to_owned(),
                    arguments: json!({"query": "alpha"}),
                }],
            },
            usage: ModelUsage::known(3, 2, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-round-two".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![ModelToolCall {
                    provider_call_id: "provider-call-round-two".to_owned(),
                    tool_name: "lookup_beta".to_owned(),
                    arguments: json!({"query": "beta"}),
                }],
            },
            usage: ModelUsage::known(5, 2, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-multi-round-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "multi-round answer".to_owned(),
            },
            usage: ModelUsage::known(7, 2, 0),
        }),
    ]));
    let alpha = Arc::new(ScriptedTool::new(
        "lookup_alpha",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "alpha source"}),
        })],
    ));
    let beta = Arc::new(ScriptedTool::new(
        "lookup_beta",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "beta source"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(alpha.clone()).into_valid();
    registry.register(beta.clone()).into_valid();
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
        .submit_text(&submit_command("research alpha, then beta"))
        .into_valid();

    assert_eq!(
        outcome.published_text.as_deref(),
        Some("multi-round answer")
    );
    assert_eq!(provider.request_count(), 3);
    assert_eq!(alpha.request_count(), 1);
    assert_eq!(beta.request_count(), 1);
    assert_eq!(outcome.tool_results.len(), 2);
    let requests = provider.recorded_requests().into_valid();
    assert!(requests[0].tool_rounds.is_empty());
    assert_eq!(requests[1].tool_rounds.len(), 1);
    assert_eq!(requests[1].tool_rounds[0].results.len(), 1);
    assert_eq!(requests[2].tool_rounds.len(), 2);
    assert_eq!(requests[2].tool_rounds[0].results.len(), 1);
    assert_eq!(requests[2].tool_rounds[1].results.len(), 1);
    assert_eq!(
        requests[2].tool_rounds[0].results[0].provider_call_id,
        "provider-call-round-one"
    );
    assert_eq!(
        requests[2].tool_rounds[1].results[0].provider_call_id,
        "provider-call-round-two"
    );

    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ModelCallCompleted { .. }))
            .count(),
        3
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallCompleted { .. }))
            .count(),
        2
    );
    let final_hash = Sha256Digest::hash_bytes(b"multi-round answer");
    let (_, final_generation) = node_for(&events, LineageNodeKind::ModelGeneration, &final_hash);
    let observation_nodes: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::LineageNodeCreated(node)
                if node.kind == LineageNodeKind::ToolObservation =>
            {
                Some(node)
            }
            _ => None,
        })
        .collect();
    assert_eq!(observation_nodes.len(), 2);
    for observation in observation_nodes {
        assert!(lineage_reaches(
            &events,
            &final_generation.node_id,
            &observation.node_id
        ));
    }
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RUN-002", "E2E-TOOL-001", "E2E-PROV-003"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn invalid_call_in_a_multi_tool_response_prevents_every_tool_dispatch() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-invalid-batch".to_owned(),
        directive: ModelDirective::ToolCalls {
            calls: vec![
                ModelToolCall {
                    provider_call_id: "provider-valid".to_owned(),
                    tool_name: "lookup_alpha".to_owned(),
                    arguments: json!({"query": "alpha"}),
                },
                ModelToolCall {
                    provider_call_id: "provider-invalid".to_owned(),
                    tool_name: "lookup_beta".to_owned(),
                    arguments: json!({"wrong": true}),
                },
            ],
        },
        usage: ModelUsage::default(),
    })]));
    let alpha = Arc::new(ScriptedTool::new(
        "lookup_alpha",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "must not run"}),
        })],
    ));
    let beta = Arc::new(ScriptedTool::new(
        "lookup_beta",
        object_query_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "must not run"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(alpha.clone()).into_valid();
    registry.register(beta.clone()).into_valid();
    let engine = Engine::new(
        ledger,
        payloads,
        provider,
        b"policy".to_vec(),
        Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
    )
    .with_tools(Arc::new(registry));

    let outcome = engine
        .submit_text(&submit_command("invalid batch"))
        .into_valid();

    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&ErrorCode::ToolArgumentInvalid)
    );
    assert_eq!(alpha.request_count(), 0);
    assert_eq!(beta.request_count(), 0);
    assert!(outcome.published_text.is_none());
}

#[test]
fn second_tool_failure_retains_the_first_tools_applied_effect() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-partial-batch-failure".to_owned(),
        directive: ModelDirective::ToolCalls {
            calls: vec![
                ModelToolCall {
                    provider_call_id: "provider-applied".to_owned(),
                    tool_name: "write_alpha".to_owned(),
                    arguments: json!({"query": "alpha"}),
                },
                ModelToolCall {
                    provider_call_id: "provider-failed".to_owned(),
                    tool_name: "write_beta".to_owned(),
                    arguments: json!({"query": "beta"}),
                },
            ],
        },
        usage: ModelUsage::default(),
    })]));
    let alpha = Arc::new(ScriptedTool::new(
        "write_alpha",
        object_query_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "alpha"}),
        })],
    ));
    let beta = Arc::new(ScriptedTool::new(
        "write_beta",
        object_query_schema(),
        ToolEffectClass::LocalMutation,
        vec![Err(ToolFailure {
            stable_code: "WRITE_BETA_REJECTED".to_owned(),
            safe_summary: "the second write was rejected".to_owned(),
            external_effect_state: ExternalEffectState::KnownNotApplied,
            retryable: false,
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(alpha.clone()).into_valid();
    registry.register(beta.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(StaticToolPermissionPolicy::new(
        PermissionDecision::Allow,
    )));

    let outcome = engine
        .submit_text(&submit_command("partially failing batch"))
        .into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(alpha.request_count(), 1);
    assert_eq!(beta.request_count(), 1);
    assert_eq!(
        outcome.termination.external_side_effect_status.state,
        ExternalEffectState::Applied
    );
    assert_eq!(
        outcome
            .termination
            .external_side_effect_status
            .reason_code
            .as_deref(),
        Some("MULTIPLE_TOOL_CALLS")
    );
    let events = ledger.replay(None, 400).into_valid();
    let tool_call_refs: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallStarted { call_ref, .. } => Some(call_ref),
            _ => None,
        })
        .collect();
    assert_eq!(tool_call_refs.len(), 2);
    assert!(
        tool_call_refs
            .iter()
            .all(|call_ref| outcome.termination.affected_call_refs.contains(call_ref))
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-TOOL-001"],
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

fn object_query_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {"query": {"type": "string"}},
        "required": ["query"],
        "additionalProperties": false
    })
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

fn lineage_reaches(
    events: &[EventEnvelope],
    child: &arcwise_contracts::LineageNodeId,
    ancestor: &arcwise_contracts::LineageNodeId,
) -> bool {
    if child == ancestor {
        return true;
    }
    events.iter().any(|event| match &event.event {
        DomainEvent::DerivationEdgeCreated(edge) if &edge.child_node_id == child => {
            lineage_reaches(events, &edge.parent_node_id, ancestor)
        }
        _ => false,
    })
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

fn abort_with(message: &str) -> ! {
    eprintln!("{message}");
    std::process::abort();
}
