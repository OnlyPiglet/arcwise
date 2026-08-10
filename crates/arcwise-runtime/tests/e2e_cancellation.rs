use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

use arcwise_contracts::{
    ActorRef, CallRef, ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventEnvelope,
    EventScope, ExternalEffectState, IdempotencyKey, InteractionResponse, ModelDirective,
    ModelFailure, ModelRequest, ModelResponse, ModelToolCall, ModelUsage, RequestId,
    RespondInteractionCommand, RunId, RunStatus, RunTerminationKind, SessionId, StopRunCommand,
    SubmitTextCommand, ThreadId, ToolDescriptor, ToolEffectClass, ToolFailure,
    ToolOutcomeQueryFailure, ToolOutcomeQueryOutput, ToolOutcomeQueryRequest,
    ToolOutcomeQuerySupport, ToolOutput, ToolRequest,
};
use arcwise_providers::{CancellationToken, ModelProvider};
use arcwise_runtime::{
    Engine, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger,
    StaticToolPermissionPolicy,
};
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

#[test]
fn stopping_a_later_read_only_tool_retains_an_earlier_applied_effect() {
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
    let provider = Arc::new(arcwise_providers::ScriptedProvider::new(vec![Ok(
        ModelResponse {
            provider_request_id: "provider-batch-cancel".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![
                    ModelToolCall {
                        provider_call_id: "provider-write-first".to_owned(),
                        tool_name: "write.local".to_owned(),
                        arguments: json!({"value": 1}),
                    },
                    ModelToolCall {
                        provider_call_id: "provider-read-second".to_owned(),
                        tool_name: "read.slow".to_owned(),
                        arguments: json!({"value": 2}),
                    },
                ],
            },
            usage: ModelUsage::default(),
        },
    )]));
    let first = Arc::new(ScriptedTool::new(
        "write.local",
        integer_value_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let (started_tx, started_rx) = mpsc::channel();
    let second = Arc::new(CancellableTool::read_only("read.slow", started_tx));
    let mut registry = ToolRegistry::new();
    registry.register(first.clone()).into_valid();
    registry.register(second).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads,
            provider,
            b"policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(registry))
        .with_tool_permission_policy(Arc::new(StaticToolPermissionPolicy::new(
            arcwise_contracts::PermissionDecision::Allow,
        ))),
    );
    let thread_id = ThreadId::generate();
    let session_id = SessionId::generate();
    let run_engine = engine.clone();
    let command = submit_command(&thread_id, &session_id, "cancel second Tool");
    let run_handle = std::thread::spawn(move || run_engine.submit_text(&command));

    let (run_id, second_call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    engine
        .request_stop(&stop_command(&thread_id, &run_id))
        .into_valid();
    let outcome = run_handle.join().into_valid().into_valid();

    assert_eq!(first.request_count(), 1);
    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::UserRequestedStop
    );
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
    let started_call_refs: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallStarted { call_ref, .. } => Some(call_ref),
            _ => None,
        })
        .collect();
    assert_eq!(started_call_refs.len(), 2);
    assert!(started_call_refs.contains(&&second_call_ref));
    assert!(
        started_call_refs
            .iter()
            .all(|call_ref| outcome.termination.affected_call_refs.contains(call_ref))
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
        Some(ExternalEffectState::Applied)
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-TOOL-001"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&run_id),
    )
    .into_valid();
}

#[test]
fn stopping_an_approved_batch_closes_every_not_dispatched_later_call() {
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
    let provider = Arc::new(arcwise_providers::ScriptedProvider::new(vec![Ok(
        ModelResponse {
            provider_request_id: "provider-approved-batch-cancel".to_owned(),
            directive: ModelDirective::ToolCalls {
                calls: vec![
                    ModelToolCall {
                        provider_call_id: "provider-slow-first".to_owned(),
                        tool_name: "write.slow".to_owned(),
                        arguments: json!({"value": 1}),
                    },
                    ModelToolCall {
                        provider_call_id: "provider-later-second".to_owned(),
                        tool_name: "write.later".to_owned(),
                        arguments: json!({"value": 2}),
                    },
                ],
            },
            usage: ModelUsage::default(),
        },
    )]));
    let (started_tx, started_rx) = mpsc::channel();
    let first = Arc::new(CancellableTool::local_mutation("write.slow", started_tx));
    let second = Arc::new(ScriptedTool::new(
        "write.later",
        integer_value_schema(),
        ToolEffectClass::LocalMutation,
        vec![Ok(ToolOutput {
            content: json!({"saved": true}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(first).into_valid();
    registry.register(second.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads,
            provider,
            b"policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(registry)),
    );
    let thread_id = ThreadId::generate();
    let session_id = SessionId::generate();
    let submit = submit_command(&thread_id, &session_id, "approve then stop batch");
    let interaction_id = match engine.submit_text(&submit) {
        Err(arcwise_runtime::EngineError::InteractionPending { interaction_id, .. }) => {
            interaction_id
        }
        Ok(_) => abort_with("expected the batch to wait for permission"),
        Err(error) => abort_with(&format!("unexpected submit failure: {error}")),
    };
    let pending = engine.pending_interactions().into_valid().remove(0);
    let response = respond_command(&submit, interaction_id, pending.interaction.request_hash);
    let run_engine = engine.clone();
    let run_handle = std::thread::spawn(move || run_engine.respond_interaction(&response));

    let (run_id, first_call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    engine
        .request_stop(&stop_command(&thread_id, &run_id))
        .into_valid();
    let outcome = run_handle.join().into_valid().into_valid();

    assert_eq!(second.request_count(), 0);
    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::UserRequestedStop
    );
    let events = ledger.replay(None, 500).into_valid();
    let started_call_refs: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallStarted { call_ref, .. } => Some(call_ref.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(started_call_refs.len(), 2);
    assert!(started_call_refs.contains(&first_call_ref));
    let terminal_call_refs: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallCompleted { call_ref, .. }
            | DomainEvent::ToolCallFailed { call_ref, .. }
            | DomainEvent::ToolCallAborted { call_ref, .. } => Some(call_ref.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(terminal_call_refs.len(), 2);
    assert!(
        started_call_refs
            .iter()
            .all(|call_ref| terminal_call_refs.contains(call_ref))
    );
    let later_abort = events.iter().find_map(|event| match &event.event {
        DomainEvent::ToolCallAborted {
            call_ref,
            tool_error_code,
            side_effect_status,
        } if call_ref != &first_call_ref => Some((tool_error_code, side_effect_status)),
        _ => None,
    });
    let Some((later_error_code, later_status)) = later_abort else {
        abort_with("expected the later Tool call to be aborted");
    };
    assert_eq!(later_error_code, "TOOL_BATCH_STOPPED_BEFORE_DISPATCH");
    assert_eq!(later_status.state, ExternalEffectState::NotDispatched);
    assert!(
        started_call_refs
            .iter()
            .all(|call_ref| outcome.termination.affected_call_refs.contains(call_ref))
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-TOOL-001"],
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
    name: String,
    effect_class: ToolEffectClass,
}

impl CancellableTool {
    fn new(started: mpsc::Sender<(RunId, CallRef)>) -> Self {
        Self {
            started: Mutex::new(started),
            name: "mutate.external".to_owned(),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
        }
    }

    fn read_only(name: &str, started: mpsc::Sender<(RunId, CallRef)>) -> Self {
        Self {
            started: Mutex::new(started),
            name: name.to_owned(),
            effect_class: ToolEffectClass::ReadOnly,
        }
    }

    fn local_mutation(name: &str, started: mpsc::Sender<(RunId, CallRef)>) -> Self {
        Self {
            started: Mutex::new(started),
            name: name.to_owned(),
            effect_class: ToolEffectClass::LocalMutation,
        }
    }
}

impl ToolExecutor for CancellableTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: self.name.clone(),
            argument_schema: integer_value_schema(),
            effect_class: self.effect_class,
            outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
            permission_requirements: Vec::new(),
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
        let external_effect_state = match self.effect_class {
            ToolEffectClass::ReadOnly => ExternalEffectState::NotApplicable,
            ToolEffectClass::LocalMutation
            | ToolEffectClass::IdempotentExternalMutation
            | ToolEffectClass::NonIdempotentExternalMutation => ExternalEffectState::OutcomeUnknown,
        };
        Err(ToolFailure {
            stable_code: match self.effect_class {
                ToolEffectClass::ReadOnly => "TOOL_CANCELLED_READ_ONLY",
                ToolEffectClass::LocalMutation
                | ToolEffectClass::IdempotentExternalMutation
                | ToolEffectClass::NonIdempotentExternalMutation => {
                    "TOOL_CANCELLED_OUTCOME_UNKNOWN"
                }
            }
            .to_owned(),
            safe_summary: "tool stopped before returning a result".to_owned(),
            external_effect_state,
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

fn integer_value_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {"value": {"type": "integer"}},
        "required": ["value"],
        "additionalProperties": false
    })
}

fn respond_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    interaction_id: arcwise_contracts::InteractionId,
    request_hash: arcwise_contracts::Sha256Digest,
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

fn abort_with(message: &str) -> ! {
    eprintln!("{message}");
    std::process::abort();
}
