use std::sync::Arc;

use arcwise_contracts::{
    ActorRef, ClientInstanceId, CommandEnvelope, CommandId, DiagnosticQuery, DiagnosticStatus,
    DomainEvent, EventScope, IdempotencyKey, InteractionResponse, InteractionState, ModelDirective,
    ModelResponse, ModelToolCall, ModelUsage, PermissionAccess, PermissionDecision, PermissionRisk,
    PermissionScopeKind, PermissionTarget, PermissionTargetSource, RequestId,
    RespondInteractionCommand, RunStatus, RunTerminationKind, SessionId, Sha256Digest,
    StopRunCommand, SubmitTextCommand, ThreadId, ToolEffectClass, ToolOutput,
    ToolPermissionRequirement,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, EngineError, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger,
    ToolPermissionPolicy, ToolPermissionPolicyError, ToolPermissionRequest, ToolRegistry,
    build_projection,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn mutating_tool_waits_durably_and_resumes_the_same_run_once_after_restart() {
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
            provider_request_id: "permission-tool-intent".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "write_note".to_owned(),
                arguments: json!({"text": "memory"}),
            },
            usage: ModelUsage::known(2, 1, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "permission-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "saved".to_owned(),
            },
            usage: ModelUsage::known(2, 1, 0),
        }),
    ]));
    let tool = Arc::new(ScriptedTool::new(
        "write_note",
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
            "additionalProperties": false
        }),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let tools = Arc::new(registry);
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("save this note");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools.clone());

    let pending_error = first_engine.submit_text(&submit).into_error();
    let (run_id, interaction_id) = match pending_error {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    assert_eq!(provider.request_count(), 1);
    assert_eq!(tool.request_count(), 0);

    let pending = first_engine.pending_interactions().into_valid();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].interaction.run_id, run_id);
    assert_eq!(pending[0].interaction.interaction_id, interaction_id);
    assert!(matches!(pending[0].state, InteractionState::Pending));
    let request_hash = pending[0].interaction.request_hash.clone();
    let events_before_restart = ledger.replay(None, 500).into_valid();
    assert!(
        events_before_restart
            .iter()
            .any(|event| matches!(event.event, DomainEvent::InteractionRequested { .. }))
    );
    assert!(
        !events_before_restart
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
    );
    let projection = build_projection(&events_before_restart).into_valid();
    assert_eq!(projection.interactions.len(), 1);
    assert_eq!(projection.runs[0].status, RunStatus::WaitingForUserApproval);

    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools);
    assert!(reopened.recover_incomplete_runs().into_valid().is_empty());
    let response = respond_command(&submit, interaction_id.clone(), request_hash);
    let outcome = reopened.respond_interaction(&response).into_valid();
    assert_eq!(outcome.run_id, run_id);
    assert_eq!(outcome.published_text.as_deref(), Some("saved"));
    assert_eq!(tool.request_count(), 1);
    assert_eq!(provider.request_count(), 2);

    let duplicate = reopened.respond_interaction(&response).into_valid();
    assert_eq!(duplicate.run_id, run_id);
    assert_eq!(tool.request_count(), 1);
    assert_eq!(provider.request_count(), 2);
    let second_response = respond_command(
        &submit,
        interaction_id.clone(),
        response.payload.request_hash.clone(),
    );
    assert!(matches!(
        reopened.respond_interaction(&second_response),
        Err(EngineError::InteractionAlreadyConsumed(id)) if id == interaction_id
    ));
    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::InteractionResponded { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-001"],
        &events,
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn resource_permission_targets_are_persisted_and_survive_restart() {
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
            provider_request_id: "resource-permission-intent".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "scoped.inspect".to_owned(),
                arguments: json!({
                    "paths": ["src/lib.rs", "Cargo.toml"],
                    "endpoint": "https://example.test/api"
                }),
            },
            usage: ModelUsage::known(2, 1, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "resource-permission-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "inspected".to_owned(),
            },
            usage: ModelUsage::known(2, 1, 0),
        }),
    ]));
    let tool = Arc::new(
        ScriptedTool::new(
            "scoped.inspect",
            scoped_argument_schema(),
            ToolEffectClass::ReadOnly,
            vec![Ok(ToolOutput {
                content: json!({"inspected": true}),
            })],
        )
        .with_permission_requirements(scoped_permission_requirements()),
    );
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let tools = Arc::new(registry);
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("inspect exact resources");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools.clone());

    let (run_id, interaction_id) = match first_engine.submit_text(&submit).into_error() {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected resource approval, got {other}")),
    };
    let pending = first_engine.pending_interactions().into_valid().remove(0);
    assert_eq!(pending.interaction.permission_scopes.len(), 1);
    assert_eq!(
        pending.interaction.permission_scopes[0].targets,
        scoped_permission_targets()
    );
    let events_before_restart = ledger.replay(None, 500).into_valid();
    let recorded_targets = events_before_restart
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::InteractionRequested { interaction, .. }
                if interaction.interaction_id == interaction_id =>
            {
                interaction
                    .permission_scopes
                    .first()
                    .map(|scope| scope.targets.clone())
            }
            _ => None,
        });
    assert_eq!(recorded_targets, Some(scoped_permission_targets()));
    assert_eq!(tool.request_count(), 0);

    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools);
    assert!(reopened.recover_incomplete_runs().into_valid().is_empty());
    let response = respond_command(&submit, interaction_id, pending.interaction.request_hash);
    let outcome = reopened.respond_interaction(&response).into_valid();
    assert_eq!(outcome.published_text.as_deref(), Some("inspected"));
    assert_eq!(tool.request_count(), 1);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-001"],
        &ledger.replay(None, 600).into_valid(),
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn second_tool_round_approval_recovers_prior_round_history_after_restart() {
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
            provider_request_id: "multi-round-read".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![ModelToolCall {
                    provider_call_id: "multi-round-read-call".to_owned(),
                    tool_name: "lookup".to_owned(),
                    arguments: json!({"text": "source"}),
                }],
            },
            usage: ModelUsage::known(2, 1, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "multi-round-write".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![ModelToolCall {
                    provider_call_id: "multi-round-write-call".to_owned(),
                    tool_name: "write_note".to_owned(),
                    arguments: json!({"text": "adopted source"}),
                }],
            },
            usage: ModelUsage::known(3, 1, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "multi-round-approved-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "saved after two rounds".to_owned(),
            },
            usage: ModelUsage::known(4, 1, 0),
        }),
    ]));
    let lookup = Arc::new(ScriptedTool::new(
        "lookup",
        text_argument_schema(),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "source material"}),
        })],
    ));
    let write = Arc::new(ScriptedTool::new(
        "write_note",
        text_argument_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(lookup.clone()).into_valid();
    registry.register(write.clone()).into_valid();
    let tools = Arc::new(registry);
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("read, then save");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools.clone());

    let pending_error = first_engine.submit_text(&submit).into_error();
    let (run_id, interaction_id) = match pending_error {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected second-round interaction, got {other}")),
    };
    assert_eq!(provider.request_count(), 2);
    assert_eq!(lookup.request_count(), 1);
    assert_eq!(write.request_count(), 0);
    let pending = first_engine.pending_interactions().into_valid();
    assert_eq!(pending.len(), 1);
    let request_hash = pending[0].interaction.request_hash.clone();

    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools);
    assert!(reopened.recover_incomplete_runs().into_valid().is_empty());
    let response = respond_command(&submit, interaction_id, request_hash);
    let outcome = reopened.respond_interaction(&response).into_valid();

    assert_eq!(outcome.run_id, run_id);
    assert_eq!(
        outcome.published_text.as_deref(),
        Some("saved after two rounds")
    );
    assert_eq!(provider.request_count(), 3);
    assert_eq!(lookup.request_count(), 1);
    assert_eq!(write.request_count(), 1);
    assert_eq!(outcome.tool_results.len(), 2);
    let requests = match provider.recorded_requests() {
        Ok(requests) => requests,
        Err(error) => abort_with(&format!("request history unavailable: {error:?}")),
    };
    assert_eq!(requests[2].tool_rounds.len(), 2);
    assert_eq!(
        requests[2].tool_rounds[0].results[0].provider_call_id,
        "multi-round-read-call"
    );
    assert_eq!(
        requests[2].tool_rounds[1].results[0].provider_call_id,
        "multi-round-write-call"
    );
    let events = ledger.replay(None, 700).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::InteractionResponded { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallCompleted { .. }))
            .count(),
        2
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RUN-002"],
        &events,
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn multi_tool_permission_persists_every_call_and_resumes_the_batch_after_restart() {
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
            provider_request_id: "permission-batch-intent".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![
                    ModelToolCall {
                        provider_call_id: "permission-call-a".to_owned(),
                        tool_name: "write_alpha".to_owned(),
                        arguments: json!({"text": "alpha"}),
                    },
                    ModelToolCall {
                        provider_call_id: "permission-call-b".to_owned(),
                        tool_name: "write_beta".to_owned(),
                        arguments: json!({"text": "beta"}),
                    },
                ],
            },
            usage: ModelUsage::known(3, 4, 0),
        }),
        Ok(ModelResponse {
            provider_request_id: "permission-batch-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "both saved".to_owned(),
            },
            usage: ModelUsage::known(5, 2, 0),
        }),
    ]));
    let alpha = Arc::new(ScriptedTool::new(
        "write_alpha",
        text_argument_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "alpha"}),
        })],
    ));
    let beta = Arc::new(ScriptedTool::new(
        "write_beta",
        text_argument_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "beta"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(alpha.clone()).into_valid();
    registry.register(beta.clone()).into_valid();
    let tools = Arc::new(registry);
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("save both notes");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools.clone());

    let pending_error = first_engine.submit_text(&submit).into_error();
    let (run_id, interaction_id) = match pending_error {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected pending batch interaction, got {other}")),
    };
    let pending = first_engine.pending_interactions().into_valid();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].interaction.tool_call_refs.len(), 2);
    assert_eq!(pending[0].interaction.permission_scopes.len(), 2);
    assert_eq!(alpha.request_count(), 0);
    assert_eq!(beta.request_count(), 0);
    let request_hash = pending[0].interaction.request_hash.clone();

    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(tools);
    assert!(reopened.recover_incomplete_runs().into_valid().is_empty());
    let response = respond_command(&submit, interaction_id, request_hash);
    let outcome = reopened.respond_interaction(&response).into_valid();

    assert_eq!(outcome.run_id, run_id);
    assert_eq!(outcome.published_text.as_deref(), Some("both saved"));
    assert_eq!(alpha.request_count(), 1);
    assert_eq!(beta.request_count(), 1);
    assert_eq!(outcome.tool_results.len(), 2);
    let requests = match provider.recorded_requests() {
        Ok(requests) => requests,
        Err(error) => abort_with(&format!("request history unavailable: {error:?}")),
    };
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].tool_rounds.len(), 1);
    assert_eq!(requests[1].tool_rounds[0].results.len(), 2);
    let events = ledger.replay(None, 600).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallStarted { .. }))
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::InteractionResponded { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-004"],
        &events,
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn changed_second_tool_in_approved_batch_prevents_every_dispatch() {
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
        provider_request_id: "permission-batch-change-intent".to_owned(),
        directive: ModelDirective::ToolCalls {
            calls: vec![
                ModelToolCall {
                    provider_call_id: "permission-change-call-a".to_owned(),
                    tool_name: "write_alpha".to_owned(),
                    arguments: json!({"text": "alpha"}),
                },
                ModelToolCall {
                    provider_call_id: "permission-change-call-b".to_owned(),
                    tool_name: "write_beta".to_owned(),
                    arguments: json!({"text": "beta"}),
                },
            ],
        },
        usage: ModelUsage::known(3, 4, 0),
    })]));
    let alpha = Arc::new(ScriptedTool::new(
        "write_alpha",
        text_argument_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "alpha"}),
        })],
    ));
    let original_beta = Arc::new(ScriptedTool::new(
        "write_beta",
        text_argument_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "beta"}),
        })],
    ));
    let mut initial_registry = ToolRegistry::new();
    initial_registry.register(alpha.clone()).into_valid();
    initial_registry
        .register(original_beta.clone())
        .into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("save both after approval");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(initial_registry));
    let interaction_id = match first_engine.submit_text(&submit).into_error() {
        EngineError::InteractionPending { interaction_id, .. } => interaction_id,
        other => abort_with(&format!("expected pending batch interaction, got {other}")),
    };
    let pending = first_engine.pending_interactions().into_valid().remove(0);

    let changed_beta = Arc::new(ScriptedTool::new(
        "write_beta",
        json!({
            "type": "object",
            "properties": {"different": {"type": "boolean"}},
            "required": ["different"],
            "additionalProperties": false
        }),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": "changed-beta"}),
        })],
    ));
    let mut changed_registry = ToolRegistry::new();
    changed_registry.register(alpha.clone()).into_valid();
    changed_registry.register(changed_beta.clone()).into_valid();
    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        Arc::new(ScriptedProvider::new(Vec::new())),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(changed_registry));
    let response = respond_command(&submit, interaction_id, pending.interaction.request_hash);

    let outcome = reopened.respond_interaction(&response).into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&arcwise_contracts::ErrorCode::ToolArgumentInvalid)
    );
    assert_eq!(alpha.request_count(), 0);
    assert_eq!(original_beta.request_count(), 0);
    assert_eq!(changed_beta.request_count(), 0);
    let events = ledger.replay(None, 600).into_valid();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallAborted { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-004"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn interaction_hash_mismatch_is_rejected_before_consumption_and_deny_never_dispatches() {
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
        provider_request_id: "deny-tool-intent".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "write_note".to_owned(),
            arguments: json!({"text": "do not save"}),
        },
        usage: ModelUsage::known(2, 1, 0),
    })]));
    let tool = Arc::new(ScriptedTool::new(
        "write_note",
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
            "additionalProperties": false
        }),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry));
    let submit = submit_command("deny this note");
    let (_, interaction_id) = match engine.submit_text(&submit).into_error() {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let interaction = engine.pending_interactions().into_valid().remove(0);
    let mut mismatched = respond_command(
        &submit,
        interaction_id.clone(),
        Sha256Digest::hash_bytes(b"wrong request"),
    );
    mismatched.payload.response = InteractionResponse::Deny;
    assert!(matches!(
        engine.respond_interaction(&mismatched),
        Err(EngineError::InteractionRequestHashMismatch(_))
    ));
    assert!(matches!(
        engine.pending_interactions().into_valid()[0].state,
        InteractionState::Pending
    ));

    let mut unauthorized = respond_command(
        &submit,
        interaction_id.clone(),
        interaction.interaction.request_hash.clone(),
    );
    unauthorized.payload.responder = ActorRef::User {
        subject_id: "different-user".to_owned(),
    };
    assert!(matches!(
        engine.respond_interaction(&unauthorized),
        Err(EngineError::InteractionResponderUnauthorized)
    ));
    assert!(matches!(
        engine.pending_interactions().into_valid()[0].state,
        InteractionState::Pending
    ));

    let mut denied = respond_command(
        &submit,
        interaction_id,
        interaction.interaction.request_hash,
    );
    denied.payload.response = InteractionResponse::Deny;
    let outcome = engine.respond_interaction(&denied).into_valid();
    assert_eq!(outcome.termination.kind, RunTerminationKind::PolicyDenied);
    assert_eq!(outcome.termination.terminal_status, RunStatus::Failed);
    assert_eq!(tool.request_count(), 0);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &ledger.replay(None, 500).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn cancelling_a_pending_interaction_never_dispatches_the_tool() {
    let fixture = waiting_fixture("cancel pending");
    let interaction = match fixture.engine.submit_text(&fixture.submit).into_error() {
        EngineError::InteractionPending { interaction_id, .. } => interaction_id,
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let pending = fixture.engine.pending_interactions().into_valid().remove(0);
    let mut cancelled = respond_command(
        &fixture.submit,
        interaction,
        pending.interaction.request_hash,
    );
    cancelled.payload.response = InteractionResponse::Cancel;
    let cancelled_outcome = fixture.engine.respond_interaction(&cancelled).into_valid();
    assert_eq!(
        cancelled_outcome.termination.kind,
        RunTerminationKind::UserRequestedStop
    );
    assert_eq!(
        cancelled_outcome.termination.terminal_status,
        RunStatus::Cancelled
    );
    assert_eq!(fixture.tool.request_count(), 0);
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert!(
        events
            .iter()
            .any(|event| { matches!(event.event, DomainEvent::InteractionCancelled { .. }) })
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        fixture.diagnostics.as_ref(),
        &[cancelled_outcome.run_id],
    )
    .into_valid();
}

#[test]
fn runtime_expiry_is_idempotent_and_never_dispatches_the_tool() {
    let fixture = waiting_fixture("expire pending");
    let (run_id, interaction) = match fixture.engine.submit_text(&fixture.submit).into_error() {
        EngineError::InteractionPending {
            run_id,
            interaction_id,
        } => (run_id, interaction_id),
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let termination = fixture.engine.expire_interaction(&interaction).into_valid();
    assert_eq!(termination.kind, RunTerminationKind::InteractionExpired);
    assert_eq!(termination.terminal_status, RunStatus::Failed);
    assert_eq!(fixture.tool.request_count(), 0);
    assert_eq!(
        fixture.engine.expire_interaction(&interaction).into_valid(),
        termination
    );
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::InteractionExpired { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        fixture.diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn stopping_a_run_while_it_waits_cancels_the_interaction_without_dispatch() {
    let fixture = waiting_fixture("stop pending");
    let run_id = match fixture.engine.submit_text(&fixture.submit).into_error() {
        EngineError::InteractionPending { run_id, .. } => run_id,
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let stop = CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: fixture.submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: StopRunCommand {
            run_id: run_id.clone(),
        },
    };
    fixture.engine.request_stop(&stop).into_valid();
    let events = fixture.ledger.replay(None, 500).into_valid();
    let projection = build_projection(&events).into_valid();
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .into_present();
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(fixture.tool.request_count(), 0);
    assert!(
        projection
            .interactions
            .iter()
            .any(|interaction| matches!(interaction.state, InteractionState::Cancelled { .. }))
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        fixture.diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
}

#[test]
fn runtime_policy_deny_is_terminal_and_never_creates_an_interaction_or_attempt() {
    let fixture = waiting_fixture("policy deny");
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "policy-deny-intent".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "write_note".to_owned(),
            arguments: json!({"text": "blocked"}),
        },
        usage: ModelUsage::known(1, 1, 0),
    })]));
    let mut registry = ToolRegistry::new();
    registry.register(fixture.tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        fixture.ledger.clone(),
        fixture.payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Deny,
    )));
    let outcome = engine.submit_text(&fixture.submit).into_valid();
    assert_eq!(outcome.termination.kind, RunTerminationKind::PolicyDenied);
    assert_eq!(fixture.tool.request_count(), 0);
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert!(!events.iter().any(|event| matches!(
        event.event,
        DomainEvent::InteractionRequested { .. } | DomainEvent::ToolAttemptStarted { .. }
    )));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn runtime_policy_failure_closes_the_run_and_diagnostics_without_dispatch() {
    let fixture = waiting_fixture("policy failure");
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "policy-failure-intent".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "write_note".to_owned(),
            arguments: json!({"text": "blocked"}),
        },
        usage: ModelUsage::known(1, 1, 0),
    })]));
    let mut registry = ToolRegistry::new();
    registry.register(fixture.tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        fixture.ledger.clone(),
        fixture.payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(FailingToolPermissionPolicy));

    let outcome = engine.submit_text(&fixture.submit).into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::PolicyDenied);
    assert_eq!(outcome.termination.terminal_status, RunStatus::Failed);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&arcwise_contracts::ErrorCode::PermissionPolicyFailed)
    );
    assert_eq!(fixture.tool.request_count(), 0);
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert!(!events.iter().any(|event| matches!(
        event.event,
        DomainEvent::InteractionRequested { .. } | DomainEvent::ToolAttemptStarted { .. }
    )));
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ToolCallFailed {
            tool_error_code,
            ..
        } if tool_error_code == "TOOL_PERMISSION_POLICY_FAILED"
    )));
    assert_no_started_diagnostics(diagnostics.as_ref());
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn approval_revalidates_the_registered_tool_schema_before_dispatch() {
    let fixture = waiting_fixture("schema changed");
    let interaction_id = match fixture.engine.submit_text(&fixture.submit).into_error() {
        EngineError::InteractionPending { interaction_id, .. } => interaction_id,
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let pending = fixture.engine.pending_interactions().into_valid().remove(0);
    let changed_tool = Arc::new(ScriptedTool::new(
        "write_note",
        json!({
            "type": "object",
            "properties": {"different": {"type": "boolean"}},
            "required": ["different"],
            "additionalProperties": false
        }),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut changed_registry = ToolRegistry::new();
    changed_registry.register(changed_tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let reopened = Engine::new(
        fixture.ledger.clone(),
        fixture.payloads.clone(),
        Arc::new(ScriptedProvider::new(Vec::new())),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(changed_registry));
    let response = respond_command(
        &fixture.submit,
        interaction_id,
        pending.interaction.request_hash,
    );
    let outcome = reopened.respond_interaction(&response).into_valid();
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&arcwise_contracts::ErrorCode::ToolArgumentInvalid)
    );
    assert_eq!(fixture.tool.request_count(), 0);
    assert_eq!(changed_tool.request_count(), 0);
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
    );
    assert!(events.iter().any(|event| matches!(
        event.event,
        DomainEvent::InteractionResponded {
            response: InteractionResponse::Allow,
            ..
        }
    )));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn approval_rejects_a_changed_tool_permission_scope_before_dispatch() {
    let fixture = waiting_fixture("effect changed");
    let interaction_id = match fixture.engine.submit_text(&fixture.submit).into_error() {
        EngineError::InteractionPending { interaction_id, .. } => interaction_id,
        other => abort_with(&format!("expected pending interaction, got {other}")),
    };
    let pending = fixture.engine.pending_interactions().into_valid().remove(0);
    let changed_tool = Arc::new(ScriptedTool::new(
        "write_note",
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
            "additionalProperties": false
        }),
        ToolEffectClass::IdempotentExternalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut changed_registry = ToolRegistry::new();
    changed_registry.register(changed_tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let reopened = Engine::new(
        fixture.ledger.clone(),
        fixture.payloads.clone(),
        Arc::new(ScriptedProvider::new(Vec::new())),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(changed_registry));
    let response = respond_command(
        &fixture.submit,
        interaction_id,
        pending.interaction.request_hash,
    );

    let outcome = reopened.respond_interaction(&response).into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&arcwise_contracts::ErrorCode::PermissionScopeChanged)
    );
    assert_eq!(fixture.tool.request_count(), 0);
    assert_eq!(changed_tool.request_count(), 0);
    assert!(reopened.pending_interactions().into_valid().is_empty());
    let events = fixture.ledger.replay(None, 500).into_valid();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
    );
    assert_no_started_diagnostics(diagnostics.as_ref());
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn approval_rejects_changed_resource_targets_after_restart() {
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
        provider_request_id: "changed-resource-permission-intent".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "scoped.inspect".to_owned(),
            arguments: json!({
                "paths": ["src/lib.rs", "Cargo.toml"],
                "endpoint": "https://example.test/api"
            }),
        },
        usage: ModelUsage::known(2, 1, 0),
    })]));
    let original_tool = Arc::new(
        ScriptedTool::new(
            "scoped.inspect",
            scoped_argument_schema(),
            ToolEffectClass::ReadOnly,
            vec![Ok(ToolOutput {
                content: json!({"inspected": true}),
            })],
        )
        .with_permission_requirements(scoped_permission_requirements()),
    );
    let mut registry = ToolRegistry::new();
    registry.register(original_tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let submit = submit_command("inspect only the approved resources");
    let first_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry));
    let interaction_id = match first_engine.submit_text(&submit).into_error() {
        EngineError::InteractionPending { interaction_id, .. } => interaction_id,
        other => abort_with(&format!("expected resource approval, got {other}")),
    };
    let pending = first_engine.pending_interactions().into_valid().remove(0);

    let mut changed_requirements = scoped_permission_requirements();
    changed_requirements[0].access = PermissionAccess::Write;
    let changed_tool = Arc::new(
        ScriptedTool::new(
            "scoped.inspect",
            scoped_argument_schema(),
            ToolEffectClass::ReadOnly,
            vec![Ok(ToolOutput {
                content: json!({"inspected": true}),
            })],
        )
        .with_permission_requirements(changed_requirements),
    );
    let mut changed_registry = ToolRegistry::new();
    changed_registry.register(changed_tool.clone()).into_valid();
    let reopened = Engine::new(
        ledger.clone(),
        payloads,
        Arc::new(ScriptedProvider::new(Vec::new())),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(changed_registry));
    let response = respond_command(&submit, interaction_id, pending.interaction.request_hash);

    let outcome = reopened.respond_interaction(&response).into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(
        outcome.error.as_ref().map(|error| &error.code),
        Some(&arcwise_contracts::ErrorCode::PermissionScopeChanged)
    );
    assert_eq!(original_tool.request_count(), 0);
    assert_eq!(changed_tool.request_count(), 0);
    let events = ledger.replay(None, 600).into_valid();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[derive(Debug)]
struct FailingToolPermissionPolicy;

impl ToolPermissionPolicy for FailingToolPermissionPolicy {
    fn decide(
        &self,
        _request: &ToolPermissionRequest,
    ) -> Result<PermissionDecision, ToolPermissionPolicyError> {
        Err(ToolPermissionPolicyError::EvaluationFailed(
            "policy fixture failed".to_owned(),
        ))
    }
}

struct WaitingFixture {
    _directory: tempfile::TempDir,
    ledger: Arc<SqliteLedger>,
    payloads: Arc<ProtectedPayloadStore<InMemoryKeyStore>>,
    engine: Engine<ScriptedProvider, InMemoryKeyStore>,
    tool: Arc<ScriptedTool>,
    submit: CommandEnvelope<SubmitTextCommand>,
    diagnostics: Arc<arcwise_runtime::DiagnosticStore>,
}

fn waiting_fixture(text: &str) -> WaitingFixture {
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
        provider_request_id: format!("{text}-intent"),
        directive: ModelDirective::ToolCall {
            tool_name: "write_note".to_owned(),
            arguments: json!({"text": text}),
        },
        usage: ModelUsage::known(1, 1, 0),
    })]));
    let tool = Arc::new(ScriptedTool::new(
        "write_note",
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
            "additionalProperties": false
        }),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry));
    WaitingFixture {
        _directory: directory,
        ledger,
        payloads,
        engine,
        tool,
        submit: submit_command(text),
        diagnostics,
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

fn text_argument_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {"text": {"type": "string"}},
        "required": ["text"],
        "additionalProperties": false
    })
}

fn scoped_argument_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "paths": {"type": "array", "items": {"type": "string"}},
            "endpoint": {"type": "string"}
        },
        "required": ["paths", "endpoint"],
        "additionalProperties": false
    })
}

fn scoped_permission_requirements() -> Vec<ToolPermissionRequirement> {
    vec![
        ToolPermissionRequirement {
            kind: PermissionScopeKind::File,
            access: PermissionAccess::Read,
            target: PermissionTargetSource::Argument {
                json_pointer: "/paths".to_owned(),
            },
            purpose: "inspect_inputs".to_owned(),
            risk: PermissionRisk::Standard,
        },
        ToolPermissionRequirement {
            kind: PermissionScopeKind::Network,
            access: PermissionAccess::Connect,
            target: PermissionTargetSource::Argument {
                json_pointer: "/endpoint".to_owned(),
            },
            purpose: "fetch_metadata".to_owned(),
            risk: PermissionRisk::Standard,
        },
        ToolPermissionRequirement {
            kind: PermissionScopeKind::ThreadContext,
            access: PermissionAccess::Read,
            target: PermissionTargetSource::Literal {
                value: "project.preferences".to_owned(),
            },
            purpose: "read_preferences".to_owned(),
            risk: PermissionRisk::Standard,
        },
        ToolPermissionRequirement {
            kind: PermissionScopeKind::Sandbox,
            access: PermissionAccess::Execute,
            target: PermissionTargetSource::Literal {
                value: "strong".to_owned(),
            },
            purpose: "inspect_in_isolation".to_owned(),
            risk: PermissionRisk::Standard,
        },
    ]
}

fn scoped_permission_targets() -> Vec<PermissionTarget> {
    vec![
        PermissionTarget {
            kind: PermissionScopeKind::Tool,
            access: PermissionAccess::Invoke,
            value: "scoped.inspect".to_owned(),
            purpose: "invoke_tool".to_owned(),
            risk: PermissionRisk::Standard,
        },
        PermissionTarget {
            kind: PermissionScopeKind::File,
            access: PermissionAccess::Read,
            value: "src/lib.rs".to_owned(),
            purpose: "inspect_inputs".to_owned(),
            risk: PermissionRisk::Standard,
        },
        PermissionTarget {
            kind: PermissionScopeKind::File,
            access: PermissionAccess::Read,
            value: "Cargo.toml".to_owned(),
            purpose: "inspect_inputs".to_owned(),
            risk: PermissionRisk::Standard,
        },
        PermissionTarget {
            kind: PermissionScopeKind::Network,
            access: PermissionAccess::Connect,
            value: "https://example.test/api".to_owned(),
            purpose: "fetch_metadata".to_owned(),
            risk: PermissionRisk::Standard,
        },
        PermissionTarget {
            kind: PermissionScopeKind::ThreadContext,
            access: PermissionAccess::Read,
            value: "project.preferences".to_owned(),
            purpose: "read_preferences".to_owned(),
            risk: PermissionRisk::Standard,
        },
        PermissionTarget {
            kind: PermissionScopeKind::Sandbox,
            access: PermissionAccess::Execute,
            value: "strong".to_owned(),
            purpose: "inspect_in_isolation".to_owned(),
            risk: PermissionRisk::Standard,
        },
    ]
}

fn respond_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    interaction_id: arcwise_contracts::InteractionId,
    request_hash: Sha256Digest,
) -> CommandEnvelope<RespondInteractionCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: RespondInteractionCommand {
            session_id: submit.payload.session_id.clone(),
            interaction_id,
            request_hash,
            response: InteractionResponse::Allow,
            responder: ActorRef::User {
                subject_id: "local-user".to_owned(),
            },
        },
    }
}

fn assert_no_started_diagnostics(diagnostics: &arcwise_runtime::DiagnosticStore) {
    let records = diagnostics.query(&DiagnosticQuery::default()).into_valid();
    assert!(!records.is_empty());
    assert!(
        records
            .iter()
            .all(|record| record.status != DiagnosticStatus::Started)
    );
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: std::fmt::Display> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => abort_with(&error.to_string()),
        }
    }
}

trait IntoError<E> {
    fn into_error(self) -> E;
}

trait IntoPresent<T> {
    fn into_present(self) -> T;
}

impl<T> IntoPresent<T> for Option<T> {
    fn into_present(self) -> T {
        match self {
            Some(value) => value,
            None => abort_with("expected a value"),
        }
    }
}

impl<T, E: std::fmt::Display> IntoError<E> for Result<T, E> {
    fn into_error(self) -> E {
        match self {
            Ok(_) => abort_with("expected an error"),
            Err(error) => error,
        }
    }
}

fn abort_with(message: &str) -> ! {
    eprintln!("{message}");
    std::process::abort();
}
