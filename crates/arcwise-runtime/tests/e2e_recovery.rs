use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

use arcwise_contracts::{
    AbandonExternalOutcomeCommand, CallRef, ClientInstanceId, CommandEnvelope, CommandId,
    ContinuationReason, ContinueRunCommand, DiagnosticQuery, DiagnosticStatus, DomainEvent,
    DomainEventKind, EventScope, ExternalEffectState, ExternalOutcomeDisposition,
    ExternalOutcomeResolution, ExternalOutcomeSourceInput, IdempotencyKey, ModelDirective,
    ModelFailure, ModelRequest, ModelResponse, ModelStreamEvent, ModelUsage, OperationKind,
    PayloadPurpose, RequestId, ResolveExternalOutcomeCommand, RunId, RunStatus, RunTerminationKind,
    SessionId, Sha256Digest, SubmitTextCommand, ThreadId, ToolDescriptor, ToolEffectClass,
    ToolFailure, ToolOutput, ToolRequest,
};
use arcwise_providers::{CancellationToken, ModelEventStream, ModelProvider, ScriptedProvider};
use arcwise_runtime::{
    DiagnosticStore, Engine, EngineError, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger,
    ToolExecutor, ToolRegistry, build_projection, build_run_trace,
};
use serde_json::json;

#[test]
fn committed_command_replays_after_reopen_without_repeating_model_effect() {
    let directory = tempfile::tempdir().into_valid();
    let ledger_path = directory.path().join("arcwise.sqlite");
    let payload_path = directory.path().join("payloads");
    let diagnostic_path = directory.path().join("diagnostics.sqlite3");
    let keys = Arc::new(InMemoryKeyStore::new());
    let command = fixed_submit_command();

    let first_ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
    let first_payloads = Arc::new(
        ProtectedPayloadStore::new(&payload_path, first_ledger.clone(), keys.clone()).into_valid(),
    );
    let first_provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-before-restart".to_owned(),
        directive: ModelDirective::FinalText {
            content: "durable answer".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let first_engine = Engine::new(
        first_ledger.clone(),
        first_payloads,
        first_provider.clone(),
        b"policy".to_vec(),
        Arc::new(DiagnosticStore::open(&diagnostic_path).into_valid()),
    );
    let first_outcome = first_engine.submit_text(&command).into_valid();
    assert_eq!(first_provider.request_count(), 1);
    drop(first_engine);
    drop(first_ledger);

    let reopened_ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
    let reopened_payloads = Arc::new(
        ProtectedPayloadStore::new(&payload_path, reopened_ledger.clone(), keys).into_valid(),
    );
    let reopened_provider = Arc::new(ScriptedProvider::new(Vec::new()));
    let reopened_engine = Engine::new(
        reopened_ledger.clone(),
        reopened_payloads,
        reopened_provider.clone(),
        b"policy".to_vec(),
        Arc::new(DiagnosticStore::open(&diagnostic_path).into_valid()),
    );

    let replayed_outcome = reopened_engine.submit_text(&command).into_valid();

    assert_eq!(replayed_outcome, first_outcome);
    assert_eq!(reopened_provider.request_count(), 0);
    let events = reopened_ledger.replay(None, 300).into_valid();
    assert_eq!(termination_count(&events, &first_outcome.run_id), 1);
}

#[test]
fn recovery_aborts_model_wait_and_rejects_the_late_worker_result() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let blocked_provider = Arc::new(RecoveryBlockingProvider::new(started_tx, release_rx));
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let active_engine = Arc::new(Engine::new(
        ledger.clone(),
        payloads.clone(),
        blocked_provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    ));
    let command = generated_submit_command("recover model boundary");
    let worker_engine = active_engine.clone();
    let worker_command = command.clone();
    let worker = std::thread::spawn(move || worker_engine.submit_text(&worker_command));

    let (run_id, call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let recovery_provider = Arc::new(ScriptedProvider::new(Vec::new()));
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        recovery_provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    let recovered = recovery_engine.recover_incomplete_runs().into_valid();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].run_id, run_id);
    assert_eq!(
        recovered[0].termination.kind,
        RunTerminationKind::RuntimeFailure
    );
    assert_eq!(recovered[0].termination.terminal_status, RunStatus::Aborted);
    let model_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(run_id.clone()),
            operation_kind: Some(OperationKind::ModelAttempt),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(model_diagnostics.len(), 1);
    assert_eq!(model_diagnostics[0].status, DiagnosticStatus::Abandoned);
    assert_eq!(recovered[0].termination.affected_call_refs, vec![call_ref]);
    assert_eq!(
        recovered[0].termination.external_side_effect_status.state,
        ExternalEffectState::NotApplicable
    );
    assert!(
        recovery_engine
            .recover_incomplete_runs()
            .into_valid()
            .is_empty()
    );
    release_tx.send(()).into_valid();
    let late_outcome = worker.join().into_valid().into_valid();

    assert_eq!(late_outcome.termination, recovered[0].termination);
    assert!(late_outcome.published_text.is_none());
    assert!(late_outcome.artifact_ref.is_none());
    assert_eq!(blocked_provider.request_count(), 1);
    assert_eq!(recovery_provider.request_count(), 0);
    let events = ledger.replay(None, 300).into_valid();
    assert_eq!(termination_count(&events, &run_id), 1);
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::ModelAborted),
        1
    );
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::Recovery),
        1
    );
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::Published),
        0
    );
}

#[test]
fn user_confirmed_recovery_creates_a_new_run_snapshot_with_a_predecessor_link() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let blocked_provider = Arc::new(RecoveryBlockingProvider::new(started_tx, release_rx));
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let active_engine = Arc::new(Engine::new(
        ledger.clone(),
        payloads.clone(),
        blocked_provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    ));
    let submit_command = generated_submit_command("continue from durable input");
    let worker_engine = active_engine.clone();
    let worker_command = submit_command.clone();
    let worker = std::thread::spawn(move || worker_engine.submit_text(&worker_command));

    let (predecessor_run_id, _) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let continuation_provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-recovery-continuation".to_owned(),
        directive: ModelDirective::FinalText {
            content: "continued answer".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        continuation_provider.clone(),
        b"policy".to_vec(),
        diagnostics,
    );
    let recovered = recovery_engine.recover_incomplete_runs().into_valid();
    assert_eq!(recovered.len(), 1);
    release_tx.send(()).into_valid();
    let late_outcome = worker.join().into_valid().into_valid();
    assert_eq!(late_outcome.run_id, predecessor_run_id);

    let continue_command = generated_continue_command(&submit_command, predecessor_run_id.clone());
    let continued = recovery_engine.continue_run(&continue_command).into_valid();
    assert_ne!(continued.run_id, predecessor_run_id);
    assert_eq!(
        continued.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    assert_eq!(continuation_provider.request_count(), 1);
    assert_eq!(
        recovery_engine.continue_run(&continue_command).into_valid(),
        continued
    );
    assert_eq!(continuation_provider.request_count(), 1);

    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(termination_count(&events, &predecessor_run_id), 1);
    assert_eq!(termination_count(&events, &continued.run_id), 1);
    assert_eq!(run_started_count(&events, &predecessor_run_id), 1);
    assert_eq!(run_started_count(&events, &continued.run_id), 1);
    let (snapshot, snapshot_hash) = events
        .iter()
        .find_map(|event| {
            (event.run_id.as_ref() == Some(&continued.run_id))
                .then_some(&event.event)
                .and_then(|event| match event {
                    DomainEvent::RunSnapshotResolved {
                        snapshot,
                        snapshot_hash,
                    } => Some((snapshot, snapshot_hash)),
                    _ => None,
                })
        })
        .into_present();
    assert_eq!(&snapshot.digest().into_valid(), snapshot_hash);
    let continuation = snapshot.continuation.as_ref().into_present();
    assert_eq!(continuation.reason, ContinuationReason::RuntimeRecovery);
    assert_eq!(continuation.predecessor_run_id, predecessor_run_id);
    assert_eq!(continuation.adopted_checkpoint_ref, None);
    assert!(events.iter().all(|event| {
        event.run_id.as_ref() != Some(&continued.run_id)
            || !matches!(
                &event.event,
                DomainEvent::MessageStarted {
                    snapshot_hash: message_snapshot_hash,
                    ..
                } if message_snapshot_hash != snapshot_hash
            )
    }));
    let projection = build_projection(&events).into_valid();
    let continued_view = projection
        .runs
        .iter()
        .find(|run| run.run_id == continued.run_id)
        .into_present();
    assert_eq!(&continued_view.snapshot_hash, snapshot_hash);
    assert_eq!(continued_view.snapshot.as_ref(), Some(snapshot));
}

#[test]
fn recovery_aborts_an_open_stream_at_its_last_durable_checkpoint() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let (durable_tx, durable_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let provider = Arc::new(RecoveryStreamingProvider::new(durable_tx, release_rx));
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let active_engine = Arc::new(Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
    ));
    let command = generated_submit_command("recover open stream");
    let worker_engine = active_engine.clone();
    let worker_command = command.clone();
    let worker = std::thread::spawn(move || worker_engine.submit_text(&worker_command));

    let run_id = durable_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let before_recovery = ledger.replay(None, 300).into_valid();
    let last_checkpoint = before_recovery
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            DomainEvent::MessageDelta { checkpoint_ref, .. } => Some(checkpoint_ref.clone()),
            _ => None,
        });
    assert!(last_checkpoint.is_some());
    assert_eq!(
        before_recovery
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::MessageAborted { .. }))
            .count(),
        0
    );

    let continuation_provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-after-open-stream-recovery".to_owned(),
        directive: ModelDirective::FinalText {
            content: "fresh answer after restart".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        continuation_provider.clone(),
        b"policy".to_vec(),
        diagnostics,
    );
    let recovered = recovery_engine.recover_incomplete_runs().into_valid();

    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].run_id, run_id);
    assert_eq!(
        recovered[0].termination.last_checkpoint_ref,
        last_checkpoint
    );
    let recovered_events = ledger.replay(None, 400).into_valid();
    assert_eq!(
        recovered_events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::MessageAborted { .. }))
            .count(),
        1
    );
    release_tx.send(()).into_valid();
    let late_outcome = worker.join().into_valid().into_valid();
    assert_eq!(late_outcome.termination, recovered[0].termination);
    assert_eq!(termination_count(&recovered_events, &run_id), 1);

    let continued = recovery_engine
        .continue_run(&generated_continue_command(&command, run_id.clone()))
        .into_valid();
    assert_ne!(continued.run_id, run_id);
    assert_eq!(continuation_provider.request_count(), 1);
    let after_continuation = ledger.replay(None, 500).into_valid();
    let continuation = after_continuation
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::RunSnapshotResolved { snapshot, .. }
                if event.run_id.as_ref() == Some(&continued.run_id) =>
            {
                snapshot.continuation.as_ref()
            }
            _ => None,
        })
        .into_present();
    assert_eq!(continuation.predecessor_run_id, run_id);
    assert_eq!(continuation.adopted_checkpoint_ref, None);
}

#[test]
fn recovery_marks_dispatched_mutating_tool_unknown_and_rejects_late_success() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-recovery-tool".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "external.write".to_owned(),
            arguments: json!({"value": 9}),
        },
        usage: ModelUsage::default(),
    })]));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let tool = Arc::new(RecoveryBlockingTool::new(started_tx, release_rx));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let active_engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads.clone(),
            provider.clone(),
            b"policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(registry)),
    );
    let command = generated_submit_command("recover tool boundary");
    let worker_engine = active_engine.clone();
    let worker_command = command.clone();
    let worker = std::thread::spawn(move || worker_engine.submit_text(&worker_command));

    let (run_id, tool_call_ref) = started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let recovery_provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-after-known-not-applied".to_owned(),
        directive: ModelDirective::FinalText {
            content: "continued after verified non-application".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        recovery_provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    let recovered = recovery_engine.recover_incomplete_runs().into_valid();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].run_id, run_id);
    assert_eq!(
        recovered[0].termination.affected_call_refs,
        vec![tool_call_ref.clone()]
    );
    assert_eq!(
        recovered[0].termination.external_side_effect_status.state,
        ExternalEffectState::OutcomeUnknown
    );
    let tool_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(run_id.clone()),
            operation_kind: Some(OperationKind::ToolExecution),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(tool_diagnostics.len(), 1);
    assert_eq!(tool_diagnostics[0].status, DiagnosticStatus::Abandoned);
    assert_eq!(
        tool_diagnostics[0]
            .failure
            .as_ref()
            .map(|failure| failure.external_side_effect_status.state),
        Some(ExternalEffectState::OutcomeUnknown)
    );
    release_tx.send(()).into_valid();
    let late_outcome = worker.join().into_valid().into_valid();

    assert_eq!(late_outcome.termination, recovered[0].termination);
    assert!(late_outcome.published_text.is_none());
    assert_eq!(provider.request_count(), 1);
    assert_eq!(recovery_provider.request_count(), 0);
    assert_eq!(tool.request_count(), 1);
    let event_count_before_blocked_continue = ledger.event_count().into_valid();
    let continuation_error = recovery_engine
        .continue_run(&generated_continue_command(&command, run_id.clone()))
        .into_error();
    assert!(matches!(
        continuation_error,
        EngineError::ContinuationBlockedByUnknownExternalEffect(blocked) if blocked == run_id
    ));
    assert_eq!(recovery_provider.request_count(), 0);
    assert_eq!(
        ledger.event_count().into_valid(),
        event_count_before_blocked_continue
    );

    let unknown = recovery_engine.external_outcomes(&run_id).into_valid();
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].call_ref, tool_call_ref);
    assert_eq!(
        unknown[0].disposition,
        ExternalOutcomeDisposition::Unresolved
    );

    let abandon_command =
        generated_abandon_command(&command, run_id.clone(), tool_call_ref.clone());
    let abandoned = recovery_engine
        .abandon_external_outcome(&abandon_command)
        .into_valid();
    assert_eq!(
        abandoned.disposition,
        ExternalOutcomeDisposition::Abandoned {
            reason_code: "USER_WILL_VERIFY_LATER".to_owned()
        }
    );
    let after_abandon = ledger.event_count().into_valid();
    assert_eq!(
        recovery_engine
            .abandon_external_outcome(&abandon_command)
            .into_valid(),
        abandoned
    );
    assert_eq!(ledger.event_count().into_valid(), after_abandon);
    let abandoned_continue = recovery_engine
        .continue_run(&generated_continue_command(&command, run_id.clone()))
        .into_error();
    assert!(matches!(
        abandoned_continue,
        EngineError::ContinuationRequiresFreshRunAfterAbandon(blocked) if blocked == run_id
    ));
    assert_eq!(recovery_provider.request_count(), 0);

    let source_body = "external receipt confirms no mutation was applied";
    let mut wrong_session_resolution = generated_resolution_command(
        &command,
        run_id.clone(),
        tool_call_ref.clone(),
        source_body,
        Sha256Digest::hash_bytes(source_body.as_bytes()),
    );
    wrong_session_resolution.payload.session_id = SessionId::generate();
    let before_wrong_session = ledger.event_count().into_valid();
    assert!(matches!(
        recovery_engine
            .resolve_external_outcome(&wrong_session_resolution)
            .into_error(),
        EngineError::ExternalOutcomeSessionMismatch
    ));
    assert_eq!(ledger.event_count().into_valid(), before_wrong_session);

    let invalid_resolution = generated_resolution_command(
        &command,
        run_id.clone(),
        tool_call_ref.clone(),
        source_body,
        Sha256Digest::hash_bytes(b"different source"),
    );
    let before_invalid_resolution = ledger.event_count().into_valid();
    assert!(matches!(
        recovery_engine
            .resolve_external_outcome(&invalid_resolution)
            .into_error(),
        EngineError::ExternalOutcomeSourceHashMismatch
    ));
    assert_eq!(ledger.event_count().into_valid(), before_invalid_resolution);

    let resolution_command = generated_resolution_command(
        &command,
        run_id.clone(),
        tool_call_ref.clone(),
        source_body,
        Sha256Digest::hash_bytes(source_body.as_bytes()),
    );
    let resolved = recovery_engine
        .resolve_external_outcome(&resolution_command)
        .into_valid();
    assert!(matches!(
        resolved.disposition,
        ExternalOutcomeDisposition::Resolved {
            resolution: ExternalOutcomeResolution::KnownNotApplied,
            ..
        }
    ));
    let after_resolution = ledger.event_count().into_valid();
    assert_eq!(
        recovery_engine
            .resolve_external_outcome(&resolution_command)
            .into_valid(),
        resolved
    );
    assert_eq!(ledger.event_count().into_valid(), after_resolution);
    let reconciliation_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(run_id.clone()),
            operation_kind: Some(OperationKind::ExternalOutcomeReconciliation),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(reconciliation_diagnostics.len(), 2);
    assert!(
        reconciliation_diagnostics
            .iter()
            .all(|record| record.status == DiagnosticStatus::Succeeded)
    );

    let source_payload_ref = ledger
        .replay(None, 300)
        .into_valid()
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::SourceCaptured { payload_ref, .. } => Some(payload_ref.clone()),
            _ => None,
        })
        .into_present();
    assert_eq!(
        payloads
            .open(
                &source_payload_ref,
                &command.payload.session_id,
                PayloadPurpose::Source,
            )
            .into_valid(),
        source_body.as_bytes()
    );

    let continued = recovery_engine
        .continue_run(&generated_continue_command(&command, run_id.clone()))
        .into_valid();
    assert_ne!(continued.run_id, run_id);
    assert_eq!(
        continued.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    assert_eq!(recovery_provider.request_count(), 1);
    let events = ledger.replay(None, 300).into_valid();
    let event_json = serde_json::to_string(&events).into_valid();
    assert!(!event_json.contains(source_body));
    let trace = build_run_trace(&events, &run_id).into_valid();
    trace.validate_hash().into_valid();
    assert!(
        trace
            .events
            .iter()
            .any(|event| event.kind == DomainEventKind::SourceCaptured)
    );
    assert!(
        trace
            .events
            .iter()
            .any(|event| event.kind == DomainEventKind::ExternalOutcomeResolved)
    );
    let projection = build_projection(&events).into_valid();
    let predecessor_view = projection
        .runs
        .iter()
        .find(|view| view.run_id == run_id)
        .into_present();
    assert_eq!(
        predecessor_view
            .termination
            .as_ref()
            .into_present()
            .external_side_effect_status
            .state,
        ExternalEffectState::OutcomeUnknown
    );
    assert_eq!(termination_count(&events, &run_id), 1);
    assert_eq!(run_started_count(&events, &run_id), 1);
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::ToolAborted),
        1
    );
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::ToolCompleted),
        0
    );
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::Published),
        0
    );
}

#[test]
fn run_message_and_artifact_projection_rebuilds_from_ledger_with_same_hash() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-projection".to_owned(),
        directive: ModelDirective::FinalText {
            content: "答案🙂".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        Arc::new(DiagnosticStore::open_in_memory().into_valid()),
    );
    let outcome = engine
        .submit_text(&generated_submit_command("问题e\u{301}"))
        .into_valid();

    let first = ledger.rebuild_projection().into_valid();
    assert_eq!(first.runs.len(), 1);
    assert_eq!(first.runs[0].run_id, outcome.run_id);
    assert_eq!(first.runs[0].status, RunStatus::Completed);
    assert_eq!(first.messages.len(), 2);
    assert!(first.messages.iter().all(|message| message.complete));
    assert_eq!(first.artifacts.len(), 1);
    assert!(first.artifacts[0].published);
    assert_eq!(ledger.load_projection().into_valid(), Some(first.clone()));

    ledger.clear_rebuildable_projection().into_valid();
    assert!(ledger.load_projection().into_valid().is_none());
    let rebuilt = ledger.rebuild_projection().into_valid();

    assert_eq!(rebuilt, first);
    assert_eq!(rebuilt.state_hash, first.state_hash);
    assert_eq!(rebuilt.as_of_commit_position, first.as_of_commit_position);
}

#[derive(Debug)]
struct RecoveryBlockingProvider {
    started: Mutex<mpsc::Sender<(RunId, CallRef)>>,
    release: Mutex<mpsc::Receiver<()>>,
    request_count: AtomicUsize,
}

impl RecoveryBlockingProvider {
    fn new(started: mpsc::Sender<(RunId, CallRef)>, release: mpsc::Receiver<()>) -> Self {
        Self {
            started: Mutex::new(started),
            release: Mutex::new(release),
            request_count: AtomicUsize::new(0),
        }
    }

    fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }
}

impl ModelProvider for RecoveryBlockingProvider {
    fn complete(
        &self,
        request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let sender = self.started.lock().map_err(test_model_state_failure)?;
        sender
            .send((request.run_id.clone(), request.call_ref.clone()))
            .map_err(|_| test_model_state_failure(()))?;
        let release = self.release.lock().map_err(test_model_state_failure)?;
        release
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| test_model_state_failure(()))?;
        Ok(ModelResponse {
            provider_request_id: "provider-late-after-recovery".to_owned(),
            directive: ModelDirective::FinalText {
                content: "must not publish".to_owned(),
            },
            usage: ModelUsage::default(),
        })
    }
}

fn test_model_state_failure<T>(_error: T) -> ModelFailure {
    ModelFailure {
        provider_request_id: None,
        stable_code: "TEST_PROVIDER_STATE_UNAVAILABLE".to_owned(),
        safe_summary: "test provider state is unavailable".to_owned(),
        retryable: false,
    }
}

#[derive(Debug)]
struct RecoveryStreamingProvider {
    durable: Mutex<Option<mpsc::Sender<RunId>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl RecoveryStreamingProvider {
    fn new(durable: mpsc::Sender<RunId>, release: mpsc::Receiver<()>) -> Self {
        Self {
            durable: Mutex::new(Some(durable)),
            release: Mutex::new(Some(release)),
        }
    }
}

impl ModelProvider for RecoveryStreamingProvider {
    fn complete(
        &self,
        _request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        Err(test_model_state_failure(()))
    }

    fn stream(
        &self,
        request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Box<dyn ModelEventStream>, ModelFailure> {
        let durable = self
            .durable
            .lock()
            .map_err(test_model_state_failure)?
            .take()
            .ok_or_else(|| test_model_state_failure(()))?;
        let release = self
            .release
            .lock()
            .map_err(test_model_state_failure)?
            .take()
            .ok_or_else(|| test_model_state_failure(()))?;
        Ok(Box::new(RecoveryModelEventStream {
            run_id: request.run_id.clone(),
            durable,
            release,
            step: 0,
        }))
    }
}

struct RecoveryModelEventStream {
    run_id: RunId,
    durable: mpsc::Sender<RunId>,
    release: mpsc::Receiver<()>,
    step: u8,
}

impl ModelEventStream for RecoveryModelEventStream {
    fn next_event(
        &mut self,
        _cancellation: &CancellationToken,
    ) -> Result<Option<ModelStreamEvent>, ModelFailure> {
        match self.step {
            0 => {
                self.step = 1;
                Ok(Some(ModelStreamEvent::Started {
                    provider_request_id: "provider-recovery-stream".to_owned(),
                }))
            }
            1 => {
                self.step = 2;
                Ok(Some(ModelStreamEvent::TextDelta {
                    content: "可恢复🙂".repeat(20),
                }))
            }
            _ => {
                self.durable
                    .send(self.run_id.clone())
                    .map_err(test_model_state_failure)?;
                self.release
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(test_model_state_failure)?;
                Err(ModelFailure {
                    provider_request_id: Some("provider-recovery-stream".to_owned()),
                    stable_code: "MODEL_STREAM_RELEASED_AFTER_RECOVERY".to_owned(),
                    safe_summary: "model stream resumed after recovery".to_owned(),
                    retryable: false,
                })
            }
        }
    }
}

#[derive(Debug)]
struct RecoveryBlockingTool {
    started: Mutex<mpsc::Sender<(RunId, CallRef)>>,
    release: Mutex<mpsc::Receiver<()>>,
    request_count: AtomicUsize,
}

impl RecoveryBlockingTool {
    fn new(started: mpsc::Sender<(RunId, CallRef)>, release: mpsc::Receiver<()>) -> Self {
        Self {
            started: Mutex::new(started),
            release: Mutex::new(release),
            request_count: AtomicUsize::new(0),
        }
    }

    fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }
}

impl ToolExecutor for RecoveryBlockingTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "external.write".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
        }
    }

    fn execute(
        &self,
        request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let sender = self.started.lock().map_err(test_tool_state_failure)?;
        sender
            .send((request.run_id.clone(), request.call_ref.clone()))
            .map_err(|_| test_tool_state_failure(()))?;
        let release = self.release.lock().map_err(test_tool_state_failure)?;
        release
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| test_tool_state_failure(()))?;
        Ok(ToolOutput {
            content: json!({"status": "late success"}),
        })
    }
}

fn test_tool_state_failure<T>(_error: T) -> ToolFailure {
    ToolFailure {
        stable_code: "TEST_TOOL_STATE_UNAVAILABLE".to_owned(),
        safe_summary: "test tool state is unavailable".to_owned(),
        external_effect_state: ExternalEffectState::OutcomeUnknown,
        retryable: false,
    }
}

#[derive(Clone, Copy)]
enum RecoveryEventKind {
    ModelAborted,
    ToolAborted,
    ToolCompleted,
    Recovery,
    Published,
}

fn event_count(
    events: &[arcwise_contracts::EventEnvelope],
    run_id: &RunId,
    kind: RecoveryEventKind,
) -> usize {
    events
        .iter()
        .filter(|event| {
            event.run_id.as_ref() == Some(run_id)
                && matches!(
                    (kind, &event.event),
                    (
                        RecoveryEventKind::ModelAborted,
                        DomainEvent::ModelCallAborted { .. }
                    ) | (
                        RecoveryEventKind::ToolAborted,
                        DomainEvent::ToolCallAborted { .. }
                    ) | (
                        RecoveryEventKind::ToolCompleted,
                        DomainEvent::ToolCallCompleted { .. }
                    ) | (
                        RecoveryEventKind::Recovery,
                        DomainEvent::RunRecoveryAborted { .. }
                    ) | (
                        RecoveryEventKind::Published,
                        DomainEvent::ArtifactPublished { .. }
                    )
                )
        })
        .count()
}

fn termination_count(events: &[arcwise_contracts::EventEnvelope], run_id: &RunId) -> usize {
    events
        .iter()
        .filter(|event| {
            event.run_id.as_ref() == Some(run_id)
                && matches!(event.event, DomainEvent::RunTerminated(_))
        })
        .count()
}

fn run_started_count(events: &[arcwise_contracts::EventEnvelope], run_id: &RunId) -> usize {
    events
        .iter()
        .filter(|event| {
            event.run_id.as_ref() == Some(run_id)
                && matches!(event.event, DomainEvent::RunStarted { .. })
        })
        .count()
}

fn fixed_submit_command() -> CommandEnvelope<SubmitTextCommand> {
    CommandEnvelope {
        request_id: RequestId::parse("request-recovery-1").into_valid(),
        command_id: CommandId::parse("command-recovery-1").into_valid(),
        idempotency_key: IdempotencyKey::parse("idempotency-recovery-1").into_valid(),
        client_instance_id: ClientInstanceId::parse("client-recovery-1").into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-recovery-1").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: SessionId::parse("session-recovery-1").into_valid(),
            text: "durable question".to_owned(),
        },
    }
}

fn generated_submit_command(text: &str) -> CommandEnvelope<SubmitTextCommand> {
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

fn generated_continue_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    predecessor_run_id: RunId,
) -> CommandEnvelope<ContinueRunCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: submit.client_instance_id.clone(),
        scope: submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: ContinueRunCommand {
            session_id: submit.payload.session_id.clone(),
            predecessor_run_id,
        },
    }
}

fn generated_abandon_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    run_id: RunId,
    call_ref: CallRef,
) -> CommandEnvelope<AbandonExternalOutcomeCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: submit.client_instance_id.clone(),
        scope: submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: AbandonExternalOutcomeCommand {
            run_id,
            call_ref,
            reason_code: "USER_WILL_VERIFY_LATER".to_owned(),
        },
    }
}

fn generated_resolution_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    run_id: RunId,
    call_ref: CallRef,
    content: &str,
    content_hash: Sha256Digest,
) -> CommandEnvelope<ResolveExternalOutcomeCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: submit.client_instance_id.clone(),
        scope: submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: ResolveExternalOutcomeCommand {
            session_id: submit.payload.session_id.clone(),
            run_id,
            call_ref,
            resolution: ExternalOutcomeResolution::KnownNotApplied,
            source: ExternalOutcomeSourceInput {
                media_type: "text/plain".to_owned(),
                content: content.to_owned(),
                content_hash,
            },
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

trait IntoError<E> {
    fn into_error(self) -> E;
}

impl<T, E> IntoError<E> for Result<T, E> {
    fn into_error(self) -> E {
        match self {
            Ok(_) => {
                eprintln!("expected an error");
                std::process::abort();
            }
            Err(error) => error,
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
