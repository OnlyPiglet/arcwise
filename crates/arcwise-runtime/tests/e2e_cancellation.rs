use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

use arcwise_contracts::{
    ActorRef, CallRef, ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventEnvelope,
    EventScope, ExternalEffectState, IdempotencyKey, ModelDirective, ModelFailure, ModelRequest,
    ModelResponse, ModelUsage, RequestId, RunId, RunStatus, RunTerminationKind, SessionId,
    StopRunCommand, SubmitTextCommand, ThreadId, ToolDescriptor, ToolEffectClass, ToolFailure,
    ToolOutcomeQueryFailure, ToolOutcomeQueryOutput, ToolOutcomeQueryRequest,
    ToolOutcomeQuerySupport, ToolRequest,
};
use arcwise_providers::{CancellationToken, ModelProvider};
use arcwise_runtime::{Engine, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger};
use arcwise_runtime::{ToolExecutor, ToolRegistry};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn stop_during_model_wait_cancels_without_publishing_and_thread_remains_usable() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let (started_tx, started_rx) = mpsc::channel();
    let provider = Arc::new(CancellableProvider::new(started_tx));
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    ));
    let thread_id = ThreadId::generate();
    let session_id = SessionId::generate();
    let first_command = submit_command(&thread_id, &session_id, "cancel this model");
    let run_engine = engine.clone();
    let submitted = first_command.clone();
    let run_handle = std::thread::spawn(move || run_engine.submit_text(&submitted));

    let (run_id, call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let stop_command = stop_command(&thread_id, &run_id);
    let first_receipt = engine.request_stop(&stop_command).into_valid();
    let repeated_receipt = engine.request_stop(&stop_command).into_valid();
    assert_eq!(repeated_receipt, first_receipt);

    let outcome = run_handle.join().into_valid().into_valid();

    assert_eq!(outcome.run_id, run_id);
    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());
    assert_eq!(outcome.termination_count, 1);
    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::UserRequestedStop
    );
    assert_eq!(outcome.termination.terminal_status, RunStatus::Cancelled);
    assert_eq!(
        outcome.termination.initiator,
        ActorRef::User {
            subject_id: "local-user".to_owned()
        }
    );
    assert_eq!(outcome.termination.affected_call_refs, vec![call_ref]);
    assert!(outcome.termination.requested_at.is_some());

    let events = ledger.replay(None, 300).into_valid();
    assert_eq!(run_event_count(&events, &run_id, RunEventKind::UserStop), 1);
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::StopRequested),
        1
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::Cancelling),
        1
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::ModelAborted),
        1
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::Published),
        0
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::Terminated),
        1
    );

    let second = engine
        .submit_text(&submit_command(
            &thread_id,
            &session_id,
            "continue after cancellation",
        ))
        .into_valid();
    assert_eq!(second.published_text.as_deref(), Some("thread still works"));
    assert_eq!(
        second.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    assert_eq!(provider.request_count(), 2);
    let final_events = ledger.replay(None, 500).into_valid();
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RUN-003"],
        &final_events,
        diagnostics.as_ref(),
        &[run_id, second.run_id],
    )
    .into_valid();
}

#[test]
fn stop_during_tool_execution_preserves_unknown_external_effect() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(arcwise_providers::ScriptedProvider::new(vec![Ok(
        ModelResponse {
            provider_request_id: "provider-tool-cancel".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "mutate.external".to_owned(),
                arguments: json!({"value": 7}),
            },
            usage: ModelUsage::default(),
        },
    )]));
    let (started_tx, started_rx) = mpsc::channel();
    let tool = Arc::new(CancellableTool::new(started_tx));
    let mut registry = ToolRegistry::new();
    registry.register(tool).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads,
            provider.clone(),
            b"policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(registry))
        .with_tool_permission_policy(Arc::new(
            arcwise_runtime::StaticToolPermissionPolicy::new(
                arcwise_contracts::PermissionDecision::Allow,
            ),
        )),
    );
    let thread_id = ThreadId::generate();
    let session_id = SessionId::generate();
    let run_engine = engine.clone();
    let command = submit_command(&thread_id, &session_id, "cancel mutating tool");
    let run_handle = std::thread::spawn(move || run_engine.submit_text(&command));

    let (run_id, tool_call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    engine
        .request_stop(&stop_command(&thread_id, &run_id))
        .into_valid();
    let outcome = run_handle.join().into_valid().into_valid();

    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::UserRequestedStop
    );
    assert_eq!(outcome.termination.terminal_status, RunStatus::Cancelled);
    assert_eq!(
        outcome.termination.affected_call_refs,
        vec![tool_call_ref.clone()]
    );
    assert_eq!(
        outcome.termination.external_side_effect_status.state,
        ExternalEffectState::OutcomeUnknown
    );
    assert!(outcome.published_text.is_none());
    assert!(outcome.artifact_ref.is_none());
    assert_eq!(provider.request_count(), 1);

    let events = ledger.replay(None, 300).into_valid();
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::ToolAborted),
        1
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::ToolFailed),
        0
    );
    assert_eq!(
        run_event_count(&events, &run_id, RunEventKind::ToolObservation),
        0
    );
    let stop_effect = events.iter().find_map(|event| match &event.event {
        DomainEvent::RunStopRequested {
            external_side_effect_status,
            ..
        } if event.run_id.as_ref() == Some(&run_id) => Some(external_side_effect_status),
        _ => None,
    });
    assert_eq!(
        stop_effect.map(|status| status.state),
        Some(ExternalEffectState::OutcomeUnknown)
    );
    let aborted_effect = events.iter().find_map(|event| match &event.event {
        DomainEvent::ToolCallAborted {
            call_ref,
            tool_error_code,
            side_effect_status,
        } if call_ref == &tool_call_ref => {
            assert_eq!(tool_error_code, "TOOL_CANCELLED_OUTCOME_UNKNOWN");
            Some(side_effect_status)
        }
        _ => None,
    });
    assert_eq!(
        aborted_effect,
        Some(&outcome.termination.external_side_effect_status)
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolAttemptAborted { .. }))
            .count(),
        1
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RUN-004"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&run_id),
    )
    .into_valid();
}

#[derive(Debug)]
struct CancellableProvider {
    started: Mutex<mpsc::Sender<(RunId, CallRef)>>,
    request_count: AtomicUsize,
}

impl CancellableProvider {
    fn new(started: mpsc::Sender<(RunId, CallRef)>) -> Self {
        Self {
            started: Mutex::new(started),
            request_count: AtomicUsize::new(0),
        }
    }

    fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }
}

impl ModelProvider for CancellableProvider {
    fn complete(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        let request_index = self.request_count.fetch_add(1, Ordering::Relaxed);
        if request_index == 0 {
            let sender = self.started.lock().map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "TEST_PROVIDER_STATE_CORRUPT".to_owned(),
                safe_summary: "test provider state is unavailable".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?;
            sender
                .send((request.run_id.clone(), request.call_ref.clone()))
                .map_err(|_| ModelFailure {
                    provider_request_id: None,
                    stable_code: "TEST_DRIVER_DISCONNECTED".to_owned(),
                    safe_summary: "test driver disconnected".to_owned(),
                    retryable: false,
                    usage: ModelUsage::default(),
                })?;
            cancellation.wait_cancelled().map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "CANCELLATION_STATE_CORRUPT".to_owned(),
                safe_summary: "cancellation state is unavailable".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?;
            return Err(ModelFailure {
                provider_request_id: Some("provider-cancelled-1".to_owned()),
                stable_code: "MODEL_CANCELLED".to_owned(),
                safe_summary: "model request was cancelled".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            });
        }
        Ok(ModelResponse {
            provider_request_id: "provider-after-cancel".to_owned(),
            directive: ModelDirective::FinalText {
                content: "thread still works".to_owned(),
            },
            usage: ModelUsage::default(),
        })
    }
}

#[derive(Debug)]
struct CancellableTool {
    started: Mutex<mpsc::Sender<(RunId, CallRef)>>,
}

impl CancellableTool {
    fn new(started: mpsc::Sender<(RunId, CallRef)>) -> Self {
        Self {
            started: Mutex::new(started),
        }
    }
}

impl ToolExecutor for CancellableTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "mutate.external".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
            outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
        }
    }

    fn execute(
        &self,
        request: &ToolRequest,
        cancellation: &CancellationToken,
    ) -> Result<arcwise_contracts::ToolOutput, ToolFailure> {
        let sender = self.started.lock().map_err(|_| ToolFailure {
            stable_code: "TEST_TOOL_STATE_CORRUPT".to_owned(),
            safe_summary: "test tool state is unavailable".to_owned(),
            external_effect_state: ExternalEffectState::OutcomeUnknown,
            retryable: false,
        })?;
        sender
            .send((request.run_id.clone(), request.call_ref.clone()))
            .map_err(|_| ToolFailure {
                stable_code: "TEST_DRIVER_DISCONNECTED".to_owned(),
                safe_summary: "test driver disconnected".to_owned(),
                external_effect_state: ExternalEffectState::OutcomeUnknown,
                retryable: false,
            })?;
        cancellation.wait_cancelled().map_err(|_| ToolFailure {
            stable_code: "CANCELLATION_STATE_CORRUPT".to_owned(),
            safe_summary: "cancellation state is unavailable".to_owned(),
            external_effect_state: ExternalEffectState::OutcomeUnknown,
            retryable: false,
        })?;
        Err(ToolFailure {
            stable_code: "TOOL_CANCELLED_OUTCOME_UNKNOWN".to_owned(),
            safe_summary: "tool stopped without a confirmed external outcome".to_owned(),
            external_effect_state: ExternalEffectState::OutcomeUnknown,
            retryable: false,
        })
    }

    fn query_outcome(
        &self,
        _request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        Err(ToolOutcomeQueryFailure {
            stable_code: "TEST_QUERY_UNSUPPORTED".to_owned(),
            safe_summary: "test tool does not support outcome queries".to_owned(),
            retryable: false,
        })
    }
}

#[derive(Clone, Copy)]
enum RunEventKind {
    UserStop,
    StopRequested,
    Cancelling,
    ModelAborted,
    ToolAborted,
    ToolFailed,
    ToolObservation,
    Published,
    Terminated,
}

fn run_event_count(events: &[EventEnvelope], run_id: &RunId, kind: RunEventKind) -> usize {
    events
        .iter()
        .filter(|event| {
            event.run_id.as_ref() == Some(run_id)
                && matches!(
                    (kind, &event.event),
                    (
                        RunEventKind::UserStop,
                        DomainEvent::UserActionRecorded { .. }
                    ) | (
                        RunEventKind::StopRequested,
                        DomainEvent::RunStopRequested { .. }
                    ) | (
                        RunEventKind::Cancelling,
                        DomainEvent::RunStageChanged {
                            status: RunStatus::Cancelling
                        }
                    ) | (
                        RunEventKind::ModelAborted,
                        DomainEvent::ModelCallAborted { .. }
                    ) | (
                        RunEventKind::ToolAborted,
                        DomainEvent::ToolCallAborted { .. }
                    ) | (RunEventKind::ToolFailed, DomainEvent::ToolCallFailed { .. })
                        | (
                            RunEventKind::ToolObservation,
                            DomainEvent::LineageNodeCreated(arcwise_contracts::LineageNode {
                                kind: arcwise_contracts::LineageNodeKind::ToolObservation,
                                ..
                            })
                        )
                        | (
                            RunEventKind::Published,
                            DomainEvent::ArtifactPublished { .. }
                        )
                        | (RunEventKind::Terminated, DomainEvent::RunTerminated(_))
                )
        })
        .count()
}

fn submit_command(
    thread_id: &ThreadId,
    session_id: &SessionId,
    text: &str,
) -> CommandEnvelope<SubmitTextCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(thread_id.clone()),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: session_id.clone(),
            text: text.to_owned(),
        },
    }
}

fn stop_command(thread_id: &ThreadId, run_id: &RunId) -> CommandEnvelope<StopRunCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(thread_id.clone()),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: StopRunCommand {
            run_id: run_id.clone(),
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
