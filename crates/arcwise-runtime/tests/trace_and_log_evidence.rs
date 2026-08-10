use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DiagnosticQuery, DomainEventKind, EventScope,
    IdempotencyKey, ModelDirective, ModelResponse, ModelUsage, RequestId, SessionId,
    SubmitTextCommand, ThreadId,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    DiagnosticStore, Engine, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger, build_run_trace,
};

#[test]
fn run_trace_and_diagnostic_log_are_hash_verified_and_body_free() {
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
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-evidence-1".to_owned(),
        directive: ModelDirective::FinalText {
            content: "protected model answer".to_owned(),
        },
        usage: ModelUsage::default(),
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"base policy".to_vec(),
        diagnostics.clone(),
    );
    let command = CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-evidence").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: SessionId::generate(),
            text: "protected user question".to_owned(),
        },
    };

    let outcome = engine.submit_text(&command).into_valid();
    let events = ledger.replay(None, 300).into_valid();
    let trace = build_run_trace(&events, &outcome.run_id).into_valid();
    trace.validate_hash().into_valid();
    assert_eq!(trace.events.len(), events.len());
    assert_eq!(
        trace.events.first().map(|event| event.kind),
        Some(DomainEventKind::UserMessageRecorded)
    );
    assert_eq!(
        trace.events.last().map(|event| event.kind),
        Some(DomainEventKind::RunTerminated)
    );

    let log = diagnostics
        .export_log(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    log.validate_hash().into_valid();
    assert!(!log.records.is_empty());
    assert!(log.records.iter().all(|record| {
        record.run_id.as_ref() == Some(&outcome.run_id) && record.status.is_terminal()
    }));

    for bytes in [
        serde_json::to_vec(&trace).into_valid(),
        serde_json::to_vec(&log).into_valid(),
    ] {
        assert!(!contains_bytes(&bytes, b"protected user question"));
        assert!(!contains_bytes(&bytes, b"protected model answer"));
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|candidate| candidate == needle)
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
