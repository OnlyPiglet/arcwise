use arcwise_contracts::{
    CallRef, ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventScope,
    ExternalOperationRef, IdempotencyKey, PayloadPurpose, RequestId, RunId, SessionId,
    Sha256Digest, ThreadId, Timestamp, ToolEffectClass, ToolOutcomeQuerySupport, TurnId,
};
use arcwise_runtime::{
    EventProposal, InMemoryKeyStore, LedgerError, ProtectedPayloadStore, SqliteLedger,
};
use serde_json::json;
use std::sync::Arc;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn repeated_identical_commands_return_the_first_commit_without_duplicate_events() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let command = command(json!({"text": "hello"}));
    let proposal = proposal();

    let first = ledger
        .commit_command("run.start", "local-user", &command, vec![proposal.clone()])
        .into_valid();
    let repeated = ledger
        .commit_command("run.start", "local-user", &command, vec![proposal])
        .into_valid();

    assert_eq!(first, repeated);
    assert_eq!(ledger.event_count().into_valid(), 1);
    let replayed = ledger.replay(None, 100).into_valid();
    assert_eq!(replayed.len(), 1);
    assert_eq!(replayed[0].scope_sequence, 1);
    assert_eq!(replayed[0].commit_position.get(), 1);
}

#[test]
fn a_command_id_cannot_be_reused_with_different_payload() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let original = command(json!({"text": "hello"}));
    ledger
        .commit_command("run.start", "local-user", &original, vec![proposal()])
        .into_valid();

    let changed = command(json!({"text": "different"}));
    let result = ledger.commit_command("run.start", "local-user", &changed, vec![proposal()]);

    assert!(matches!(
        result,
        Err(LedgerError::CommandIdempotencyConflict)
    ));
    assert_eq!(ledger.event_count().into_valid(), 1);
    evidence_support::write_non_run_validation_evidence(
        &["E2E-CMD-001"],
        &ledger.replay(None, 100).into_valid(),
        &[evidence_support::ValidationEvidenceRecord {
            check_id: "command_id_payload_conflict".to_owned(),
            stable_code: "COMMAND_IDEMPOTENCY_CONFLICT".to_owned(),
            before_event_count: 1,
            after_event_count: ledger.event_count().into_valid(),
        }],
    )
    .into_valid();
}

#[test]
fn replay_verifies_scope_hash_chains_and_global_positions() {
    let ledger = SqliteLedger::open_in_memory().into_valid();
    let first_command = command(json!({"text": "one"}));
    ledger
        .commit_command("run.start", "local-user", &first_command, vec![proposal()])
        .into_valid();

    let mut second_command = command(json!({"text": "two"}));
    second_command.request_id = RequestId::parse("request-2").into_valid();
    second_command.command_id = CommandId::parse("command-2").into_valid();
    second_command.idempotency_key = IdempotencyKey::parse("idem-2").into_valid();
    second_command.expected_scope_sequence = Some(1);
    ledger
        .commit_command("run.stage", "local-user", &second_command, vec![proposal()])
        .into_valid();

    let events = ledger.replay(None, 100).into_valid();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].scope_sequence, 2);
    assert_eq!(
        events[1].previous_hash.as_ref(),
        Some(&events[0].event_hash)
    );
    assert_eq!(events[1].commit_position.get(), 2);
}

#[test]
fn tool_call_start_requires_a_model_origin_and_matching_protected_arguments() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let payloads = ProtectedPayloadStore::new(
        directory.path(),
        ledger.clone(),
        Arc::new(InMemoryKeyStore::new()),
    )
    .into_valid();
    let session_id = SessionId::generate();
    let arguments = br#"{"query":"arcwise"}"#;
    let argument_hash = Sha256Digest::hash_bytes(arguments);
    let wrong_purpose = payloads
        .seal(
            &session_id,
            PayloadPurpose::UserInput,
            "application/json",
            arguments,
        )
        .into_valid();
    let expected_call_ref = CallRef::generate();

    let missing_origin = tool_start_proposal(
        expected_call_ref.clone(),
        None,
        Some(wrong_purpose.payload_ref.clone()),
        argument_hash.clone(),
    );
    assert!(matches!(
        ledger.commit_command(
            "worker.tool_started",
            "runtime",
            &command(json!({"case": "missing-origin"})),
            vec![missing_origin],
        ),
        Err(LedgerError::ToolOriginModelCallMissing(ref rejected)) if rejected == &expected_call_ref
    ));

    let missing_payload_model_call = CallRef::generate();
    let missing_payload = tool_start_proposal(
        expected_call_ref.clone(),
        Some(missing_payload_model_call.clone()),
        None,
        argument_hash.clone(),
    );
    assert!(matches!(
        ledger.commit_command(
            "worker.tool_started",
            "runtime",
            &command(json!({"case": "missing-payload"})),
            vec![model_completed_proposal(missing_payload_model_call), missing_payload],
        ),
        Err(LedgerError::ToolIntentPayloadMissing(ref rejected)) if rejected == &expected_call_ref
    ));

    let wrong_purpose_ref = wrong_purpose.payload_ref.clone();
    let wrong_purpose_model_call = CallRef::generate();
    let wrong_payload = tool_start_proposal(
        expected_call_ref.clone(),
        Some(wrong_purpose_model_call.clone()),
        Some(wrong_purpose.payload_ref),
        argument_hash,
    );
    assert!(matches!(
        ledger.commit_command(
            "worker.tool_started",
            "runtime",
            &command(json!({"case": "wrong-purpose"})),
            vec![model_completed_proposal(wrong_purpose_model_call), wrong_payload],
        ),
        Err(LedgerError::ToolIntentPayloadPurposeMismatch {
            call_ref: ref rejected_call_ref,
            ref payload_ref,
        }) if rejected_call_ref == &expected_call_ref && payload_ref == &wrong_purpose_ref
    ));
    assert_eq!(ledger.event_count().into_valid(), 0);

    let valid_intent = payloads
        .seal(
            &session_id,
            PayloadPurpose::ToolIntent,
            "application/json",
            arguments,
        )
        .into_valid();
    let model_call_ref = CallRef::generate();
    ledger
        .commit_command(
            "worker.model_completed",
            "runtime",
            &command(json!({"case": "model-origin"})),
            vec![model_completed_proposal(model_call_ref.clone())],
        )
        .into_valid();
    let mut cross_run = tool_start_proposal(
        expected_call_ref.clone(),
        Some(model_call_ref.clone()),
        Some(valid_intent.payload_ref),
        valid_intent.content_hash,
    );
    cross_run.run_id = Some(RunId::parse("run-2").into_valid());
    let mut cross_run_command = command(json!({"case": "cross-run-origin"}));
    cross_run_command.request_id = RequestId::parse("request-2").into_valid();
    cross_run_command.command_id = CommandId::parse("command-2").into_valid();
    cross_run_command.idempotency_key = IdempotencyKey::parse("idem-2").into_valid();
    cross_run_command.expected_scope_sequence = Some(1);
    let cross_run_result = ledger.commit_command(
        "worker.tool_started",
        "runtime",
        &cross_run_command,
        vec![cross_run],
    );
    assert!(
        matches!(
            &cross_run_result,
        Err(LedgerError::ToolOriginModelCallContextMismatch {
            call_ref: rejected_call_ref,
            model_call_ref: rejected_model_call_ref,
        }) if rejected_call_ref == &expected_call_ref
            && rejected_model_call_ref == &model_call_ref
        ),
        "unexpected cross-Run validation result: {cross_run_result:?}"
    );
    assert_eq!(ledger.event_count().into_valid(), 1);
}

fn tool_start_proposal(
    call_ref: CallRef,
    model_call_ref: Option<CallRef>,
    argument_payload_ref: Option<arcwise_contracts::PayloadRef>,
    argument_hash: Sha256Digest,
) -> EventProposal {
    let payload_refs = argument_payload_ref.iter().cloned().collect();
    EventProposal {
        event_id: arcwise_contracts::EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-1").into_valid()),
        run_id: Some(RunId::parse("run-1").into_valid()),
        turn_id: Some(TurnId::parse("turn-1").into_valid()),
        payload_refs,
        event: DomainEvent::ToolCallStarted {
            call_ref,
            model_call_ref,
            provider_call_id: "provider-tool-call".to_owned(),
            tool_name: "lookup".to_owned(),
            argument_payload_ref,
            argument_hash: argument_hash.clone(),
            effect_class: ToolEffectClass::ReadOnly,
            operation_ref: None::<ExternalOperationRef>,
            idempotency_key_hash: argument_hash,
            outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
        },
        occurred_at: Timestamp::from_unix_millis(1),
    }
}

fn model_completed_proposal(call_ref: CallRef) -> EventProposal {
    EventProposal {
        event_id: arcwise_contracts::EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-1").into_valid()),
        run_id: Some(RunId::parse("run-1").into_valid()),
        turn_id: Some(TurnId::parse("turn-1").into_valid()),
        payload_refs: Vec::new(),
        event: DomainEvent::ModelCallCompleted {
            call_ref,
            provider_request_id: "provider-model-call".to_owned(),
        },
        occurred_at: Timestamp::from_unix_millis(1),
    }
}

fn command(payload: serde_json::Value) -> CommandEnvelope<serde_json::Value> {
    CommandEnvelope {
        request_id: RequestId::parse("request-1").into_valid(),
        command_id: CommandId::parse("command-1").into_valid(),
        idempotency_key: IdempotencyKey::parse("idem-1").into_valid(),
        client_instance_id: ClientInstanceId::parse("client-1").into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-1").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload,
    }
}

fn proposal() -> EventProposal {
    EventProposal {
        event_id: arcwise_contracts::EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-1").into_valid()),
        run_id: Some(RunId::parse("run-1").into_valid()),
        turn_id: Some(TurnId::parse("turn-1").into_valid()),
        payload_refs: Vec::new(),
        event: DomainEvent::RunStarted {
            snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
        },
        occurred_at: Timestamp::from_unix_millis(1),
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
