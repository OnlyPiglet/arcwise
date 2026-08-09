use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, EventScope, IdempotencyKey, ModelDirective,
    ModelResponse, ModelUsage, RequestId, SessionId, SubmitTextCommand, ThreadId,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{Engine, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger};

#[test]
fn text_run_publishes_once_with_complete_lineage_and_one_termination() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![Ok(ModelResponse {
        provider_request_id: "provider-request-1".to_owned(),
        directive: ModelDirective::FinalText {
            content: "verified answer".to_owned(),
        },
        usage: ModelUsage {
            input_tokens: 2,
            output_tokens: 2,
        },
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"base policy".to_vec(),
        Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
    );
    let command = submit_command();

    let first = engine.submit_text(&command).into_valid();
    assert_eq!(first.published_text.as_deref(), Some("verified answer"));
    assert_eq!(first.termination_count, 1);
    assert!(first.artifact_ref.is_some());

    let repeated = engine.submit_text(&command).into_valid();
    assert_eq!(repeated, first);
    assert_eq!(provider.request_count(), 1);

    let events = ledger.replay(None, 100).into_valid();
    let termination_count = events
        .iter()
        .filter(|event| {
            matches!(
                event.event,
                arcwise_contracts::DomainEvent::RunTerminated(_)
            )
        })
        .count();
    let publication_count = events
        .iter()
        .filter(|event| {
            matches!(
                event.event,
                arcwise_contracts::DomainEvent::ArtifactPublished { .. }
            )
        })
        .count();
    assert_eq!(termination_count, 1);
    assert_eq!(publication_count, 1);
}

fn submit_command() -> CommandEnvelope<SubmitTextCommand> {
    CommandEnvelope {
        request_id: RequestId::parse("request-submit-1").into_valid(),
        command_id: CommandId::parse("command-submit-1").into_valid(),
        idempotency_key: IdempotencyKey::parse("idem-submit-1").into_valid(),
        client_instance_id: ClientInstanceId::parse("client-1").into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-1").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: SessionId::parse("session-1").into_valid(),
            text: "question".to_owned(),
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
