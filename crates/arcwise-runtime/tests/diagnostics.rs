use arcwise_contracts::{
    CallRef, CommandId, DiagnosticContext, DiagnosticFailure, DiagnosticHealthComponent,
    DiagnosticHealthQuery, DiagnosticOutcome, DiagnosticPayload, DiagnosticQuery, DiagnosticStatus,
    ErrorCode, EventId, ExternalSideEffectStatus, FailureClass, OperationDiagnostic, OperationKind,
    OperationStage, PayloadRef, RunId, Sha256Digest, ThreadId, Timestamp, TraceId, TurnId,
};
use arcwise_runtime::{
    DiagnosticBoundaryAttempt, DiagnosticStore, DiagnosticStoreError, NewDiagnosticHealthFailure,
    NewOperationDiagnostic, TerminalDiagnostic,
};
use rusqlite::{Connection, params};

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn diagnostic_stream_queries_attempt_tree_and_retains_tombstone_after_restart() {
    let directory = tempfile::tempdir().into_valid();
    let path = directory.path().join("diagnostics.sqlite3");
    let trace_id = TraceId::parse("trace-diagnostic-1").into_valid();
    let call_ref = CallRef::parse("call-diagnostic-1").into_valid();
    let payload_ref = PayloadRef::parse("payload-diagnostic-1").into_valid();
    let payload_hash = Sha256Digest::hash_bytes(b"protected diagnostic payload");
    let context = DiagnosticContext {
        scenario_id: Some("E2E-OBS-003".to_owned()),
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
    evidence_support::write_runtime_domain_evidence(&["E2E-OBS-003"], &[], &reopened, &[])
        .into_valid();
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
        context: DiagnosticContext {
            scenario_id: Some("E2E-OBS-003".to_owned()),
            resource_refs: vec!["secret-resource".to_owned()],
            ..DiagnosticContext::default()
        },
        parent_diagnostic_id: None,
        operation_kind: OperationKind::LedgerAppend,
        stage: OperationStage::Persistence,
        resource_refs: vec!["store-1".to_owned()],
        started_at: Timestamp::from_unix_millis(1),
        attempt: 1,
        payload: None,
    });

    let failure = boundary_failure(result);
    assert_eq!(failure.component, DiagnosticHealthComponent::Context);
    assert_eq!(failure.error_code, ErrorCode::DiagnosticContextInvalid);
    assert_eq!(failure.safe_summary, "diagnostic context validation failed");

    let records = store
        .query_health(&DiagnosticHealthQuery {
            health_id: Some(failure.health_id.clone()),
            ..DiagnosticHealthQuery::default()
        })
        .into_valid();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].component, DiagnosticHealthComponent::Context);
    assert_eq!(records[0].scenario_id.as_deref(), Some("E2E-OBS-003"));
    assert_eq!(records[0].trace_id, None);
    assert_eq!(records[0].resource_refs, vec!["secret-resource", "store-1"]);
    assert!(!format!("{failure:?} {records:?}").contains("protected body"));
}

#[test]
fn corrupted_main_stream_returns_schema_failure_while_health_stream_remains_queryable() {
    let directory = tempfile::tempdir().into_valid();
    let path = directory.path().join("corrupted-diagnostics.sqlite3");
    let store = DiagnosticStore::open(&path).into_valid();
    let diagnostic_id = store
        .start(valid_new_diagnostic("trace-corruption", 1))
        .into_valid();
    drop(store);

    let connection = Connection::open(&path).into_valid();
    connection
        .execute(
            "UPDATE diagnostic_events SET event_json = ?1 WHERE diagnostic_id = ?2",
            params![
                r#"{"protectedBody":"must never enter health records"}"#,
                diagnostic_id.as_str()
            ],
        )
        .into_valid();
    drop(connection);

    let reopened = DiagnosticStore::open(&path).into_valid();
    let result = reopened.query(&DiagnosticQuery {
        trace_id: Some(TraceId::parse("trace-corruption").into_valid()),
        resource_ref: Some("resource-trace-corruption".to_owned()),
        ..DiagnosticQuery::default()
    });
    let failure = boundary_failure(result);
    assert_eq!(failure.component, DiagnosticHealthComponent::Schema);
    assert_eq!(failure.error_code, ErrorCode::DiagnosticSchemaInvalid);

    let health = reopened
        .query_health(&DiagnosticHealthQuery {
            health_id: Some(failure.health_id),
            ..DiagnosticHealthQuery::default()
        })
        .into_valid();
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].component, DiagnosticHealthComponent::Schema);
    assert_eq!(
        health[0].safe_summary,
        "diagnostic schema validation failed"
    );
    assert!(!format!("{health:?}").contains("must never enter health records"));
}

#[test]
fn guarded_redaction_and_exporter_failures_are_typed_and_queryable() {
    let store = DiagnosticStore::open_in_memory().into_valid();
    let context = health_context("trace-boundary");

    let redaction = store.run_health_checked(
        DiagnosticBoundaryAttempt {
            component: DiagnosticHealthComponent::Redaction,
            context: context.clone(),
            resource_refs: vec!["diagnostic-export-plan".to_owned()],
            occurred_at: Timestamp::from_unix_millis(10),
        },
        || -> Result<(), &'static str> { Err("credential=protected") },
    );
    let redaction_failure = boundary_failure(redaction);
    assert_eq!(
        redaction_failure.error_code,
        ErrorCode::DiagnosticRedactionFailure
    );

    let exporter = store.run_health_checked(
        DiagnosticBoundaryAttempt {
            component: DiagnosticHealthComponent::Exporter,
            context,
            resource_refs: vec!["diagnostic-export-plan".to_owned()],
            occurred_at: Timestamp::from_unix_millis(11),
        },
        || -> Result<(), &'static str> { Err("body=protected") },
    );
    let exporter_failure = boundary_failure(exporter);
    assert_eq!(
        exporter_failure.error_code,
        ErrorCode::DiagnosticExporterFailure
    );

    let health = store
        .query_health(&DiagnosticHealthQuery {
            resource_ref: Some("diagnostic-export-plan".to_owned()),
            ..DiagnosticHealthQuery::default()
        })
        .into_valid();
    assert_eq!(health.len(), 2);
    assert_eq!(store.health_failure_count().into_valid(), 2);
    assert!(
        !format!("{redaction_failure:?} {exporter_failure:?} {health:?}").contains("protected")
    );
    evidence_support::write_diagnostic_health_evidence(&["E2E-OBS-003"], &store).into_valid();
}

#[test]
fn successful_guarded_operation_does_not_create_health_failure() {
    let store = DiagnosticStore::open_in_memory().into_valid();
    let result = store
        .run_health_checked(
            DiagnosticBoundaryAttempt {
                component: DiagnosticHealthComponent::Exporter,
                context: health_context("trace-successful-boundary"),
                resource_refs: vec!["diagnostic-export-plan".to_owned()],
                occurred_at: Timestamp::from_unix_millis(12),
            },
            || -> Result<&'static str, &'static str> { Ok("exported") },
        )
        .into_valid();

    assert_eq!(result, "exported");
    assert_eq!(store.health_failure_count().into_valid(), 0);
}

#[test]
fn diagnostic_schema_v1_migrates_to_v2_without_losing_existing_records() {
    let directory = tempfile::tempdir().into_valid();
    let path = directory.path().join("diagnostics-v1.sqlite3");
    let connection = Connection::open(&path).into_valid();
    connection
        .execute_batch(
            "CREATE TABLE diagnostic_schema_info (
                 singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                 schema_version INTEGER NOT NULL
             );
             INSERT INTO diagnostic_schema_info(singleton, schema_version) VALUES (1, 1);
             CREATE TABLE diagnostic_events (
                 position INTEGER PRIMARY KEY AUTOINCREMENT,
                 diagnostic_id TEXT NOT NULL,
                 event_json TEXT NOT NULL
             );
             CREATE INDEX diagnostic_events_by_id
                 ON diagnostic_events(diagnostic_id, position);",
        )
        .into_valid();
    let record = valid_operation_record("diagnostic-v1", "trace-v1", 1);
    let event_json = serde_json::to_string(&serde_json::json!({
        "type": "started",
        "value": record,
    }))
    .into_valid();
    connection
        .execute(
            "INSERT INTO diagnostic_events(diagnostic_id, event_json) VALUES (?1, ?2)",
            params!["diagnostic-v1", event_json],
        )
        .into_valid();
    drop(connection);

    let store = DiagnosticStore::open(&path).into_valid();
    let records = store.query(&DiagnosticQuery::default()).into_valid();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].diagnostic_id.as_str(), "diagnostic-v1");
    store
        .report_health_failure(NewDiagnosticHealthFailure {
            component: DiagnosticHealthComponent::Exporter,
            context: health_context("trace-v1"),
            resource_refs: vec!["diagnostic-v1".to_owned()],
            occurred_at: Timestamp::from_unix_millis(2),
        })
        .into_valid();
    drop(store);

    let connection = Connection::open(&path).into_valid();
    let version = connection
        .query_row(
            "SELECT schema_version FROM diagnostic_schema_info WHERE singleton = 1",
            [],
            |row| row.get::<_, i64>(0),
        )
        .into_valid();
    assert_eq!(version, 2);
    let health_count = connection
        .query_row(
            "SELECT COUNT(*) FROM diagnostic_health_records",
            [],
            |row| row.get::<_, i64>(0),
        )
        .into_valid();
    assert_eq!(health_count, 1);
}

fn valid_new_diagnostic(trace_id: &str, started_at: i64) -> NewOperationDiagnostic {
    NewOperationDiagnostic {
        context: health_context(trace_id),
        parent_diagnostic_id: None,
        operation_kind: OperationKind::LedgerAppend,
        stage: OperationStage::Persistence,
        resource_refs: vec![format!("resource-{trace_id}")],
        started_at: Timestamp::from_unix_millis(started_at),
        attempt: 1,
        payload: None,
    }
}

fn health_context(trace_id: &str) -> DiagnosticContext {
    DiagnosticContext {
        scenario_id: Some("E2E-OBS-003".to_owned()),
        trace_id: Some(TraceId::parse(trace_id).into_valid()),
        thread_id: Some(ThreadId::parse(format!("thread-{trace_id}")).into_valid()),
        run_id: Some(RunId::parse(format!("run-{trace_id}")).into_valid()),
        turn_id: Some(TurnId::parse(format!("turn-{trace_id}")).into_valid()),
        call_ref: Some(CallRef::parse(format!("call-{trace_id}")).into_valid()),
        resource_refs: vec![format!("resource-{trace_id}")],
        ..DiagnosticContext::default()
    }
}

fn valid_operation_record(
    diagnostic_id: &str,
    trace_id: &str,
    started_at: i64,
) -> OperationDiagnostic {
    OperationDiagnostic {
        diagnostic_id: arcwise_contracts::DiagnosticId::parse(diagnostic_id).into_valid(),
        trace_id: TraceId::parse(trace_id).into_valid(),
        parent_diagnostic_id: None,
        operation_kind: OperationKind::LedgerAppend,
        stage: OperationStage::Persistence,
        status: DiagnosticStatus::Started,
        scenario_id: Some("E2E-OBS-003".to_owned()),
        thread_id: None,
        run_id: None,
        turn_id: None,
        call_ref: None,
        resource_refs: vec![format!("resource-{trace_id}")],
        causation_command_id: None,
        ledger_event_refs: Vec::new(),
        started_at: Timestamp::from_unix_millis(started_at),
        ended_at: None,
        attempt: 1,
        payload: None,
        outcome: DiagnosticOutcome::default(),
        failure: None,
    }
}

fn boundary_failure<T>(
    result: Result<T, DiagnosticStoreError>,
) -> arcwise_runtime::DiagnosticBoundaryFailure {
    match result {
        Err(DiagnosticStoreError::Boundary(failure)) => failure,
        Ok(_) => {
            eprintln!("expected diagnostic boundary failure");
            std::process::abort();
        }
        Err(error) => {
            eprintln!("unexpected error: {error:?}");
            std::process::abort();
        }
    }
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
