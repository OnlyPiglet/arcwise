use std::path::Path;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventScope, IdempotencyKey,
    RequestId, RunId, RunStatus, Sha256Digest, ThreadId, Timestamp, TurnId,
};
use arcwise_runtime::{EventProposal, LedgerError, SqliteLedger, StoreHealth};
use rusqlite::Connection;
use serde_json::json;

#[test]
fn corrupted_or_incompatible_projection_blocks_writes_until_ledger_rebuild_succeeds() {
    for corruption in [
        ProjectionCorruption::Version,
        ProjectionCorruption::MetadataHash,
        ProjectionCorruption::SnapshotHash,
    ] {
        let directory = tempfile::tempdir().into_valid();
        let database_path = directory.path().join("arcwise.sqlite3");
        create_projected_ledger(&database_path);
        corruption.apply(&database_path);

        let ledger = SqliteLedger::open(&database_path).into_valid();
        assert!(matches!(
            ledger.health().into_valid(),
            StoreHealth::Blocked { ref stable_code, .. }
                if stable_code == corruption.expected_code()
        ));
        let before = ledger.event_count().into_valid();

        let rejected = ledger.commit_command(
            "run.stage",
            "local-user",
            &next_command(),
            vec![next_proposal()],
        );

        assert!(matches!(rejected, Err(LedgerError::StoreBlocked { .. })));
        assert_eq!(ledger.event_count().into_valid(), before);

        let rebuilt = ledger.rebuild_projection().into_valid();
        rebuilt.validate_hash().into_valid();
        assert_eq!(ledger.health().into_valid(), StoreHealth::Writable);
        ledger
            .commit_command(
                "run.stage",
                "local-user",
                &next_command(),
                vec![next_proposal()],
            )
            .into_valid();
        assert_eq!(ledger.event_count().into_valid(), before + 1);
    }
}

#[derive(Clone, Copy, Debug)]
enum ProjectionCorruption {
    Version,
    MetadataHash,
    SnapshotHash,
}

impl ProjectionCorruption {
    fn apply(self, database_path: &Path) {
        let connection = Connection::open(database_path).into_valid();
        match self {
            Self::Version => {
                connection
                    .execute(
                        "UPDATE projection_snapshot SET projection_version = 999 WHERE singleton = 1",
                        [],
                    )
                    .into_valid();
            }
            Self::MetadataHash => {
                connection
                    .execute(
                        "UPDATE projection_snapshot SET state_hash = ?1 WHERE singleton = 1",
                        ["0".repeat(64)],
                    )
                    .into_valid();
            }
            Self::SnapshotHash => {
                let snapshot_json: String = connection
                    .query_row(
                        "SELECT snapshot_json FROM projection_snapshot WHERE singleton = 1",
                        [],
                        |row| row.get(0),
                    )
                    .into_valid();
                let mut snapshot: serde_json::Value =
                    serde_json::from_str(&snapshot_json).into_valid();
                snapshot["stateHash"] = json!("0".repeat(64));
                let corrupted_json = serde_json::to_string(&snapshot).into_valid();
                connection
                    .execute(
                        "UPDATE projection_snapshot SET state_hash = ?1, snapshot_json = ?2 WHERE singleton = 1",
                        rusqlite::params!["0".repeat(64), corrupted_json],
                    )
                    .into_valid();
            }
        }
    }

    const fn expected_code(self) -> &'static str {
        match self {
            Self::Version => "PROJECTION_VERSION_MISMATCH",
            Self::MetadataHash => "PROJECTION_METADATA_MISMATCH",
            Self::SnapshotHash => "PROJECTION_STATE_HASH_MISMATCH",
        }
    }
}

fn create_projected_ledger(database_path: &Path) {
    let ledger = SqliteLedger::open(database_path).into_valid();
    ledger
        .commit_command(
            "run.start",
            "local-user",
            &initial_command(),
            vec![initial_proposal()],
        )
        .into_valid();
    ledger.rebuild_projection().into_valid();
}

fn initial_command() -> CommandEnvelope<serde_json::Value> {
    CommandEnvelope {
        request_id: RequestId::parse("request-projection-block-1").into_valid(),
        command_id: CommandId::parse("command-projection-block-1").into_valid(),
        idempotency_key: IdempotencyKey::parse("idempotency-projection-block-1").into_valid(),
        client_instance_id: ClientInstanceId::parse("client-projection-block").into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-projection-block").into_valid()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: json!({"operation": "start"}),
    }
}

fn next_command() -> CommandEnvelope<serde_json::Value> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::parse("client-projection-block").into_valid(),
        scope: EventScope::Thread(ThreadId::parse("thread-projection-block").into_valid()),
        expected_scope_sequence: Some(1),
        session_control_lease: None,
        payload: json!({"operation": "stage"}),
    }
}

fn initial_proposal() -> EventProposal {
    EventProposal {
        event_id: arcwise_contracts::EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-projection-block").into_valid()),
        run_id: Some(RunId::parse("run-projection-block").into_valid()),
        turn_id: Some(TurnId::parse("turn-projection-block").into_valid()),
        payload_refs: Vec::new(),
        event: DomainEvent::RunStarted {
            snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
        },
        occurred_at: Timestamp::from_unix_millis(1),
    }
}

fn next_proposal() -> EventProposal {
    EventProposal {
        event_id: arcwise_contracts::EventId::generate(),
        scope: EventScope::Thread(ThreadId::parse("thread-projection-block").into_valid()),
        run_id: Some(RunId::parse("run-projection-block").into_valid()),
        turn_id: Some(TurnId::parse("turn-projection-block").into_valid()),
        payload_refs: Vec::new(),
        event: DomainEvent::RunStageChanged {
            status: RunStatus::WaitingForModel,
        },
        occurred_at: Timestamp::from_unix_millis(2),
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
