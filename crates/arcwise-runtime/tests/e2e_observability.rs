use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DerivationEdge, DiagnosticContext,
    DiagnosticQuery, DiagnosticStatus, ErrorCode, EventScope, ExternalEffectState, IdempotencyKey,
    LineageNode, LineageNodeId, ModelDirective, ModelFailure, ModelResponse, ModelUsage,
    OperationKind, RequestId, SessionId, SubmitTextCommand, ThreadId, ToolEffectClass, ToolFailure,
    ToolOutput, TraceId,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    DiagnosticStore, Engine, InMemoryKeyStore, LineageError, ProtectedPayloadStore,
    PublicationValidator, ScriptedTool, SqliteLedger, ToolRegistry,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn model_failure_diagnostic_preserves_context_and_refs_without_body() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics =
        Arc::new(DiagnosticStore::open(directory.path().join("diagnostics.sqlite3")).into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path().join("payloads"),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![Err(ModelFailure {
        provider_request_id: Some("provider-observability-failure".to_owned()),
        stable_code: "MODEL_UPSTREAM_TIMEOUT".to_owned(),
        safe_summary: "model request timed out".to_owned(),
        retryable: true,
        usage: ModelUsage::default(),
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    let command = submit_command("model-secret-body");
    let trace_id = TraceId::parse("trace-e2e-obs-001").into_valid();
    let context = DiagnosticContext {
        scenario_id: Some("E2E-OBS-001".to_owned()),
        trace_id: Some(trace_id.clone()),
        thread_id: match &command.scope {
            EventScope::Thread(thread_id) => Some(thread_id.clone()),
            _ => None,
        },
        command_id: Some(command.command_id.clone()),
        ..DiagnosticContext::default()
    };

    let outcome = engine
        .submit_text_with_context(&command, context)
        .into_valid();

    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            operation_kind: Some(OperationKind::ModelAttempt),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.status, DiagnosticStatus::Failed);
    assert_eq!(record.scenario_id.as_deref(), Some("E2E-OBS-001"));
    assert_eq!(record.trace_id, trace_id);
    assert_eq!(record.run_id.as_ref(), Some(&outcome.run_id));
    assert_eq!(record.turn_id.as_ref(), Some(&outcome.turn_id));
    assert!(record.thread_id.is_some());
    assert_eq!(
        record.call_ref.as_ref(),
        outcome.termination.affected_call_refs.first()
    );
    assert!(!record.ledger_event_refs.is_empty());
    assert!(!record.resource_refs.is_empty());
    let failure = record.failure.as_ref().into_present();
    assert_eq!(failure.error_code, ErrorCode::ModelProviderFailure);
    assert_eq!(failure.safe_summary, "model request timed out");
    assert_eq!(
        record.outcome.provider_request_id.as_deref(),
        Some("provider-observability-failure")
    );
    let encoded = serde_json::to_string(record).into_valid();
    assert!(!encoded.contains("model-secret-body"));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-OBS-001"],
        &ledger.replay(None, 1_000).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn tool_failure_diagnostic_is_a_queryable_child_with_external_effect_status() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-tool-observability".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "lookup".to_owned(),
            arguments: json!({"query": "arcwise"}),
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
        ToolEffectClass::IdempotentExternalMutation,
        vec![Err(ToolFailure {
            stable_code: "LOOKUP_TIMEOUT".to_owned(),
            safe_summary: "lookup timed out after dispatch".to_owned(),
            external_effect_state: ExternalEffectState::OutcomeUnknown,
            retryable: true,
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool).into_valid();
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )));
    let command = submit_command("tool-observability-input");
    let outcome = engine
        .submit_text_with_context(
            &command,
            DiagnosticContext {
                scenario_id: Some(active_obs_scenario("E2E-OBS-001")),
                trace_id: Some(TraceId::parse("trace-e2e-obs-002").into_valid()),
                ..DiagnosticContext::default()
            },
        )
        .into_valid();
    let tool_call_ref = outcome.termination.affected_call_refs.last().into_present();

    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(records.len(), 3);
    let model = records
        .iter()
        .find(|record| record.operation_kind == OperationKind::ModelAttempt)
        .into_present();
    let tool = records
        .iter()
        .find(|record| record.operation_kind == OperationKind::ToolExecution)
        .into_present();
    assert_eq!(model.status, DiagnosticStatus::Succeeded);
    assert_eq!(tool.status, DiagnosticStatus::Failed);
    assert_eq!(
        tool.parent_diagnostic_id.as_ref(),
        Some(&model.diagnostic_id)
    );
    assert_eq!(tool.call_ref.as_ref(), Some(tool_call_ref));
    assert!(tool.thread_id.is_some());
    assert!(tool.run_id.is_some());
    assert!(tool.turn_id.is_some());
    assert!(!tool.resource_refs.is_empty());
    assert!(!tool.ledger_event_refs.is_empty());
    let failure = tool.failure.as_ref().into_present();
    assert_eq!(failure.error_code, ErrorCode::ToolExecutionFailed);
    assert_eq!(
        failure.external_side_effect_status.state,
        ExternalEffectState::OutcomeUnknown
    );
    let tree = diagnostics.get_tree(tool_call_ref.as_str()).into_valid();
    assert_eq!(tree.len(), 3);
    let encoded = serde_json::to_string(&tree).into_valid();
    assert!(!encoded.contains("tool-observability-input"));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-OBS-001", "E2E-OBS-002"],
        &ledger.replay(None, 1_000).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn invalid_tool_arguments_fail_in_validation_without_an_execution_attempt() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-invalid-tool-observability".to_owned(),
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
        Vec::new(),
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool).into_valid();
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )));

    let outcome = engine
        .submit_text_with_context(
            &submit_command("invalid-tool-observability-input"),
            DiagnosticContext {
                scenario_id: Some("E2E-OBS-002".to_owned()),
                trace_id: Some(TraceId::parse("trace-e2e-obs-tool-validation").into_valid()),
                ..DiagnosticContext::default()
            },
        )
        .into_valid();
    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    let validation = records
        .iter()
        .find(|record| record.operation_kind == OperationKind::ToolValidation)
        .into_present();
    assert_eq!(validation.status, DiagnosticStatus::Failed);
    assert_eq!(
        validation
            .failure
            .as_ref()
            .map(|failure| &failure.error_code),
        Some(&ErrorCode::ToolArgumentInvalid)
    );
    assert!(
        records
            .iter()
            .all(|record| record.operation_kind != OperationKind::ToolExecution)
    );
}

#[test]
fn successful_tool_run_records_both_model_attempts_and_the_tool_attempt() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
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
            provider_request_id: "provider-tool-intent-observability".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "lookup".to_owned(),
                arguments: json!({"query": "arcwise"}),
            },
            usage: ModelUsage::default(),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-tool-final-observability".to_owned(),
            directive: ModelDirective::FinalText {
                content: "tool-backed answer".to_owned(),
            },
            usage: ModelUsage::default(),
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
    registry.register(tool).into_valid();
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )));

    let outcome = engine
        .submit_text_with_context(
            &submit_command("successful-tool-observability-input"),
            DiagnosticContext {
                scenario_id: Some("E2E-OBS-002".to_owned()),
                trace_id: Some(TraceId::parse("trace-e2e-obs-002-success").into_valid()),
                ..DiagnosticContext::default()
            },
        )
        .into_valid();

    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(
        records
            .iter()
            .filter(|record| record.operation_kind == OperationKind::ModelAttempt)
            .count(),
        2
    );
    assert_eq!(
        records
            .iter()
            .filter(|record| record.operation_kind == OperationKind::ToolExecution)
            .count(),
        1
    );
    assert!(
        records
            .iter()
            .all(|record| record.status == DiagnosticStatus::Succeeded)
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-OBS-002"],
        &ledger.replay(None, 1_000).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn provenance_rejection_is_a_failed_child_of_a_successful_model_attempt() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-provenance-observability".to_owned(),
        directive: ModelDirective::FinalText {
            content: "must not publish".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let engine = Engine::new(
        ledger,
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_publication_validator(Arc::new(RejectCoverage));

    let outcome = engine
        .submit_text_with_context(
            &submit_command("provenance-observability-input"),
            DiagnosticContext {
                scenario_id: Some("E2E-OBS-002".to_owned()),
                trace_id: Some(TraceId::parse("trace-e2e-obs-provenance").into_valid()),
                ..DiagnosticContext::default()
            },
        )
        .into_valid();
    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id),
            ..DiagnosticQuery::default()
        })
        .into_valid();

    assert_eq!(records.len(), 2);
    let model = records
        .iter()
        .find(|record| record.operation_kind == OperationKind::ModelAttempt)
        .into_present();
    let provenance = records
        .iter()
        .find(|record| record.operation_kind == OperationKind::ProvenanceValidation)
        .into_present();
    assert_eq!(model.status, DiagnosticStatus::Succeeded);
    assert_eq!(provenance.status, DiagnosticStatus::Failed);
    assert_eq!(
        provenance.parent_diagnostic_id.as_ref(),
        Some(&model.diagnostic_id)
    );
    assert_eq!(
        provenance
            .failure
            .as_ref()
            .map(|failure| &failure.error_code),
        Some(&ErrorCode::ProvenanceCoverageGap)
    );
    assert!(!provenance.ledger_event_refs.is_empty());
}

#[derive(Debug)]
struct RejectCoverage;

impl PublicationValidator for RejectCoverage {
    fn validate(
        &self,
        _nodes: &[LineageNode],
        _edges: &[DerivationEdge],
        _deliverable_node_id: &LineageNodeId,
    ) -> Result<(), LineageError> {
        Err(LineageError::CoverageGap {
            node_id: LineageNodeId::parse("lineage-node-observability-gap").into_valid(),
            start: 1,
            end: 2,
        })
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

fn active_obs_scenario(default: &str) -> String {
    std::env::var("ARCWISE_E2E_SCENARIO")
        .ok()
        .filter(|scenario| matches!(scenario.as_str(), "E2E-OBS-001" | "E2E-OBS-002"))
        .unwrap_or_else(|| default.to_owned())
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

trait IntoPresent<T> {
    fn into_present(self) -> T;
}

impl<T> IntoPresent<T> for Option<T> {
    fn into_present(self) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("expected a value");
                std::process::abort();
            }
        }
    }
}
