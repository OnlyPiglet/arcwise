use std::sync::Arc;

use arcwise_contracts::{
    ArtifactStatus, ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventScope,
    IdempotencyKey, ModelDirective, ModelResponse, ModelStreamEvent, ModelUsage, PayloadPurpose,
    RequestId, SessionId, Sha256Digest, SubmitTextCommand, ThreadId,
};
use arcwise_providers::ScriptedProvider;
use arcwise_runtime::{
    Engine, InMemoryKeyStore, MessageRole, ProtectedPayloadStore, SqliteLedger, build_projection,
};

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
        usage: ModelUsage::known(2, 2, 0),
    })]));
    let engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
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
    let requests = provider.recorded_requests().into_valid();
    let request = requests.first().into_present();
    let snapshot = events.iter().find_map(|event| match &event.event {
        DomainEvent::ModelContextAssembled { snapshot } => Some(snapshot),
        _ => None,
    });
    let snapshot = snapshot.into_present();
    request.validate_for_snapshot(snapshot).into_valid();
    let snapshot_position = events
        .iter()
        .position(|event| matches!(event.event, DomainEvent::ModelContextAssembled { .. }))
        .into_present();
    let call_position = events
        .iter()
        .position(|event| matches!(event.event, DomainEvent::ModelCallStarted { .. }))
        .into_present();
    assert!(snapshot_position < call_position);
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ModelCallStarted {
            call_ref,
            model_context_snapshot_id,
            model_context_snapshot_hash,
        } if call_ref == &request.call_ref
            && model_context_snapshot_id == &request.model_context_snapshot_id
            && model_context_snapshot_hash == &request.model_context_snapshot_hash
    )));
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
    let message_payload_ref = events.iter().find_map(|event| match &event.event {
        DomainEvent::MessageEnded { payload_ref, .. } => Some(payload_ref.clone()),
        _ => None,
    });
    let artifact_payload_ref = events.iter().find_map(|event| match &event.event {
        DomainEvent::ArtifactSealed {
            payload_ref,
            media_type,
            byte_length,
            producer_trace_event_id,
            ..
        } => {
            assert_eq!(media_type.as_deref(), Some("text/plain; charset=utf-8"));
            assert_eq!(*byte_length, Some("verified answer".len() as u64));
            assert!(producer_trace_event_id.is_some());
            payload_ref.clone()
        }
        _ => None,
    });
    let message_payload_ref = message_payload_ref.into_present();
    let artifact_payload_ref = artifact_payload_ref.into_present();
    assert_ne!(artifact_payload_ref, message_payload_ref);
    assert_eq!(
        payloads
            .open(
                &artifact_payload_ref,
                &command.payload.session_id,
                PayloadPurpose::Artifact,
            )
            .into_valid(),
        b"verified answer"
    );
    assert!(
        payloads
            .open(
                &artifact_payload_ref,
                &command.payload.session_id,
                PayloadPurpose::Message,
            )
            .is_err()
    );
    let projection = build_projection(&events).into_valid();
    assert_eq!(projection.artifacts[0].status, ArtifactStatus::Published);
}

#[test]
fn successful_stream_persists_contiguous_unicode_deltas_before_message_end() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let first = format!("来源🙂e\u{301}{}", "a".repeat(51));
    let second = "以及最终结论";
    let content = format!("{first}{second}");
    let provider = Arc::new(ScriptedProvider::new_streams(vec![vec![
        Ok(ModelStreamEvent::Started {
            provider_request_id: "provider-stream-success-1".to_owned(),
        }),
        Ok(ModelStreamEvent::TextDelta { content: first }),
        Ok(ModelStreamEvent::TextDelta {
            content: second.to_owned(),
        }),
        Ok(ModelStreamEvent::Completed {
            response: ModelResponse {
                provider_request_id: "provider-stream-success-1".to_owned(),
                directive: ModelDirective::FinalText {
                    content: content.clone(),
                },
                usage: ModelUsage::known(2, 9, 0),
            },
        }),
    ]]));
    let engine = Engine::new(
        ledger.clone(),
        payloads.clone(),
        provider,
        b"base policy".to_vec(),
        Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
    );
    let command = submit_command();

    let outcome = engine.submit_text(&command).into_valid();

    assert_eq!(outcome.published_text.as_deref(), Some(content.as_str()));
    let events = ledger.replay(None, 300).into_valid();
    let mut replayed = String::new();
    let mut previous_delta_hash = None;
    let mut last_checkpoint_ref = None;
    let mut delta_count = 0_u64;
    let mut message_id = None;
    for event in &events {
        match &event.event {
            DomainEvent::MessageStarted {
                message_id: started_message_id,
                ..
            } => {
                assert!(message_id.replace(started_message_id.clone()).is_none());
            }
            DomainEvent::MessageDelta {
                message_id: delta_message_id,
                delta_index,
                payload_ref,
                delta_content_hash,
                cumulative_content_hash,
                code_point_start,
                code_point_end,
                previous_delta_hash: event_previous_hash,
                checkpoint_ref,
                ..
            } => {
                assert_eq!(message_id.as_ref(), Some(delta_message_id));
                assert_eq!(*delta_index, delta_count);
                assert_eq!(event_previous_hash, &previous_delta_hash);
                assert_eq!(*code_point_start, replayed.chars().count() as u64);
                let bytes = payloads
                    .open(
                        payload_ref,
                        &command.payload.session_id,
                        PayloadPurpose::Message,
                    )
                    .into_valid();
                assert_eq!(Sha256Digest::hash_bytes(&bytes), *delta_content_hash);
                replayed.push_str(&String::from_utf8(bytes).into_valid());
                assert_eq!(*code_point_end, replayed.chars().count() as u64);
                assert_eq!(
                    Sha256Digest::hash_bytes(replayed.as_bytes()),
                    *cumulative_content_hash
                );
                previous_delta_hash = Some(delta_content_hash.clone());
                last_checkpoint_ref = Some(checkpoint_ref.clone());
                delta_count += 1;
            }
            DomainEvent::MessageEnded {
                message_id: ended_message_id,
                content_hash,
                content_code_point_length,
                delta_count: ended_delta_count,
                last_delta_hash,
                ..
            } => {
                assert_eq!(message_id.as_ref(), Some(ended_message_id));
                assert_eq!(*ended_delta_count, delta_count);
                assert_eq!(last_delta_hash, &previous_delta_hash);
                assert_eq!(*content_hash, Sha256Digest::hash_bytes(content.as_bytes()));
                assert_eq!(*content_code_point_length, content.chars().count() as u64);
            }
            _ => {}
        }
    }
    assert_eq!(replayed, content);
    assert!(delta_count >= 2);
    assert_eq!(outcome.termination.last_checkpoint_ref, last_checkpoint_ref);
    let projection = build_projection(&events).into_valid();
    let assistant = projection
        .messages
        .iter()
        .find(|message| message.role == MessageRole::Assistant);
    assert!(assistant.is_some_and(|message| {
        message.complete
            && message.delta_count == delta_count
            && message.content_hash == Some(Sha256Digest::hash_bytes(content.as_bytes()))
    }));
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

trait IntoPresent<T> {
    fn into_present(self) -> T;
}

impl<T> IntoPresent<T> for Option<T> {
    fn into_present(self) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("expected value to be present");
                std::process::abort();
            }
        }
    }
}
