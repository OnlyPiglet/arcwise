use std::{fs, path::Path};

use arcwise_contracts::{
    CommitPosition, DomainEvent, EventEnvelope, EventId, EventScope, RunId, Sha256Digest, ThreadId,
    Timestamp, TurnId,
};
use arcwise_runtime::{
    MigrationBoundary, MigrationError, MigrationFault, MigrationRequest, MigrationStage,
    SqliteLedger, StoreOwnerLock, XChaChaMigrationBackupCipher, migrate_store,
    verify_migration_backup,
};
use rusqlite::Connection;
use serde::Serialize;

#[path = "support/evidence.rs"]
mod evidence_support;

const V1_SCHEMA: &str = include_str!("fixtures/schema-v1.sql");

#[test]
fn prior_schema_migrates_with_encrypted_backup_and_verified_rebuild() {
    let fixture = MigrationFixture::new();
    let cipher = XChaChaMigrationBackupCipher::new([0x24_u8; 32]);
    let boundary = AllowMigration;
    let prior_event_hash = raw_event_hash(&fixture.database_path);
    let prior_blob_digest = Sha256Digest::hash_bytes(
        &fs::read(fixture.blob_root.join(&fixture.blob_file_name)).into_valid(),
    );

    let report = migrate_store(fixture.request(&cipher, &boundary)).into_valid();

    assert_eq!(report.from_schema_version, 1);
    assert_eq!(report.to_schema_version, 2);
    assert!(report.backup_digest.as_str().len() == 64);
    let ledger = SqliteLedger::open(&fixture.database_path).into_valid();
    assert_eq!(ledger.schema_version().into_valid(), 2);
    let projection = ledger.load_projection().into_valid().into_present();
    projection.validate_hash().into_valid();
    assert_eq!(projection.runs.len(), 1);
    assert_eq!(projection.runs[0].run_id.as_str(), "run-migration-fixture");
    let migrated_events = ledger.replay(None, 100).into_valid();
    assert_eq!(migrated_events.len(), 1);
    assert_eq!(migrated_events[0].event_hash, prior_event_hash);
    let manifest = verify_migration_backup(&fixture.backup_path, &cipher).into_valid();
    assert_eq!(manifest.source_schema_version, 1);
    assert_eq!(manifest.blobs.len(), 1);
    assert_eq!(manifest.blobs[0].file_name, fixture.blob_file_name);
    assert_eq!(manifest.blobs[0].ciphertext_digest, prior_blob_digest);

    let backup_bytes = fs::read(&fixture.backup_path).into_valid();
    assert!(!contains_bytes(&backup_bytes, b"fixture-ciphertext"));
    assert!(!contains_bytes(
        &backup_bytes,
        b"wrapped-key-state-must-stay-outside-backup"
    ));
}

#[test]
fn every_migration_checkpoint_failure_rolls_back_and_keeps_store_unwritable() {
    let mut evidence_records = Vec::new();
    for stage in MigrationStage::ALL {
        let fixture = MigrationFixture::new();
        let cipher = XChaChaMigrationBackupCipher::new([0x35_u8; 32]);
        let boundary = RejectStage(stage);

        let result = migrate_store(fixture.request(&cipher, &boundary));

        assert!(matches!(
            result,
            Err(MigrationError::FaultInjected {
                stage: failed_stage,
                ..
            }) if failed_stage == stage
        ));
        assert_eq!(raw_schema_version(&fixture.database_path), 1);
        assert!(!table_exists(&fixture.database_path, "migration_history"));
        assert!(SqliteLedger::open(&fixture.database_path).is_err());
        assert_eq!(raw_event_count(&fixture.database_path), 1);
        if stage == MigrationStage::BeforeBackup {
            assert!(!fixture.backup_path.exists());
        } else {
            assert!(fixture.backup_path.exists());
            verify_migration_backup(&fixture.backup_path, &cipher).into_valid();
        }
        evidence_records.push(evidence_support::ValidationEvidenceRecord {
            check_id: format!("migration_checkpoint_{stage:?}"),
            stable_code: "TEST_MIGRATION_FAULT".to_owned(),
            before_event_count: 1,
            after_event_count: raw_event_count(&fixture.database_path),
        });
    }
    evidence_support::write_non_run_validation_evidence(
        &["E2E-MIGRATE-001"],
        &[],
        &evidence_records,
    )
    .into_valid();
}

#[test]
fn backup_io_failure_leaves_the_prior_store_unchanged_and_blocked() {
    let mut fixture = MigrationFixture::new();
    fixture.backup_path = fixture._directory.path().join("unwritable-backup-target");
    fs::create_dir(&fixture.backup_path).into_valid();
    let cipher = XChaChaMigrationBackupCipher::new([0x61_u8; 32]);

    let result = migrate_store(fixture.request(&cipher, &AllowMigration));

    assert!(matches!(result, Err(MigrationError::Io(_))));
    assert_eq!(raw_schema_version(&fixture.database_path), 1);
    assert_eq!(raw_event_count(&fixture.database_path), 1);
    assert!(!table_exists(&fixture.database_path, "migration_history"));
    assert!(SqliteLedger::open(&fixture.database_path).is_err());
}

struct MigrationFixture {
    _directory: tempfile::TempDir,
    database_path: std::path::PathBuf,
    blob_root: std::path::PathBuf,
    backup_path: std::path::PathBuf,
    owner: StoreOwnerLock,
    blob_file_name: String,
}

impl MigrationFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().into_valid();
        let database_path = directory.path().join("arcwise.sqlite3");
        let connection = Connection::open(&database_path).into_valid();
        connection.execute_batch(V1_SCHEMA).into_valid();
        insert_v1_event(&connection);
        drop(connection);
        let blob_root = directory.path().join("blobs");
        fs::create_dir_all(&blob_root).into_valid();
        let blob_file_name = format!("{}.blob", "a".repeat(64));
        fs::write(blob_root.join(&blob_file_name), b"fixture-ciphertext").into_valid();
        fs::write(
            directory.path().join("wrapped-keys.json"),
            b"wrapped-key-state-must-stay-outside-backup",
        )
        .into_valid();
        let backup_path = directory.path().join("migration-v1-v2.awbackup");
        let owner = StoreOwnerLock::acquire(directory.path().join("owner.lock")).into_valid();
        Self {
            _directory: directory,
            database_path,
            blob_root,
            backup_path,
            owner,
            blob_file_name,
        }
    }

    fn request<'a>(
        &'a self,
        cipher: &'a XChaChaMigrationBackupCipher,
        boundary: &'a dyn MigrationBoundary,
    ) -> MigrationRequest<'a> {
        MigrationRequest {
            database_path: &self.database_path,
            blob_root: &self.blob_root,
            backup_path: &self.backup_path,
            cipher,
            boundary,
            owner: &self.owner,
        }
    }
}

fn insert_v1_event(connection: &Connection) {
    let scope = EventScope::Thread(ThreadId::parse("thread-migration-fixture").into_valid());
    let mut event = EventEnvelope {
        event_id: EventId::parse("event-migration-fixture").into_valid(),
        commit_position: CommitPosition::new(1).into_valid(),
        scope: scope.clone(),
        run_id: Some(RunId::parse("run-migration-fixture").into_valid()),
        turn_id: Some(TurnId::parse("turn-migration-fixture").into_valid()),
        scope_sequence: 1,
        causation_command_id: None,
        payload_refs: Vec::new(),
        event: DomainEvent::RunStarted {
            snapshot_hash: Sha256Digest::hash_bytes(b"migration-fixture-snapshot"),
        },
        occurred_at: Timestamp::from_unix_millis(10),
        previous_hash: None,
        event_hash: Sha256Digest::hash_bytes(b"pending"),
    };
    event.event_hash = hash_v1_event(&event);
    connection
        .execute(
            "INSERT INTO events(
                commit_position, event_id, scope_key, scope_json, scope_sequence, run_id,
                turn_id, causation_command_id, payload_refs_json, event_json, occurred_at,
                previous_hash, event_hash
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params![
                1_i64,
                event.event_id.as_str(),
                serde_json::to_string(&scope).into_valid(),
                serde_json::to_string(&scope).into_valid(),
                1_i64,
                event.run_id.as_ref().map(RunId::as_str),
                event.turn_id.as_ref().map(TurnId::as_str),
                Option::<String>::None,
                serde_json::to_string(&event.payload_refs).into_valid(),
                serde_json::to_string(&event.event).into_valid(),
                event.occurred_at.as_unix_millis(),
                Option::<String>::None,
                event.event_hash.as_str(),
            ],
        )
        .into_valid();
}

fn hash_v1_event(event: &EventEnvelope) -> Sha256Digest {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct EventHashMaterial<'a> {
        event_id: &'a EventId,
        commit_position: CommitPosition,
        scope: &'a EventScope,
        run_id: &'a Option<RunId>,
        turn_id: &'a Option<TurnId>,
        scope_sequence: u64,
        causation_command_id: &'a Option<arcwise_contracts::CommandId>,
        payload_refs: &'a [arcwise_contracts::PayloadRef],
        event: &'a DomainEvent,
        occurred_at: Timestamp,
        previous_hash: &'a Option<Sha256Digest>,
    }
    let material = EventHashMaterial {
        event_id: &event.event_id,
        commit_position: event.commit_position,
        scope: &event.scope,
        run_id: &event.run_id,
        turn_id: &event.turn_id,
        scope_sequence: event.scope_sequence,
        causation_command_id: &event.causation_command_id,
        payload_refs: &event.payload_refs,
        event: &event.event,
        occurred_at: event.occurred_at,
        previous_hash: &event.previous_hash,
    };
    Sha256Digest::hash_bytes(&serde_json::to_vec(&material).into_valid())
}

#[derive(Debug)]
struct AllowMigration;

impl MigrationBoundary for AllowMigration {
    fn checkpoint(&self, _stage: MigrationStage) -> Result<(), MigrationFault> {
        Ok(())
    }
}

#[derive(Debug)]
struct RejectStage(MigrationStage);

impl MigrationBoundary for RejectStage {
    fn checkpoint(&self, stage: MigrationStage) -> Result<(), MigrationFault> {
        if stage == self.0 {
            return Err(MigrationFault {
                stable_code: "TEST_MIGRATION_FAULT".to_owned(),
                safe_summary: "migration checkpoint rejected".to_owned(),
            });
        }
        Ok(())
    }
}

fn raw_schema_version(path: &Path) -> i64 {
    Connection::open(path)
        .into_valid()
        .query_row(
            "SELECT schema_version FROM schema_info WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .into_valid()
}

fn raw_event_count(path: &Path) -> u64 {
    Connection::open(path)
        .into_valid()
        .query_row("SELECT COUNT(*) FROM events", [], |row| {
            row.get::<_, u64>(0)
        })
        .into_valid()
}

fn raw_event_hash(path: &Path) -> Sha256Digest {
    let hash = Connection::open(path)
        .into_valid()
        .query_row(
            "SELECT event_hash FROM events ORDER BY commit_position LIMIT 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .into_valid();
    Sha256Digest::parse(hash).into_valid()
}

fn table_exists(path: &Path, table: &str) -> bool {
    Connection::open(path)
        .into_valid()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get::<_, bool>(0),
        )
        .into_valid()
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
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
