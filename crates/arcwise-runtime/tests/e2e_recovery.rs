use std::fs;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

use arcwise_contracts::{
    AbandonExternalOutcomeCommand, ArtifactStatus, CallRef, ClientInstanceId, CommandEnvelope,
    CommandId, ContinuationReason, ContinueRunCommand, DiagnosticQuery, DiagnosticStatus,
    DomainEvent, DomainEventKind, EventScope, ExternalEffectState, ExternalOperationRef,
    ExternalOutcomeDisposition, ExternalOutcomeResolution, ExternalOutcomeSourceInput,
    IdempotencyKey, LineageNodeKind, ModelDirective, ModelFailure, ModelInputRole, ModelRequest,
    ModelResponse, ModelStreamEvent, ModelUsage, OperationKind, PayloadPurpose,
    ProviderCheckpointRef, QueryExternalOutcomeCommand, RequestId, ResolveExternalOutcomeCommand,
    RunId, RunStatus, RunTerminationKind, SessionId, Sha256Digest, SubmitTextCommand, ThreadId,
    ToolDescriptor, ToolEffectClass, ToolFailure, ToolOutcomeQueryFailure, ToolOutcomeQueryOutput,
    ToolOutcomeQueryRequest, ToolOutcomeQueryStatus, ToolOutcomeQuerySupport, ToolOutput,
    ToolRequest,
};
use arcwise_providers::{CancellationToken, ModelEventStream, ModelProvider, ScriptedProvider};
use arcwise_runtime::{
    DiagnosticStore, Engine, EngineError, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger,
    ToolExecutor, ToolRegistry, build_projection, build_run_trace,
};
use serde::Serialize;
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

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
    let reopened_diagnostics = Arc::new(DiagnosticStore::open(&diagnostic_path).into_valid());
    let reopened_engine = Engine::new(
        reopened_ledger.clone(),
        reopened_payloads,
        reopened_provider.clone(),
        b"policy".to_vec(),
        reopened_diagnostics.clone(),
    );

    let replayed_outcome = reopened_engine.submit_text(&command).into_valid();

    assert_eq!(replayed_outcome, first_outcome);
    assert_eq!(reopened_provider.request_count(), 0);
    let events = reopened_ledger.replay(None, 300).into_valid();
    assert_eq!(termination_count(&events, &first_outcome.run_id), 1);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-REC-001"],
        &events,
        reopened_diagnostics.as_ref(),
        std::slice::from_ref(&first_outcome.run_id),
    )
    .into_valid();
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
    assert_eq!(
        recovered[0].termination.affected_call_refs,
        vec![call_ref.clone()]
    );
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
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ModelAttemptAborted {
            call_ref: event_call_ref,
            attempt: 1,
            reason_code,
            usage,
            ..
        } if event.run_id.as_ref() == Some(&run_id)
            && event_call_ref == &call_ref
            && reason_code == "RUNTIME_RESTART"
            && usage == &ModelUsage::default()
    )));
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::Recovery),
        1
    );
    assert_eq!(
        event_count(&events, &run_id, RecoveryEventKind::Published),
        0
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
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
        diagnostics.clone(),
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-REC-003"],
        &events,
        diagnostics.as_ref(),
        &[predecessor_run_id, continued.run_id],
    )
    .into_valid();
}

#[test]
fn recovery_adopts_only_a_provider_verified_stream_checkpoint() {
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

    let continuation_provider = Arc::new(RecordingFinalProvider::new());
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        continuation_provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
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
    assert!(continuation_provider.request().is_some());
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
    assert_eq!(continuation.adopted_checkpoint_ref, last_checkpoint);
    let request = continuation_provider.request().into_present();
    assert_eq!(request.inputs.len(), 2);
    assert_eq!(request.inputs[0].role, ModelInputRole::User);
    assert_eq!(request.inputs[0].content, "recover open stream");
    assert_eq!(request.inputs[1].role, ModelInputRole::Assistant);
    assert_eq!(request.inputs[1].content, "可恢复🙂".repeat(20));
    assert_eq!(
        request.inputs[1].content_hash,
        Sha256Digest::hash_bytes(request.inputs[1].content.as_bytes())
    );
    assert!(after_continuation.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ModelRecoveryCheckpointVerified {
            checkpoint_ref,
            provider_checkpoint_ref,
            ..
        } if Some(checkpoint_ref) == last_checkpoint.as_ref()
            && provider_checkpoint_ref.as_str() == "provider-checkpoint-recovery-1"
    )));
    write_recovery_evidence(
        &after_continuation,
        &diagnostics,
        &run_id,
        &continued.run_id,
        continuation.adopted_checkpoint_ref.as_ref(),
    )
    .into_valid();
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
        .with_tools(Arc::new(registry))
        .with_tool_permission_policy(Arc::new(
            arcwise_runtime::StaticToolPermissionPolicy::new(
                arcwise_contracts::PermissionDecision::Allow,
            ),
        )),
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
    assert_eq!(
        ledger
            .replay(None, 300)
            .into_valid()
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolAttemptAborted { .. }))
            .count(),
        1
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
    let unsupported_query = recovery_engine
        .query_external_outcome(&generated_query_command(
            &command,
            run_id.clone(),
            tool_call_ref.clone(),
        ))
        .into_error();
    assert!(matches!(
        unsupported_query,
        EngineError::ExternalOutcomeQueryUnsupported(call_ref) if call_ref == tool_call_ref
    ));
    assert_eq!(
        ledger
            .replay(None, 300)
            .into_valid()
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ExternalOutcomeQueryStarted { .. }))
            .count(),
        0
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[run_id, continued.run_id],
    )
    .into_valid();
}

#[test]
fn provider_status_query_adopts_applied_result_without_replaying_the_external_action() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let active_provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-queryable-tool".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "external.queryable_write".to_owned(),
            arguments: json!({"value": 11}),
        },
        usage: ModelUsage::default(),
    })]));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let tool = Arc::new(QueryableRecoveryTool::new(started_tx, release_rx));
    let mut active_registry = ToolRegistry::new();
    active_registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let active_engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads.clone(),
            active_provider,
            b"policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(active_registry))
        .with_tool_permission_policy(Arc::new(
            arcwise_runtime::StaticToolPermissionPolicy::new(
                arcwise_contracts::PermissionDecision::Allow,
            ),
        )),
    );
    let command = generated_submit_command("perform the recoverable write");
    let worker_engine = active_engine.clone();
    let worker_command = command.clone();
    let worker = std::thread::spawn(move || worker_engine.submit_text(&worker_command));

    let (run_id, tool_call_ref, dispatched_operation_ref) =
        started_rx.recv_timeout(Duration::from_secs(5)).into_valid();
    let started_event = ledger
        .replay(None, 300)
        .into_valid()
        .into_iter()
        .find_map(|event| match event.event {
            DomainEvent::ToolCallStarted {
                call_ref,
                operation_ref,
                outcome_query_support,
                ..
            } if call_ref == tool_call_ref => Some((operation_ref, outcome_query_support)),
            _ => None,
        })
        .into_present();
    assert_eq!(started_event.0, Some(dispatched_operation_ref.clone()));
    assert_eq!(started_event.1, ToolOutcomeQuerySupport::OperationStatus);

    let continuation_provider = Arc::new(RecordingFinalProvider::new());
    let mut recovery_registry = ToolRegistry::new();
    recovery_registry.register(tool.clone()).into_valid();
    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        continuation_provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_tools(Arc::new(recovery_registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )));
    let recovered = recovery_engine.recover_incomplete_runs().into_valid();
    assert_eq!(recovered.len(), 1);
    assert_eq!(
        recovered[0]
            .termination
            .external_side_effect_status
            .operation_ref
            .as_ref(),
        Some(&dispatched_operation_ref)
    );
    release_tx.send(()).into_valid();
    let late = worker.join().into_valid().into_valid();
    assert_eq!(late.termination, recovered[0].termination);
    assert_eq!(tool.request_count(), 1);

    let query_command = generated_query_command(&command, run_id.clone(), tool_call_ref.clone());
    let resolved = recovery_engine
        .query_external_outcome(&query_command)
        .into_valid();
    let (source_revision_ref, source_hash) = match &resolved.disposition {
        ExternalOutcomeDisposition::Resolved {
            resolution: ExternalOutcomeResolution::Applied,
            source_revision_ref,
            source_content_hash,
        } => (source_revision_ref.clone(), source_content_hash.clone()),
        other => {
            eprintln!("expected an applied resolution, got {other:?}");
            std::process::abort();
        }
    };
    assert_eq!(tool.query_count(), 1);
    assert_eq!(tool.queried_operation_ref(), Some(dispatched_operation_ref));
    assert_eq!(
        recovery_engine
            .query_external_outcome(&query_command)
            .into_valid(),
        resolved
    );
    assert_eq!(tool.query_count(), 1);

    let continued = recovery_engine
        .continue_run(&generated_continue_command(&command, run_id.clone()))
        .into_valid();
    assert_eq!(
        continued.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    assert_eq!(tool.request_count(), 1);
    let model_request = continuation_provider.request().into_present();
    assert_eq!(model_request.inputs.len(), 2);
    assert_eq!(model_request.inputs[0].role, ModelInputRole::User);
    assert_eq!(model_request.inputs[1].role, ModelInputRole::Tool);
    assert_eq!(model_request.inputs[1].content_hash, source_hash);
    assert_eq!(
        model_request.inputs[1].content,
        r#"{"providerReceipt":"receipt-applied-11","result":{"value":11}}"#
    );

    let events = ledger.replay(None, 600).into_valid();
    let continuation = events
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
    assert_eq!(
        continuation.adopted_source_revision_refs,
        vec![source_revision_ref]
    );
    assert_eq!(continuation.adopted_call_refs, vec![tool_call_ref]);
    let combined_node = events
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::LineageNodeCreated(node)
                if event.run_id.as_ref() == Some(&continued.run_id)
                    && node.kind == LineageNodeKind::InputContribution =>
            {
                Some(node)
            }
            _ => None,
        })
        .into_present();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                &event.event,
                DomainEvent::DerivationEdgeCreated(edge)
                    if edge.child_node_id == combined_node.node_id
            ))
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event.event,
                DomainEvent::ExternalOutcomeQueryStarted { .. }
                    | DomainEvent::ExternalOutcomeQueryCompleted { .. }
            ))
            .count(),
        2
    );
    let query_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(run_id.clone()),
            operation_kind: Some(OperationKind::ExternalOutcomeQuery),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(query_diagnostics.len(), 1);
    assert_eq!(query_diagnostics[0].status, DiagnosticStatus::Succeeded);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[run_id, continued.run_id],
    )
    .into_valid();
}

#[test]
fn provider_status_query_failure_is_persisted_and_keeps_the_outcome_unresolved() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-query-failure-tool".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "external.query_failure".to_owned(),
            arguments: json!({"value": 12}),
        },
        usage: ModelUsage::default(),
    })]));
    let tool = Arc::new(ImmediateUnknownQueryableTool);
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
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
    let command = generated_submit_command("perform an uncertain write");
    let outcome = engine.submit_text(&command).into_valid();
    let call_ref = outcome
        .termination
        .affected_call_refs
        .last()
        .cloned()
        .into_present();
    let operation_ref = outcome
        .termination
        .external_side_effect_status
        .operation_ref
        .clone()
        .into_present();

    let query_command = generated_query_command(&command, outcome.run_id.clone(), call_ref.clone());
    let query_error = engine.query_external_outcome(&query_command).into_error();
    assert!(matches!(
        query_error,
        EngineError::ExternalOutcomeQueryFailed {
            call_ref: failed_call,
            stable_code,
            ..
        } if failed_call == call_ref && stable_code == "PROVIDER_STATUS_UNAVAILABLE"
    ));
    assert_eq!(
        engine.external_outcomes(&outcome.run_id).into_valid()[0].disposition,
        ExternalOutcomeDisposition::Unresolved
    );
    let events = ledger.replay(None, 300).into_valid();
    let query_events = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ExternalOutcomeQueryStarted { operation_ref, .. }
            | DomainEvent::ExternalOutcomeQueryFailed { operation_ref, .. } => Some(operation_ref),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(query_events, vec![&operation_ref, &operation_ref]);
    let query_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            operation_kind: Some(OperationKind::ExternalOutcomeQuery),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(query_diagnostics.len(), 1);
    assert_eq!(query_diagnostics[0].status, DiagnosticStatus::Failed);
    assert_eq!(
        query_diagnostics[0]
            .failure
            .as_ref()
            .map(|failure| failure.external_side_effect_status.operation_ref.as_ref()),
        Some(Some(&operation_ref))
    );
    assert!(matches!(
        engine.query_external_outcome(&query_command).into_error(),
        EngineError::ExternalOutcomeQueryFailed { stable_code, .. }
            if stable_code == "PROVIDER_STATUS_UNAVAILABLE"
    ));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn recovery_aborts_an_open_status_query_and_rejects_its_late_result() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-blocking-query-tool".to_owned(),
        directive: ModelDirective::ToolCall {
            tool_name: "external.blocking_status".to_owned(),
            arguments: json!({"value": 13}),
        },
        usage: ModelUsage::default(),
    })]));
    let (query_started_tx, query_started_rx) = mpsc::channel();
    let (query_release_tx, query_release_rx) = mpsc::channel();
    let tool = Arc::new(BlockingStatusQueryTool::new(
        query_started_tx,
        query_release_rx,
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads.clone(),
            provider,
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
    let command = generated_submit_command("perform a write before status recovery");
    let outcome = engine.submit_text(&command).into_valid();
    let call_ref = outcome
        .termination
        .affected_call_refs
        .last()
        .cloned()
        .into_present();
    let query_command = generated_query_command(&command, outcome.run_id.clone(), call_ref.clone());
    let worker_engine = engine.clone();
    let worker_command = query_command.clone();
    let worker = std::thread::spawn(move || worker_engine.query_external_outcome(&worker_command));
    query_started_rx
        .recv_timeout(Duration::from_secs(5))
        .into_valid();

    let recovery_engine = Engine::new(
        ledger.clone(),
        payloads,
        Arc::new(ScriptedProvider::new(Vec::new())),
        b"policy".to_vec(),
        diagnostics.clone(),
    );
    assert!(
        recovery_engine
            .recover_incomplete_runs()
            .into_valid()
            .is_empty()
    );
    query_release_tx.send(()).into_valid();
    assert!(matches!(
        worker.join().into_valid().into_error(),
        EngineError::ExternalOutcomeQueryAttemptInterrupted(interrupted)
            if interrupted == call_ref
    ));

    let events = ledger.replay(None, 300).into_valid();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ExternalOutcomeQueryAborted { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event.event,
                DomainEvent::ExternalOutcomeQueryCompleted { .. }
                    | DomainEvent::ExternalOutcomeQueryFailed { .. }
            ))
            .count(),
        0
    );
    let query_diagnostics = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            operation_kind: Some(OperationKind::ExternalOutcomeQuery),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(query_diagnostics.len(), 1);
    assert_eq!(query_diagnostics[0].status, DiagnosticStatus::Abandoned);
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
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
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        diagnostics.clone(),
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
    assert_eq!(first.artifacts[0].status, ArtifactStatus::Published);
    assert_eq!(ledger.load_projection().into_valid(), Some(first.clone()));

    ledger.clear_rebuildable_projection().into_valid();
    assert!(ledger.load_projection().into_valid().is_none());
    let rebuilt = ledger.rebuild_projection().into_valid();

    assert_eq!(rebuilt, first);
    assert_eq!(rebuilt.state_hash, first.state_hash);
    assert_eq!(rebuilt.as_of_commit_position, first.as_of_commit_position);
    let events = ledger.replay(None, 300).into_valid();
    evidence_support::write_runtime_domain_evidence(
        &["E2E-REPLAY-001"],
        &events,
        diagnostics.as_ref(),
        std::slice::from_ref(&outcome.run_id),
    )
    .into_valid();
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
        usage: ModelUsage::default(),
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
            2 => {
                self.step = 3;
                let content = "可恢复🙂".repeat(20);
                Ok(Some(ModelStreamEvent::RecoveryCheckpoint {
                    provider_checkpoint_ref: ProviderCheckpointRef::parse(
                        "provider-checkpoint-recovery-1",
                    )
                    .into_valid(),
                    cumulative_content_hash: Sha256Digest::hash_bytes(content.as_bytes()),
                    content_code_point_length: content.chars().count() as u64,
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
                    usage: ModelUsage::default(),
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

#[derive(Debug)]
struct QueryableRecoveryTool {
    started: Mutex<mpsc::Sender<(RunId, CallRef, ExternalOperationRef)>>,
    release: Mutex<mpsc::Receiver<()>>,
    request_count: AtomicUsize,
    query_count: AtomicUsize,
    queried_operation_ref: Mutex<Option<ExternalOperationRef>>,
}

impl QueryableRecoveryTool {
    fn new(
        started: mpsc::Sender<(RunId, CallRef, ExternalOperationRef)>,
        release: mpsc::Receiver<()>,
    ) -> Self {
        Self {
            started: Mutex::new(started),
            release: Mutex::new(release),
            request_count: AtomicUsize::new(0),
            query_count: AtomicUsize::new(0),
            queried_operation_ref: Mutex::new(None),
        }
    }

    fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }

    fn query_count(&self) -> usize {
        self.query_count.load(Ordering::Relaxed)
    }

    fn queried_operation_ref(&self) -> Option<ExternalOperationRef> {
        self.queried_operation_ref
            .lock()
            .map(|value| value.clone())
            .unwrap_or(None)
    }
}

impl ToolExecutor for QueryableRecoveryTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "external.queryable_write".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
            outcome_query_support: ToolOutcomeQuerySupport::OperationStatus,
            permission_requirements: Vec::new(),
        }
    }

    fn execute(
        &self,
        request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let operation_ref = request
            .operation_ref
            .clone()
            .ok_or_else(|| test_tool_state_failure(()))?;
        self.started
            .lock()
            .map_err(test_tool_state_failure)?
            .send((
                request.run_id.clone(),
                request.call_ref.clone(),
                operation_ref,
            ))
            .map_err(|_| test_tool_state_failure(()))?;
        self.release
            .lock()
            .map_err(test_tool_state_failure)?
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| test_tool_state_failure(()))?;
        Ok(ToolOutput {
            content: json!({"status": "late success"}),
        })
    }

    fn query_outcome(
        &self,
        request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        self.query_count.fetch_add(1, Ordering::Relaxed);
        let mut observed =
            self.queried_operation_ref
                .lock()
                .map_err(|_| ToolOutcomeQueryFailure {
                    stable_code: "TEST_QUERY_STATE_UNAVAILABLE".to_owned(),
                    safe_summary: "test query state is unavailable".to_owned(),
                    retryable: false,
                })?;
        *observed = Some(request.operation_ref.clone());
        Ok(ToolOutcomeQueryOutput {
            status: ToolOutcomeQueryStatus::Applied,
            content: json!({
                "providerReceipt": "receipt-applied-11",
                "result": {"value": 11}
            }),
        })
    }
}

#[derive(Debug)]
struct ImmediateUnknownQueryableTool;

impl ToolExecutor for ImmediateUnknownQueryableTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "external.query_failure".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
            outcome_query_support: ToolOutcomeQuerySupport::OperationStatus,
            permission_requirements: Vec::new(),
        }
    }

    fn execute(
        &self,
        _request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        Err(ToolFailure {
            stable_code: "WRITE_RESPONSE_LOST".to_owned(),
            safe_summary: "write response was lost after dispatch".to_owned(),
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
            stable_code: "PROVIDER_STATUS_UNAVAILABLE".to_owned(),
            safe_summary: "provider operation status is unavailable".to_owned(),
            retryable: true,
        })
    }
}

#[derive(Debug)]
struct BlockingStatusQueryTool {
    query_started: Mutex<mpsc::Sender<()>>,
    query_release: Mutex<mpsc::Receiver<()>>,
}

impl BlockingStatusQueryTool {
    fn new(query_started: mpsc::Sender<()>, query_release: mpsc::Receiver<()>) -> Self {
        Self {
            query_started: Mutex::new(query_started),
            query_release: Mutex::new(query_release),
        }
    }
}

impl ToolExecutor for BlockingStatusQueryTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "external.blocking_status".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::IdempotentExternalMutation,
            outcome_query_support: ToolOutcomeQuerySupport::OperationStatus,
            permission_requirements: Vec::new(),
        }
    }

    fn execute(
        &self,
        _request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        Err(ToolFailure {
            stable_code: "WRITE_RESPONSE_LOST".to_owned(),
            safe_summary: "write response was lost after dispatch".to_owned(),
            external_effect_state: ExternalEffectState::OutcomeUnknown,
            retryable: false,
        })
    }

    fn query_outcome(
        &self,
        _request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        self.query_started
            .lock()
            .map_err(test_query_state_failure)?
            .send(())
            .map_err(|_| test_query_state_failure(()))?;
        self.query_release
            .lock()
            .map_err(test_query_state_failure)?
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| test_query_state_failure(()))?;
        Ok(ToolOutcomeQueryOutput {
            status: ToolOutcomeQueryStatus::Pending,
            content: json!({"status": "late pending"}),
        })
    }
}

fn test_query_state_failure<T>(_error: T) -> ToolOutcomeQueryFailure {
    ToolOutcomeQueryFailure {
        stable_code: "TEST_QUERY_STATE_UNAVAILABLE".to_owned(),
        safe_summary: "test query state is unavailable".to_owned(),
        retryable: false,
    }
}

#[derive(Debug)]
struct RecordingFinalProvider {
    request: Mutex<Option<ModelRequest>>,
}

impl RecordingFinalProvider {
    fn new() -> Self {
        Self {
            request: Mutex::new(None),
        }
    }

    fn request(&self) -> Option<ModelRequest> {
        self.request
            .lock()
            .map(|value| value.clone())
            .unwrap_or(None)
    }
}

impl ModelProvider for RecordingFinalProvider {
    fn complete(
        &self,
        request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        let mut observed = self.request.lock().map_err(test_model_state_failure)?;
        if observed.is_some() {
            return Err(test_model_state_failure(()));
        }
        *observed = Some(request.clone());
        Ok(ModelResponse {
            provider_request_id: "provider-after-applied-query".to_owned(),
            directive: ModelDirective::FinalText {
                content: "continued with the verified applied result".to_owned(),
            },
            usage: ModelUsage::default(),
        })
    }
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
            outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
            permission_requirements: Vec::new(),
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

fn generated_query_command(
    submit: &CommandEnvelope<SubmitTextCommand>,
    run_id: RunId,
    call_ref: CallRef,
) -> CommandEnvelope<QueryExternalOutcomeCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: submit.client_instance_id.clone(),
        scope: submit.scope.clone(),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: QueryExternalOutcomeCommand {
            session_id: submit.payload.session_id.clone(),
            run_id,
            call_ref,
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

fn write_recovery_evidence(
    events: &[arcwise_contracts::EventEnvelope],
    diagnostics: &DiagnosticStore,
    predecessor_run_id: &RunId,
    continuation_run_id: &RunId,
    adopted_checkpoint_ref: Option<&arcwise_contracts::CheckpointRef>,
) -> Result<(), String> {
    let Some(directory) = std::env::var_os("ARCWISE_E2E_EVIDENCE_DIR") else {
        return Ok(());
    };
    if std::env::var("ARCWISE_E2E_SCENARIO").ok().as_deref() != Some("E2E-REC-002") {
        return Ok(());
    }
    let directory = std::path::PathBuf::from(directory);
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let predecessor_trace = build_run_trace(events, predecessor_run_id)
        .map_err(|error| format!("could not build predecessor trace: {error}"))?;
    let continuation_trace = build_run_trace(events, continuation_run_id)
        .map_err(|error| format!("could not build continuation trace: {error}"))?;
    let diagnostic_records = diagnostics
        .query(&DiagnosticQuery::default())
        .map_err(|error| format!("could not query recovery diagnostics: {error}"))?;
    let predecessor_termination_count = termination_count(events, predecessor_run_id);
    let continuation_termination_count = termination_count(events, continuation_run_id);
    let ledger = RecoveryLedgerEvidence {
        scenario_id: "E2E-REC-002",
        ledger_event_count: events.len(),
        predecessor_run_id,
        continuation_run_id,
        predecessor_termination_count,
        continuation_termination_count,
        adopted_checkpoint_ref,
    };
    let trace = RecoveryTraceEvidence {
        scenario_id: "E2E-REC-002",
        trace_event_count: predecessor_trace.events.len() + continuation_trace.events.len(),
        predecessor: predecessor_trace,
        continuation: continuation_trace,
    };
    let structured_log = RecoveryDiagnosticEvidence {
        scenario_id: "E2E-REC-002",
        structured_log_record_count: diagnostic_records.len(),
        records: diagnostic_records,
    };
    write_json(directory.join("E2E-REC-002.json"), &ledger)?;
    write_json(directory.join("trace-E2E-REC-002.json"), &trace)?;
    write_json(
        directory.join("structured-log-E2E-REC-002.json"),
        &structured_log,
    )?;
    Ok(())
}

fn write_json(path: std::path::PathBuf, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| error.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryLedgerEvidence<'a> {
    scenario_id: &'static str,
    ledger_event_count: usize,
    predecessor_run_id: &'a RunId,
    continuation_run_id: &'a RunId,
    predecessor_termination_count: usize,
    continuation_termination_count: usize,
    adopted_checkpoint_ref: Option<&'a arcwise_contracts::CheckpointRef>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryTraceEvidence {
    scenario_id: &'static str,
    trace_event_count: usize,
    predecessor: arcwise_contracts::RunTraceSummary,
    continuation: arcwise_contracts::RunTraceSummary,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryDiagnosticEvidence {
    scenario_id: &'static str,
    structured_log_record_count: usize,
    records: Vec<arcwise_contracts::OperationDiagnostic>,
}
