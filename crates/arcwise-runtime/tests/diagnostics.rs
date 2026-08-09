use arcwise_contracts::{
    CallRef, CommandId, DiagnosticContext, DiagnosticFailure, DiagnosticOutcome, DiagnosticPayload,
    DiagnosticQuery, DiagnosticStatus, ErrorCode, EventId, ExternalSideEffectStatus, FailureClass,
    OperationKind, OperationStage, PayloadRef, RunId, Sha256Digest, ThreadId, Timestamp, TraceId,
    TurnId,
};
use arcwise_runtime::{
    DiagnosticStore, DiagnosticStoreError, NewOperationDiagnostic, TerminalDiagnostic,
};

#[test]
fn diagnostic_stream_queries_attempt_tree_and_retains_tombstone_after_restart() {
    let directory = tempfile::tempdir().into_valid();
    let path = directory.path().join("diagnostics.sqlite3");
    let trace_id = TraceId::parse("trace-diagnostic-1").into_valid();
    let call_ref = CallRef::parse("call-diagnostic-1").into_valid();
    let payload_ref = PayloadRef::parse("payload-diagnostic-1").into_valid();
    let payload_hash = Sha256Digest::hash_bytes(b"protected diagnostic payload");
    let context = DiagnosticContext {
        scenario_id: Some("E2E-OBS-002".to_owned()),
        trace_id: Some(trace_id.clone()),
        thread_id: Some(ThreadId::parse("thread-diagnostic-1").into_valid()),
        run_id: Some(RunId::parse("run-diagnostic-1").into_valid()),
        turn_id: Some(TurnId::parse("turn-diagnostic-1").into_valid()),
        call_ref: Some(call_ref.clone()),
        command_id: Some(CommandId::parse("command-diagnostic-1").into_valid()),
        resource_refs: vec![call_ref.to_string()],
        ..DiagnosticContext::default()
    };
    let store = DiagnosticStore::open(&path).into_valid();
    let parent = store
        .start(NewOperationDiagnostic {
            context: context.clone(),
            parent_diagnostic_id: None,
            operation_kind: OperationKind::ModelAttempt,
            stage: OperationStage::ExternalCall,
            resource_refs: vec![call_ref.to_string()],
            started_at: Timestamp::from_unix_millis(1),
            attempt: 1,
            payload: Some(DiagnosticPayload {
                payload_ref: Some(payload_ref.clone()),
                payload_hash: payload_hash.clone(),
                tombstoned: false,
            }),
        })
        .into_valid();
    let child = store
        .start(NewOperationDiagnostic {
            context,
            parent_diagnostic_id: Some(parent.clone()),
            operation_kind: OperationKind::ProvenanceValidation,
            stage: OperationStage::ResultValidation,
            resource_refs: vec!["artifact-candidate-1".to_owned()],
            started_at: Timestamp::from_unix_millis(2),
            attempt: 1,
            payload: None,
        })
        .into_valid();
    store
        .finish(
            &child,
            TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: Timestamp::from_unix_millis(3),
                ledger_event_refs: vec![EventId::parse("event-diagnostic-child").into_valid()],
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: ErrorCode::ProvenanceCoverageGap,
                    failure_class: FailureClass::Provenance,
                    safe_summary: "origin coverage is incomplete".to_owned(),
                    cause_diagnostic_id: Some(parent.clone()),
                    provider_error_ref: None,
                    external_side_effect_status: ExternalSideEffectStatus::none(
                        Timestamp::from_unix_millis(3),
                    ),
                }),
            },
        )
        .into_valid();
    store
        .finish(
            &parent,
            TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: Timestamp::from_unix_millis(4),
                ledger_event_refs: vec![EventId::parse("event-diagnostic-parent").into_valid()],
                outcome: DiagnosticOutcome {
                    provider_request_id: Some("provider-request-diagnostic-1".to_owned()),
                    ..DiagnosticOutcome::default()
                },
                failure: Some(DiagnosticFailure {
                    error_code: ErrorCode::PublicationRejected,
                    failure_class: FailureClass::Provenance,
                    safe_summary: "publication was rejected".to_owned(),
                    cause_diagnostic_id: Some(child.clone()),
                    provider_error_ref: None,
                    external_side_effect_status: ExternalSideEffectStatus::none(
                        Timestamp::from_unix_millis(4),
                    ),
                }),
            },
        )
        .into_valid();
    drop(store);

    let reopened = DiagnosticStore::open(&path).into_valid();
    let failures = reopened
        .query(&DiagnosticQuery {
            resource_ref: Some(call_ref.to_string()),
            status: Some(DiagnosticStatus::Failed),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].diagnostic_id, parent);
    assert_eq!(failures[0].trace_id, trace_id);
    assert_eq!(
        failures[0]
            .failure
            .as_ref()
            .map(|failure| &failure.error_code),
        Some(&ErrorCode::PublicationRejected)
    );
    let tree = reopened.get_tree(&call_ref.to_string()).into_valid();
    assert_eq!(tree.len(), 2);
    assert!(tree.iter().any(|record| record.diagnostic_id == child));

    reopened.tombstone_payload(&parent).into_valid();
    let tombstoned = reopened.get(&parent).into_valid().into_present();
    assert_eq!(
        tombstoned.payload,
        Some(DiagnosticPayload {
            payload_ref: None,
            payload_hash,
            tombstoned: true,
        })
    );
}

#[test]
fn diagnostic_lifecycle_rejects_invalid_or_duplicate_terminal_events() {
    let store = DiagnosticStore::open_in_memory().into_valid();
    let context = DiagnosticContext {
        trace_id: Some(TraceId::parse("trace-lifecycle-1").into_valid()),
        ..DiagnosticContext::default()
    };
    let parent = store
        .start(NewOperationDiagnostic {
            context: context.clone(),
            parent_diagnostic_id: None,
            operation_kind: OperationKind::ModelAttempt,
            stage: OperationStage::ExternalCall,
            resource_refs: vec!["call-lifecycle-1".to_owned()],
            started_at: Timestamp::from_unix_millis(1),
            attempt: 1,
            payload: None,
        })
        .into_valid();
    let child = store
        .start(NewOperationDiagnostic {
            context,
            parent_diagnostic_id: Some(parent.clone()),
            operation_kind: OperationKind::ProvenanceValidation,
            stage: OperationStage::ResultValidation,
            resource_refs: vec!["candidate-lifecycle-1".to_owned()],
            started_at: Timestamp::from_unix_millis(2),
            attempt: 1,
            payload: None,
        })
        .into_valid();

    let parent_early = store.finish(&parent, succeeded_at(3));
    assert!(matches!(
        parent_early,
        Err(DiagnosticStoreError::ChildStillStarted(ref diagnostic_id)) if diagnostic_id == &child
    ));
    let child_failed_without_detail = store.finish(
        &child,
        TerminalDiagnostic {
            status: DiagnosticStatus::Failed,
            ended_at: Timestamp::from_unix_millis(3),
            ledger_event_refs: Vec::new(),
            outcome: DiagnosticOutcome::default(),
            failure: None,
        },
    );
    assert_eq!(
        child_failed_without_detail,
        Err(DiagnosticStoreError::FailureRequired)
    );
    store.finish(&child, succeeded_at(3)).into_valid();
    store.finish(&parent, succeeded_at(4)).into_valid();
    assert!(matches!(
        store.finish(&parent, succeeded_at(5)),
        Err(DiagnosticStoreError::DiagnosticAlreadyTerminal(ref diagnostic_id))
            if diagnostic_id == &parent
    ));
}

#[test]
fn diagnostic_start_requires_explicit_trace_context() {
    let store = DiagnosticStore::open_in_memory().into_valid();
    let result = store.start(NewOperationDiagnostic {
        context: DiagnosticContext::default(),
        parent_diagnostic_id: None,
        operation_kind: OperationKind::LedgerAppend,
        stage: OperationStage::Persistence,
        resource_refs: vec!["store-1".to_owned()],
        started_at: Timestamp::from_unix_millis(1),
        attempt: 1,
        payload: None,
    });

    assert_eq!(result, Err(DiagnosticStoreError::ContextMissingTraceId));
}

fn succeeded_at(ended_at: i64) -> TerminalDiagnostic {
    TerminalDiagnostic {
        status: DiagnosticStatus::Succeeded,
        ended_at: Timestamp::from_unix_millis(ended_at),
        ledger_event_refs: Vec::new(),
        outcome: DiagnosticOutcome::default(),
        failure: None,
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
