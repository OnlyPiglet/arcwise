use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, ErrorCode, EventEnvelope,
    EventScope, ExternalEffectState, IdempotencyKey, LineageNodeKind, ModelDirective, ModelFailure,
    ModelResponse, ModelStreamEvent, ModelUsage, PayloadPurpose, ProviderCheckpointRef, RequestId,
    RunStatus, RunTerminationKind, SessionId, Sha256Digest, SubmitTextCommand, ThreadId,
    ToolEffectClass, ToolFailure,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, EngineError, InMemoryKeyStore, LedgerCommitBoundary, LedgerCommitContext, LedgerError,
    MessageRole, ProtectedPayloadStore, ScriptedTool, SqliteLedger, ToolRegistry, build_projection,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn model_failure_retains_request_identity_and_never_publishes() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Err(ModelFailure {
        provider_request_id: Some("provider-failed-1".to_owned()),
        stable_code: "MODEL_UPSTREAM_TIMEOUT".to_owned(),
        safe_summary: "model request timed out".to_owned(),
        retryable: true,
        usage: ModelUsage::default(),
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
    );
    let command = submit_command("model failure");

    let outcome = engine.submit_text(&command).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ModelFailure);
    assert_eq!(outcome.termination.terminal_status, RunStatus::Failed);
    let error = outcome.error.as_ref().into_present("model failure error");
    assert_eq!(error.code, ErrorCode::ModelProviderFailure);
    assert_eq!(error.safe_summary, "model request timed out");
    assert_eq!(error.context.run_id.as_ref(), Some(&outcome.run_id));
    assert_eq!(error.context.turn_id.as_ref(), Some(&outcome.turn_id));

    let events = ledger.replay(None, 200).into_valid();
    let failure = model_failure(&events);
    assert_eq!(
        failure.provider_request_id.as_deref(),
        Some("provider-failed-1")
    );
    assert_eq!(failure.provider_error_code, "MODEL_UPSTREAM_TIMEOUT");
    assert_eq!(
        failure.error.context.call_ref.as_ref(),
        outcome.termination.affected_call_refs.first()
    );
    assert_eq!(count_events(&events, EventKind::ModelStarted), 1);
    assert_eq!(count_events(&events, EventKind::ModelFailed), 1);
    assert_eq!(count_events(&events, EventKind::ModelCompleted), 0);
    assert_eq!(count_events(&events, EventKind::Published), 0);
}

#[test]
fn provider_stream_failure_replays_only_durable_unicode_deltas_and_aborts_message() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let unicode_boundary = format!("证据🙂e\u{301}{}", "x".repeat(51));
    assert_eq!(unicode_boundary.len(), 64);
    let durable_prefix = unicode_boundary.repeat(2);
    let transient_tail = "这段尾部没有达到持久化边界";
    let provider = Arc::new(ScriptedProvider::new_streams(vec![vec![
        Ok(ModelStreamEvent::Started {
            provider_request_id: "provider-stream-failed-1".to_owned(),
        }),
        Ok(ModelStreamEvent::TextDelta {
            content: durable_prefix.clone(),
        }),
        Ok(ModelStreamEvent::TextDelta {
            content: transient_tail.to_owned(),
        }),
        Err(ModelFailure {
            provider_request_id: Some("provider-stream-failed-1".to_owned()),
            stable_code: "MODEL_STREAM_DISCONNECTED".to_owned(),
            safe_summary: "model stream disconnected".to_owned(),
            retryable: true,
            usage: ModelUsage::default(),
        }),
    ]]));
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    let command = submit_command("stream failure");

    let outcome = engine.submit_text(&command).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ModelFailure);
    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());

    let events = ledger.replay(None, 500).into_valid();
    let delta_events: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::MessageDelta {
                payload_ref,
                checkpoint_ref,
                ..
            } => Some((payload_ref, checkpoint_ref)),
            _ => None,
        })
        .collect();
    assert!(!delta_events.is_empty());
    let mut replayed = String::new();
    for (payload_ref, _) in &delta_events {
        let bytes = payloads
            .open(
                payload_ref,
                &command.payload.session_id,
                PayloadPurpose::Message,
            )
            .into_valid();
        replayed.push_str(&String::from_utf8(bytes).into_valid());
    }
    assert!(durable_prefix.starts_with(&replayed));
    assert!(!replayed.contains(transient_tail));
    assert_eq!(count_events(&events, EventKind::MessageStarted), 1);
    assert_eq!(count_events(&events, EventKind::MessageEnded), 0);
    assert_eq!(count_events(&events, EventKind::MessageAborted), 1);
    assert_eq!(count_events(&events, EventKind::Published), 0);
    assert_eq!(
        outcome.termination.last_checkpoint_ref.as_ref(),
        delta_events
            .last()
            .map(|(_, checkpoint_ref)| *checkpoint_ref)
    );

    let projection = build_projection(&events).into_valid();
    let assistant = projection
        .messages
        .iter()
        .find(|message| message.role == MessageRole::Assistant)
        .into_present("aborted assistant message");
    assert!(!assistant.complete);
    assert_eq!(
        assistant.aborted_error_code,
        Some(ErrorCode::ModelProviderFailure)
    );
    assert_eq!(assistant.delta_count, delta_events.len() as u64);
    let failure = model_failure(&events);
    assert_eq!(
        failure.provider_request_id.as_deref(),
        Some("provider-stream-failed-1")
    );
    assert_eq!(failure.provider_error_code, "MODEL_STREAM_DISCONNECTED");
    evidence_support::write_runtime_domain_evidence(
        &["E2E-FAIL-003"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn mismatched_provider_recovery_checkpoint_is_an_explicit_protocol_failure() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let content = "检查点🙂";
    let provider = Arc::new(ScriptedProvider::new_streams(vec![vec![
        Ok(ModelStreamEvent::Started {
            provider_request_id: "provider-checkpoint-mismatch".to_owned(),
        }),
        Ok(ModelStreamEvent::TextDelta {
            content: content.to_owned(),
        }),
        Ok(ModelStreamEvent::RecoveryCheckpoint {
            provider_checkpoint_ref: ProviderCheckpointRef::parse("provider-checkpoint-mismatch-1")
                .into_valid(),
            cumulative_content_hash: Sha256Digest::hash_bytes(b"different content"),
            content_code_point_length: content.chars().count() as u64,
        }),
    ]]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
    );

    let outcome = engine
        .submit_text(&submit_command("checkpoint mismatch"))
        .into_valid();

    assert_eq!(outcome.termination.kind, RunTerminationKind::ModelFailure);
    assert_eq!(
        outcome.error.as_ref().into_present("checkpoint error").code,
        ErrorCode::ModelProtocolFailure
    );
    let events = ledger.replay(None, 300).into_valid();
    assert!(!events.iter().any(|event| matches!(
        event.event,
        DomainEvent::ModelRecoveryCheckpointVerified { .. }
    )));
    assert_eq!(count_events(&events, EventKind::Published), 0);
}

#[test]
fn tool_failure_is_not_observation_or_plausible_success() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-tool-call".to_owned(),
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
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )));

    let outcome = engine
        .submit_text(&submit_command("tool failure"))
        .into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(tool.request_count(), 1);
    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert_eq!(outcome.termination.terminal_status, RunStatus::Failed);
    assert_eq!(
        outcome.termination.external_side_effect_status.state,
        ExternalEffectState::OutcomeUnknown
    );
    let error = outcome.error.as_ref().into_present("tool failure error");
    assert_eq!(error.code, ErrorCode::ToolExecutionFailed);
    assert_eq!(error.safe_summary, "lookup timed out after dispatch");

    let events = ledger.replay(None, 200).into_valid();
    let failure = tool_failure(&events);
    assert_eq!(failure.tool_error_code, "LOOKUP_TIMEOUT");
    assert_eq!(
        failure.side_effect_status,
        &outcome.termination.external_side_effect_status
    );
    assert!(failure.side_effect_status.idempotency_key_hash.is_some());
    assert_eq!(count_events(&events, EventKind::ToolStarted), 1);
    assert_eq!(count_events(&events, EventKind::ToolFailed), 1);
    assert_eq!(count_events(&events, EventKind::ToolCompleted), 0);
    assert_eq!(count_events(&events, EventKind::ToolObservation), 0);
    assert_eq!(count_events(&events, EventKind::Published), 0);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-FAIL-002"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
}

#[test]
fn event_commit_failure_is_rolled_back_and_never_acknowledged_or_dispatched() {
    let directory = tempfile::tempdir().into_valid();
    let boundary = Arc::new(RejectOneCommit::new());
    let ledger =
        Arc::new(SqliteLedger::open_in_memory_with_commit_boundary(boundary.clone()).into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "must-not-dispatch".to_owned(),
        directive: ModelDirective::FinalText {
            content: "must not be returned".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    let command = submit_command("commit must fail");

    let result = engine.submit_text(&command);

    assert!(matches!(
        result,
        Err(EngineError::Ledger(LedgerError::CommitBoundaryRejected {
            ref stable_code,
            ..
        })) if stable_code == "TEST_EVENT_COMMIT_FAILED"
    ));
    assert_eq!(provider.request_count(), 0);
    assert_eq!(ledger.event_count().into_valid(), 0);
    assert!(
        ledger
            .existing_command_receipt("run.submit_text", "local-user", &command)
            .into_valid()
            .is_none()
    );
    assert_eq!(boundary.attempt_count(), 1);
    let events = ledger.replay(None, 10).into_valid();
    evidence_support::write_runtime_domain_evidence(
        &["E2E-FAIL-004"],
        &events,
        diagnostics.as_ref(),
        &[],
    )
    .into_valid();
}

#[derive(Debug)]
struct RejectOneCommit {
    rejected: AtomicBool,
    attempts: std::sync::atomic::AtomicUsize,
}

impl RejectOneCommit {
    fn new() -> Self {
        Self {
            rejected: AtomicBool::new(false),
            attempts: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn attempt_count(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }
}

impl LedgerCommitBoundary for RejectOneCommit {
    fn before_transaction_commit(
        &self,
        context: &LedgerCommitContext<'_>,
    ) -> Result<(), LedgerError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        assert_eq!(context.method, "run.submit_text");
        if !self.rejected.swap(true, Ordering::SeqCst) {
            return Err(LedgerError::CommitBoundaryRejected {
                stable_code: "TEST_EVENT_COMMIT_FAILED".to_owned(),
                safe_summary: "event transaction commit was rejected".to_owned(),
            });
        }
        Ok(())
    }
}

struct ModelFailureEvent<'a> {
    provider_request_id: &'a Option<String>,
    provider_error_code: &'a str,
    error: &'a arcwise_contracts::SerializedError,
}

fn model_failure(events: &[EventEnvelope]) -> ModelFailureEvent<'_> {
    let found = events.iter().find_map(|event| match &event.event {
        DomainEvent::ModelCallFailed {
            provider_request_id,
            provider_error_code,
            error,
            ..
        } => Some(ModelFailureEvent {
            provider_request_id,
            provider_error_code,
            error,
        }),
        _ => None,
    });
    found.into_present("model failure event")
}

struct ToolFailureEvent<'a> {
    tool_error_code: &'a str,
    side_effect_status: &'a arcwise_contracts::ExternalSideEffectStatus,
}

fn tool_failure(events: &[EventEnvelope]) -> ToolFailureEvent<'_> {
    let found = events.iter().find_map(|event| match &event.event {
        DomainEvent::ToolCallFailed {
            tool_error_code,
            side_effect_status,
            ..
        } => Some(ToolFailureEvent {
            tool_error_code,
            side_effect_status,
        }),
        _ => None,
    });
    found.into_present("tool failure event")
}

#[derive(Clone, Copy)]
enum EventKind {
    ModelStarted,
    ModelCompleted,
    ModelFailed,
    ToolStarted,
    ToolCompleted,
    ToolFailed,
    ToolObservation,
    Published,
    MessageStarted,
    MessageEnded,
    MessageAborted,
}

fn count_events(events: &[EventEnvelope], kind: EventKind) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                (kind, &event.event),
                (
                    EventKind::ModelStarted,
                    DomainEvent::ModelCallStarted { .. }
                ) | (
                    EventKind::ModelCompleted,
                    DomainEvent::ModelCallCompleted { .. }
                ) | (EventKind::ModelFailed, DomainEvent::ModelCallFailed { .. })
                    | (EventKind::ToolStarted, DomainEvent::ToolCallStarted { .. })
                    | (
                        EventKind::ToolCompleted,
                        DomainEvent::ToolCallCompleted { .. }
                    )
                    | (EventKind::ToolFailed, DomainEvent::ToolCallFailed { .. })
                    | (
                        EventKind::ToolObservation,
                        DomainEvent::LineageNodeCreated(arcwise_contracts::LineageNode {
                            kind: LineageNodeKind::ToolObservation,
                            ..
                        })
                    )
                    | (EventKind::Published, DomainEvent::ArtifactPublished { .. })
                    | (
                        EventKind::MessageStarted,
                        DomainEvent::MessageStarted { .. }
                    )
                    | (EventKind::MessageEnded, DomainEvent::MessageEnded { .. })
                    | (
                        EventKind::MessageAborted,
                        DomainEvent::MessageAborted { .. }
                    )
            )
        })
        .count()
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

trait IntoPresent<T> {
    fn into_present(self, description: &str) -> T;
}

impl<T> IntoPresent<T> for Option<T> {
    fn into_present(self, description: &str) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("missing {description}");
                std::process::abort();
            }
        }
    }
}
