use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventScope, IdempotencyKey,
    RequestId, RunId, Sha256Digest, ThreadId, Timestamp, TurnId,
};
use arcwise_runtime::{EventProposal, LedgerError, SqliteLedger};
use serde_json::json;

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
