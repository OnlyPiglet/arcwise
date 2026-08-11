use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use arcwise_contracts::{
    CommandEnvelope, CommandId, CommitPosition, DomainEvent, EventEnvelope, EventId, EventScope,
    IdempotencyKey, PayloadDescriptor, PayloadPurpose, PayloadRef, RunId, Sha256Digest, Timestamp,
    TurnId,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    ArtifactError, ArtifactState, CONTEXT_MEDIA_TYPE, LineageError, LineageGraph,
    MemoryValidationError, PROJECTION_VERSION, ProjectionSnapshot, ThreadContextStateError,
    build_projection, validate_canonical_context, validate_canonical_memory,
};

pub(crate) const SCHEMA_VERSION: u64 = 2;
const MAX_REPLAY_LIMIT: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventProposal {
    pub event_id: EventId,
    pub scope: EventScope,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub payload_refs: Vec<PayloadRef>,
    pub event: DomainEvent,
    pub occurred_at: Timestamp,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitReceipt {
    pub command_id: CommandId,
    pub first_commit_position: CommitPosition,
    pub last_commit_position: CommitPosition,
    pub event_ids: Vec<EventId>,
}

#[derive(Debug)]
pub struct SqliteLedger {
    connection: Mutex<Connection>,
    commit_boundary: Arc<dyn LedgerCommitBoundary>,
    health: Mutex<StoreHealth>,
}

impl SqliteLedger {
    pub fn open_in_memory() -> Result<Self, LedgerError> {
        let connection = Connection::open_in_memory().map_err(LedgerError::sqlite)?;
        Self::initialize(connection, Arc::new(AllowLedgerCommits))
    }

    pub fn open_in_memory_with_commit_boundary(
        commit_boundary: Arc<dyn LedgerCommitBoundary>,
    ) -> Result<Self, LedgerError> {
        let connection = Connection::open_in_memory().map_err(LedgerError::sqlite)?;
        Self::initialize(connection, commit_boundary)
    }

    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, LedgerError> {
        let connection = Connection::open(path).map_err(LedgerError::sqlite)?;
        Self::initialize(connection, Arc::new(AllowLedgerCommits))
    }

    fn initialize(
        connection: Connection,
        commit_boundary: Arc<dyn LedgerCommitBoundary>,
    ) -> Result<Self, LedgerError> {
        let existing_version: Option<i64> = connection
            .query_row(
                "SELECT schema_version FROM schema_info WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .or_else(|error| match error {
                rusqlite::Error::SqliteFailure(_, Some(ref message))
                    if message.contains("no such table: schema_info") =>
                {
                    Ok(None)
                }
                other => Err(other),
            })
            .map_err(LedgerError::sqlite)?;
        if let Some(version) = existing_version
            && version != SCHEMA_VERSION as i64
        {
            return Err(LedgerError::UnsupportedSchemaVersion(version));
        }
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS schema_info (
                     singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                     schema_version INTEGER NOT NULL
                 );
                 INSERT INTO schema_info(singleton, schema_version)
                     VALUES (1, 2)
                     ON CONFLICT(singleton) DO NOTHING;
                 CREATE TABLE IF NOT EXISTS commands (
                     command_id TEXT PRIMARY KEY,
                     idempotency_key TEXT NOT NULL,
                     method TEXT NOT NULL,
                     principal TEXT NOT NULL,
                     command_hash TEXT NOT NULL,
                     result_json TEXT NOT NULL,
                     UNIQUE(principal, method, idempotency_key)
                 );
                 CREATE TABLE IF NOT EXISTS events (
                     commit_position INTEGER PRIMARY KEY,
                     event_id TEXT NOT NULL UNIQUE,
                     scope_key TEXT NOT NULL,
                     scope_json TEXT NOT NULL,
                     scope_sequence INTEGER NOT NULL,
                     run_id TEXT,
                     turn_id TEXT,
                     causation_command_id TEXT,
                     payload_refs_json TEXT NOT NULL,
                     event_json TEXT NOT NULL,
                     occurred_at INTEGER NOT NULL,
                     previous_hash TEXT,
                     event_hash TEXT NOT NULL,
                     UNIQUE(scope_key, scope_sequence)
                 );
                 CREATE INDEX IF NOT EXISTS events_scope_position
                     ON events(scope_key, commit_position);
                 CREATE TABLE IF NOT EXISTS payloads (
                     payload_ref TEXT PRIMARY KEY,
                     descriptor_json TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS projection_snapshot (
                     singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                     projection_version INTEGER NOT NULL,
                     as_of_commit_position INTEGER,
                     state_hash TEXT NOT NULL,
                     snapshot_json TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS migration_history (
                     migration_id INTEGER PRIMARY KEY AUTOINCREMENT,
                     from_schema_version INTEGER NOT NULL,
                     to_schema_version INTEGER NOT NULL,
                     backup_digest TEXT NOT NULL,
                     projection_state_hash TEXT NOT NULL,
                     migrated_at_unix_millis INTEGER NOT NULL
                 );",
            )
            .map_err(LedgerError::sqlite)?;
        let stored_version: i64 = connection
            .query_row(
                "SELECT schema_version FROM schema_info WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(LedgerError::sqlite)?;
        if stored_version != SCHEMA_VERSION as i64 {
            return Err(LedgerError::UnsupportedSchemaVersion(stored_version));
        }
        let ledger = Self {
            connection: Mutex::new(connection),
            commit_boundary,
            health: Mutex::new(StoreHealth::Writable),
        };
        match ledger.load_projection() {
            Ok(_) => Ok(ledger),
            Err(error) if projection_block_reason(&error).is_some() => Ok(ledger),
            Err(error) => Err(error),
        }
    }

    pub fn commit_command<T: Serialize>(
        &self,
        method: &str,
        principal: &str,
        command: &CommandEnvelope<T>,
        proposals: Vec<EventProposal>,
    ) -> Result<CommitReceipt, LedgerError> {
        self.ensure_writable()?;
        if method.is_empty() || principal.is_empty() {
            return Err(LedgerError::InvalidAdmissionIdentity);
        }
        if proposals.is_empty() {
            return Err(LedgerError::EmptyEventBatch);
        }
        if proposals
            .iter()
            .any(|proposal| proposal.scope != command.scope)
        {
            return Err(LedgerError::ScopeMismatch);
        }
        let command_hash = hash_command(command)?;
        let event_count = proposals.len();
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(LedgerError::sqlite)?;

        if let Some(existing) = read_existing_command(
            &transaction,
            &command.command_id,
            &command.idempotency_key,
            method,
            principal,
        )? {
            if existing.method != method
                || existing.principal != principal
                || existing.idempotency_key != command.idempotency_key.as_str()
                || existing.command_hash != command_hash
            {
                return Err(LedgerError::CommandIdempotencyConflict);
            }
            return serde_json::from_str(&existing.result_json).map_err(LedgerError::serialization);
        }

        let scope_key = scope_key(&command.scope)?;
        let current_scope_sequence = current_scope_sequence(&transaction, &scope_key)?;
        if let Some(expected) = command.expected_scope_sequence
            && expected != current_scope_sequence
        {
            return Err(LedgerError::ExpectedSequenceConflict {
                expected,
                actual: current_scope_sequence,
            });
        }

        let mut next_position = next_commit_position(&transaction)?;
        let mut next_scope_sequence = current_scope_sequence + 1;
        let mut previous_hash = current_scope_hash(&transaction, &scope_key)?;
        let mut staged_events = Vec::with_capacity(proposals.len());
        let mut first_position = None;
        let mut last_position = None;

        for proposal in proposals {
            let commit_position = CommitPosition::new(next_position)
                .map_err(|error| LedgerError::InvalidPersistedData(error.to_string()))?;
            let event_id = proposal.event_id;
            let mut envelope = EventEnvelope {
                event_id: event_id.clone(),
                commit_position,
                scope: proposal.scope,
                run_id: proposal.run_id,
                turn_id: proposal.turn_id,
                scope_sequence: next_scope_sequence,
                causation_command_id: Some(command.command_id.clone()),
                payload_refs: proposal.payload_refs,
                event: proposal.event,
                occurred_at: proposal.occurred_at,
                previous_hash: previous_hash.clone(),
                event_hash: Sha256Digest::hash_bytes(b"pending"),
            };
            envelope.event_hash = hash_event(&envelope)?;
            if first_position.is_none() {
                first_position = Some(commit_position);
            }
            last_position = Some(commit_position);
            previous_hash = Some(envelope.event_hash.clone());
            staged_events.push(envelope);
            next_position = next_position
                .checked_add(1)
                .ok_or(LedgerError::PositionOverflow)?;
            next_scope_sequence = next_scope_sequence
                .checked_add(1)
                .ok_or(LedgerError::PositionOverflow)?;
        }

        let existing_events = load_transaction_events(&transaction)?;
        validate_canonical_lineage(&existing_events, &staged_events)?;
        validate_canonical_artifacts(&existing_events, &staged_events)?;
        validate_canonical_context(&existing_events, &staged_events)?;
        validate_canonical_memory(&existing_events, &staged_events)?;
        validate_artifact_payload_descriptors(&transaction, &staged_events)?;
        validate_context_payload_descriptors(&transaction, &staged_events)?;
        validate_memory_payload_descriptors(&transaction, &existing_events, &staged_events)?;
        validate_tool_intent_payload_descriptors(&transaction, &existing_events, &staged_events)?;
        for event in &staged_events {
            insert_event(&transaction, &scope_key, event)?;
        }
        let event_ids = staged_events
            .iter()
            .map(|event| event.event_id.clone())
            .collect();

        let receipt = CommitReceipt {
            command_id: command.command_id.clone(),
            first_commit_position: first_position.ok_or(LedgerError::EmptyEventBatch)?,
            last_commit_position: last_position.ok_or(LedgerError::EmptyEventBatch)?,
            event_ids,
        };
        let result_json = serde_json::to_string(&receipt).map_err(LedgerError::serialization)?;
        transaction
            .execute(
                "INSERT INTO commands(
                    command_id, idempotency_key, method, principal, command_hash, result_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    command.command_id.as_str(),
                    command.idempotency_key.as_str(),
                    method,
                    principal,
                    command_hash.as_str(),
                    result_json,
                ],
            )
            .map_err(|error| match error {
                rusqlite::Error::SqliteFailure(ref failure, _)
                    if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
                {
                    LedgerError::CommandIdempotencyConflict
                }
                other => LedgerError::sqlite(other),
            })?;
        self.commit_boundary
            .before_transaction_commit(&LedgerCommitContext {
                method,
                principal,
                command_id: &command.command_id,
                event_count,
            })?;
        transaction.commit().map_err(LedgerError::sqlite)?;
        Ok(receipt)
    }

    pub fn existing_command_receipt<T: Serialize>(
        &self,
        method: &str,
        principal: &str,
        command: &CommandEnvelope<T>,
    ) -> Result<Option<CommitReceipt>, LedgerError> {
        if method.is_empty() || principal.is_empty() {
            return Err(LedgerError::InvalidAdmissionIdentity);
        }
        let command_hash = hash_command(command)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let existing = read_existing_command(
            &connection,
            &command.command_id,
            &command.idempotency_key,
            method,
            principal,
        )?;
        existing
            .map(|existing| {
                if existing.method != method
                    || existing.principal != principal
                    || existing.idempotency_key != command.idempotency_key.as_str()
                    || existing.command_hash != command_hash
                {
                    return Err(LedgerError::CommandIdempotencyConflict);
                }
                serde_json::from_str(&existing.result_json).map_err(LedgerError::serialization)
            })
            .transpose()
    }

    pub fn replay(
        &self,
        after: Option<CommitPosition>,
        limit: usize,
    ) -> Result<Vec<EventEnvelope>, LedgerError> {
        if limit == 0 || limit > MAX_REPLAY_LIMIT {
            return Err(LedgerError::InvalidReplayLimit(limit));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let after_value = after.map_or(0, CommitPosition::get);
        let after_i64 = to_i64(after_value)?;
        let limit_i64 = i64::try_from(limit).map_err(|_| LedgerError::PositionOverflow)?;
        let mut statement = connection
            .prepare(
                "SELECT commit_position, event_id, scope_json, scope_sequence, run_id, turn_id,
                        causation_command_id, payload_refs_json, event_json, occurred_at,
                        previous_hash, event_hash
                   FROM events
                  WHERE commit_position > ?1
                  ORDER BY commit_position ASC
                  LIMIT ?2",
            )
            .map_err(LedgerError::sqlite)?;
        let mut rows = statement
            .query(params![after_i64, limit_i64])
            .map_err(LedgerError::sqlite)?;
        let mut events = Vec::new();
        while let Some(row) = rows.next().map_err(LedgerError::sqlite)? {
            events.push(decode_event_row(row)?);
        }
        verify_replay(&events)?;
        Ok(events)
    }

    pub fn event_count(&self) -> Result<u64, LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .map_err(LedgerError::sqlite)?;
        u64::try_from(count).map_err(|_| LedgerError::InvalidPersistedData(count.to_string()))
    }

    pub fn current_scope_sequence(&self, scope: &EventScope) -> Result<u64, LedgerError> {
        let scope_key = scope_key(scope)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let value: i64 = connection
            .query_row(
                "SELECT COALESCE(MAX(scope_sequence), 0) FROM events WHERE scope_key = ?1",
                [scope_key],
                |row| row.get(0),
            )
            .map_err(LedgerError::sqlite)?;
        u64::try_from(value).map_err(|_| LedgerError::InvalidPersistedData(value.to_string()))
    }

    pub fn schema_version(&self) -> Result<u64, LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let version: i64 = connection
            .query_row(
                "SELECT schema_version FROM schema_info WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(LedgerError::sqlite)?;
        u64::try_from(version).map_err(|_| LedgerError::InvalidPersistedData(version.to_string()))
    }

    pub fn rebuild_projection(&self) -> Result<ProjectionSnapshot, LedgerError> {
        let events = self.replay_all()?;
        let snapshot = build_projection(&events).map_err(LedgerError::projection)?;
        let snapshot_json = serde_json::to_string(&snapshot).map_err(LedgerError::serialization)?;
        let as_of = snapshot
            .as_of_commit_position
            .map(CommitPosition::get)
            .map(to_i64)
            .transpose()?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        connection
            .execute(
                "INSERT INTO projection_snapshot(
                    singleton, projection_version, as_of_commit_position, state_hash, snapshot_json
                 ) VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT(singleton) DO UPDATE SET
                    projection_version = excluded.projection_version,
                    as_of_commit_position = excluded.as_of_commit_position,
                    state_hash = excluded.state_hash,
                    snapshot_json = excluded.snapshot_json",
                params![
                    to_i64(snapshot.projection_version)?,
                    as_of,
                    snapshot.state_hash.as_str(),
                    snapshot_json,
                ],
            )
            .map_err(LedgerError::sqlite)?;
        self.set_health(StoreHealth::Writable)?;
        Ok(snapshot)
    }

    pub fn load_projection(&self) -> Result<Option<ProjectionSnapshot>, LedgerError> {
        let result = self.read_projection();
        if let Err(error) = &result
            && let Some((stable_code, safe_summary)) = projection_block_reason(error)
        {
            self.set_health(StoreHealth::Blocked {
                stable_code: stable_code.to_owned(),
                safe_summary,
            })?;
        }
        result
    }

    fn read_projection(&self) -> Result<Option<ProjectionSnapshot>, LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let stored: Option<(i64, Option<i64>, String, String)> = connection
            .query_row(
                "SELECT projection_version, as_of_commit_position, state_hash, snapshot_json
                   FROM projection_snapshot
                  WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(LedgerError::sqlite)?;
        let Some((version, as_of, state_hash, snapshot_json)) = stored else {
            return Ok(None);
        };
        if version != PROJECTION_VERSION as i64 {
            return Err(LedgerError::ProjectionVersionMismatch {
                expected: PROJECTION_VERSION,
                actual: version,
            });
        }
        let snapshot: ProjectionSnapshot =
            serde_json::from_str(&snapshot_json).map_err(LedgerError::serialization)?;
        let stored_as_of = as_of
            .map(|value| {
                let value = u64::try_from(value)
                    .map_err(|_| LedgerError::InvalidPersistedData(value.to_string()))?;
                CommitPosition::new(value).map_err(invalid_data)
            })
            .transpose()?;
        if snapshot.projection_version != PROJECTION_VERSION
            || snapshot.as_of_commit_position != stored_as_of
            || snapshot.state_hash.as_str() != state_hash
        {
            return Err(LedgerError::ProjectionMetadataMismatch);
        }
        snapshot.validate_hash().map_err(LedgerError::projection)?;
        Ok(Some(snapshot))
    }

    pub fn health(&self) -> Result<StoreHealth, LedgerError> {
        self.health
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)
            .map(|health| health.clone())
    }

    pub fn clear_rebuildable_projection(&self) -> Result<(), LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        connection
            .execute("DELETE FROM projection_snapshot WHERE singleton = 1", [])
            .map_err(LedgerError::sqlite)?;
        Ok(())
    }

    pub fn replay_all(&self) -> Result<Vec<EventEnvelope>, LedgerError> {
        let mut events = Vec::new();
        let mut after = None;
        loop {
            let page = self.replay(after, MAX_REPLAY_LIMIT)?;
            if page.is_empty() {
                break;
            }
            after = page.last().map(|event| event.commit_position);
            let page_len = page.len();
            events.extend(page);
            if page_len < MAX_REPLAY_LIMIT {
                break;
            }
        }
        verify_replay(&events)?;
        Ok(events)
    }

    pub fn register_payload(&self, descriptor: &PayloadDescriptor) -> Result<(), LedgerError> {
        self.ensure_writable()?;
        let descriptor_json =
            serde_json::to_string(descriptor).map_err(LedgerError::serialization)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(LedgerError::sqlite)?;
        let existing: Option<String> = transaction
            .query_row(
                "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
                [descriptor.payload_ref.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(LedgerError::sqlite)?;
        if let Some(existing_json) = existing {
            if existing_json == descriptor_json {
                return Ok(());
            }
            return Err(LedgerError::PayloadConflict(descriptor.payload_ref.clone()));
        }
        transaction
            .execute(
                "INSERT INTO payloads(payload_ref, descriptor_json) VALUES (?1, ?2)",
                params![descriptor.payload_ref.as_str(), descriptor_json],
            )
            .map_err(LedgerError::sqlite)?;
        transaction.commit().map_err(LedgerError::sqlite)
    }

    pub fn payload_descriptor(
        &self,
        payload_ref: &PayloadRef,
    ) -> Result<Option<PayloadDescriptor>, LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let value: Option<String> = connection
            .query_row(
                "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
                [payload_ref.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(LedgerError::sqlite)?;
        value
            .map(|json| serde_json::from_str(&json).map_err(LedgerError::serialization))
            .transpose()
    }

    pub fn payload_count_for_purpose(&self, purpose: PayloadPurpose) -> Result<u64, LedgerError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| LedgerError::LockPoisoned)?;
        let mut statement = connection
            .prepare("SELECT descriptor_json FROM payloads")
            .map_err(LedgerError::sqlite)?;
        let mut rows = statement.query([]).map_err(LedgerError::sqlite)?;
        let mut count = 0_u64;
        while let Some(row) = rows.next().map_err(LedgerError::sqlite)? {
            let descriptor_json: String = row.get(0).map_err(LedgerError::sqlite)?;
            let descriptor: PayloadDescriptor =
                serde_json::from_str(&descriptor_json).map_err(LedgerError::serialization)?;
            if descriptor.purpose == purpose {
                count = count.checked_add(1).ok_or(LedgerError::PositionOverflow)?;
            }
        }
        Ok(count)
    }

    fn ensure_writable(&self) -> Result<(), LedgerError> {
        match self.health()? {
            StoreHealth::Writable => Ok(()),
            StoreHealth::Blocked {
                stable_code,
                safe_summary,
            } => Err(LedgerError::StoreBlocked {
                stable_code,
                safe_summary,
            }),
        }
    }

    fn set_health(&self, next: StoreHealth) -> Result<(), LedgerError> {
        let mut health = self.health.lock().map_err(|_| LedgerError::LockPoisoned)?;
        *health = next;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreHealth {
    Writable,
    Blocked {
        stable_code: String,
        safe_summary: String,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct LedgerCommitContext<'a> {
    pub method: &'a str,
    pub principal: &'a str,
    pub command_id: &'a CommandId,
    pub event_count: usize,
}

pub trait LedgerCommitBoundary: std::fmt::Debug + Send + Sync {
    fn before_transaction_commit(
        &self,
        context: &LedgerCommitContext<'_>,
    ) -> Result<(), LedgerError>;
}

#[derive(Debug)]
struct AllowLedgerCommits;

impl LedgerCommitBoundary for AllowLedgerCommits {
    fn before_transaction_commit(
        &self,
        _context: &LedgerCommitContext<'_>,
    ) -> Result<(), LedgerError> {
        Ok(())
    }
}

#[derive(Debug)]
struct ExistingCommand {
    idempotency_key: String,
    method: String,
    principal: String,
    command_hash: Sha256Digest,
    result_json: String,
}

fn read_existing_command(
    connection: &Connection,
    command_id: &CommandId,
    idempotency_key: &IdempotencyKey,
    method: &str,
    principal: &str,
) -> Result<Option<ExistingCommand>, LedgerError> {
    let row = connection
        .query_row(
            "SELECT idempotency_key, method, principal, command_hash, result_json
               FROM commands
              WHERE command_id = ?1
                 OR (idempotency_key = ?2 AND method = ?3 AND principal = ?4)
              LIMIT 1",
            params![
                command_id.as_str(),
                idempotency_key.as_str(),
                method,
                principal
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()
        .map_err(LedgerError::sqlite)?;
    row.map(
        |(key, stored_method, stored_principal, hash, result_json)| {
            Ok(ExistingCommand {
                idempotency_key: key,
                method: stored_method,
                principal: stored_principal,
                command_hash: Sha256Digest::parse(hash)
                    .map_err(|error| LedgerError::InvalidPersistedData(error.to_string()))?,
                result_json,
            })
        },
    )
    .transpose()
}

fn current_scope_sequence(
    transaction: &rusqlite::Transaction<'_>,
    scope_key: &str,
) -> Result<u64, LedgerError> {
    let value: i64 = transaction
        .query_row(
            "SELECT COALESCE(MAX(scope_sequence), 0) FROM events WHERE scope_key = ?1",
            [scope_key],
            |row| row.get(0),
        )
        .map_err(LedgerError::sqlite)?;
    u64::try_from(value).map_err(|_| LedgerError::InvalidPersistedData(value.to_string()))
}

fn current_scope_hash(
    transaction: &rusqlite::Transaction<'_>,
    scope_key: &str,
) -> Result<Option<Sha256Digest>, LedgerError> {
    let value: Option<String> = transaction
        .query_row(
            "SELECT event_hash FROM events WHERE scope_key = ?1 ORDER BY scope_sequence DESC LIMIT 1",
            [scope_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(LedgerError::sqlite)?;
    value
        .map(Sha256Digest::parse)
        .transpose()
        .map_err(|error| LedgerError::InvalidPersistedData(error.to_string()))
}

fn next_commit_position(transaction: &rusqlite::Transaction<'_>) -> Result<u64, LedgerError> {
    let value: i64 = transaction
        .query_row(
            "SELECT COALESCE(MAX(commit_position), 0) + 1 FROM events",
            [],
            |row| row.get(0),
        )
        .map_err(LedgerError::sqlite)?;
    u64::try_from(value).map_err(|_| LedgerError::PositionOverflow)
}

fn validate_canonical_lineage(
    existing: &[EventEnvelope],
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    let mut graph = LineageGraph::default();
    let mut batch_start = 0;
    while batch_start < existing.len() {
        let command_id = existing[batch_start].causation_command_id.as_ref();
        let mut batch_end = batch_start + 1;
        if command_id.is_some() {
            while batch_end < existing.len()
                && existing[batch_end].causation_command_id.as_ref() == command_id
            {
                batch_end += 1;
            }
        }
        graph.apply_event_batch(&existing[batch_start..batch_end])?;
        batch_start = batch_end;
    }
    graph.apply_event_batch(staged_events)?;
    Ok(())
}

fn validate_canonical_artifacts(
    existing: &[EventEnvelope],
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    let mut state = ArtifactState::default();
    state.apply_event_batch(existing, true)?;
    state.apply_event_batch(staged_events, false)?;
    Ok(())
}

fn validate_artifact_payload_descriptors(
    transaction: &rusqlite::Transaction<'_>,
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    for envelope in staged_events {
        let DomainEvent::ArtifactSealed {
            artifact_ref,
            payload_ref: Some(payload_ref),
            media_type: Some(media_type),
            byte_length: Some(byte_length),
            content_hash,
            ..
        } = &envelope.event
        else {
            continue;
        };
        let descriptor_json: Option<String> = transaction
            .query_row(
                "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
                [payload_ref.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(LedgerError::sqlite)?;
        let descriptor_json =
            descriptor_json.ok_or_else(|| ArtifactError::PayloadDescriptorUnknown {
                artifact_ref: artifact_ref.clone(),
                payload_ref: payload_ref.clone(),
            })?;
        let descriptor: PayloadDescriptor =
            serde_json::from_str(&descriptor_json).map_err(LedgerError::serialization)?;
        if descriptor.purpose != PayloadPurpose::Artifact {
            return Err(ArtifactError::PayloadPurposeMismatch {
                artifact_ref: artifact_ref.clone(),
                payload_ref: payload_ref.clone(),
            }
            .into());
        }
        if descriptor.payload_ref != *payload_ref
            || descriptor.media_type != *media_type
            || descriptor.byte_length != *byte_length
            || descriptor.content_hash != *content_hash
        {
            return Err(ArtifactError::PayloadDescriptorMismatch {
                artifact_ref: artifact_ref.clone(),
                payload_ref: payload_ref.clone(),
            }
            .into());
        }
    }
    Ok(())
}

fn validate_context_payload_descriptors(
    transaction: &rusqlite::Transaction<'_>,
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    for envelope in staged_events {
        match &envelope.event {
            DomainEvent::ThreadContextWritten { entry } => {
                let payload_ref = entry.value_payload_ref.as_ref().ok_or_else(|| {
                    LedgerError::ContextPayloadMissing(entry.revision_ref.clone())
                })?;
                if !envelope.payload_refs.contains(payload_ref) {
                    return Err(LedgerError::ContextPayloadReferenceMissing {
                        revision_ref: entry.revision_ref.clone(),
                        payload_ref: payload_ref.clone(),
                    });
                }
                let descriptor_json: Option<String> = transaction
                    .query_row(
                        "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
                        [payload_ref.as_str()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(LedgerError::sqlite)?;
                let descriptor_json =
                    descriptor_json.ok_or_else(|| LedgerError::ContextPayloadUnknown {
                        revision_ref: entry.revision_ref.clone(),
                        payload_ref: payload_ref.clone(),
                    })?;
                let descriptor: PayloadDescriptor =
                    serde_json::from_str(&descriptor_json).map_err(LedgerError::serialization)?;
                if descriptor.purpose != PayloadPurpose::Context {
                    return Err(LedgerError::ContextPayloadPurposeMismatch {
                        revision_ref: entry.revision_ref.clone(),
                        payload_ref: payload_ref.clone(),
                    });
                }
                if descriptor.payload_ref != *payload_ref
                    || descriptor.owner_session_id != entry.session_id
                    || descriptor.media_type != CONTEXT_MEDIA_TYPE
                    || descriptor.content_hash != entry.value_hash
                {
                    return Err(LedgerError::ContextPayloadDescriptorMismatch {
                        revision_ref: entry.revision_ref.clone(),
                        payload_ref: payload_ref.clone(),
                    });
                }
            }
            DomainEvent::ThreadContextDeleted { entry }
                if entry.value_payload_ref.is_some() || !envelope.payload_refs.is_empty() =>
            {
                return Err(LedgerError::ContextDeleteContainsPayload(
                    entry.revision_ref.clone(),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_memory_payload_descriptors(
    transaction: &rusqlite::Transaction<'_>,
    existing_events: &[EventEnvelope],
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    let mut recall_sessions = existing_events
        .iter()
        .chain(staged_events.iter())
        .filter_map(|event| match &event.event {
            DomainEvent::ThreadContextRecallCompleted { record } => {
                Some((record.recall_id.clone(), record.session_id.clone()))
            }
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    for envelope in staged_events {
        match &envelope.event {
            DomainEvent::ThreadContextProposalCreated { proposal } => {
                let payload_ref = proposal.value_payload_ref.as_ref().ok_or_else(|| {
                    LedgerError::MemoryPayloadInvalid(proposal.proposal_id.to_string())
                })?;
                if envelope.payload_refs.len() != 1
                    || envelope.payload_refs.first() != Some(payload_ref)
                {
                    return Err(LedgerError::MemoryPayloadInvalid(
                        proposal.proposal_id.to_string(),
                    ));
                }
                let descriptor = transaction_payload_descriptor(transaction, payload_ref)?
                    .ok_or_else(|| {
                        LedgerError::MemoryPayloadInvalid(proposal.proposal_id.to_string())
                    })?;
                if descriptor.owner_session_id != proposal.session_id
                    || descriptor.purpose != PayloadPurpose::Context
                    || descriptor.media_type != CONTEXT_MEDIA_TYPE
                    || descriptor.content_hash != proposal.value_hash
                {
                    return Err(LedgerError::MemoryPayloadInvalid(
                        proposal.proposal_id.to_string(),
                    ));
                }
            }
            DomainEvent::ThreadContextRecallCompleted { record } => {
                recall_sessions.insert(record.recall_id.clone(), record.session_id.clone());
            }
            DomainEvent::ModelContextAssembled { snapshot } => {
                let expected_refs = snapshot
                    .ordered_segments
                    .iter()
                    .filter_map(|segment| segment.rendered_part_ref.clone())
                    .collect::<Vec<_>>();
                if expected_refs != envelope.payload_refs {
                    return Err(LedgerError::MemoryPayloadInvalid(
                        snapshot.snapshot_id.to_string(),
                    ));
                }
                let session_id = match snapshot.recall_id.as_ref() {
                    Some(recall_id) => Some(recall_sessions.get(recall_id).ok_or_else(|| {
                        LedgerError::MemoryPayloadInvalid(snapshot.snapshot_id.to_string())
                    })?),
                    None if expected_refs.is_empty() => None,
                    None => {
                        return Err(LedgerError::MemoryPayloadInvalid(
                            snapshot.snapshot_id.to_string(),
                        ));
                    }
                };
                for segment in &snapshot.ordered_segments {
                    let payload_ref = segment.rendered_part_ref.as_ref().ok_or_else(|| {
                        LedgerError::MemoryPayloadInvalid(snapshot.snapshot_id.to_string())
                    })?;
                    let descriptor = transaction_payload_descriptor(transaction, payload_ref)?
                        .ok_or_else(|| {
                            LedgerError::MemoryPayloadInvalid(snapshot.snapshot_id.to_string())
                        })?;
                    if session_id
                        .is_none_or(|session_id| &descriptor.owner_session_id != session_id)
                        || descriptor.purpose != PayloadPurpose::Context
                        || descriptor.media_type != CONTEXT_MEDIA_TYPE
                        || Some(&descriptor.content_hash) != segment.rendered_part_hash.as_ref()
                    {
                        return Err(LedgerError::MemoryPayloadInvalid(
                            snapshot.snapshot_id.to_string(),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn transaction_payload_descriptor(
    transaction: &rusqlite::Transaction<'_>,
    payload_ref: &PayloadRef,
) -> Result<Option<PayloadDescriptor>, LedgerError> {
    let descriptor_json: Option<String> = transaction
        .query_row(
            "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
            [payload_ref.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(LedgerError::sqlite)?;
    descriptor_json
        .map(|json| serde_json::from_str(&json).map_err(LedgerError::serialization))
        .transpose()
}

fn validate_tool_intent_payload_descriptors(
    transaction: &rusqlite::Transaction<'_>,
    existing_events: &[EventEnvelope],
    staged_events: &[EventEnvelope],
) -> Result<(), LedgerError> {
    let mut completed_model_calls = existing_events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ModelCallCompleted { call_ref, .. } => Some((
                call_ref.clone(),
                (
                    event.scope.clone(),
                    event.run_id.clone(),
                    event.turn_id.clone(),
                ),
            )),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    for envelope in staged_events {
        if let DomainEvent::ModelCallCompleted { call_ref, .. } = &envelope.event {
            completed_model_calls.insert(
                call_ref.clone(),
                (
                    envelope.scope.clone(),
                    envelope.run_id.clone(),
                    envelope.turn_id.clone(),
                ),
            );
            continue;
        }
        let DomainEvent::ToolCallStarted {
            call_ref,
            model_call_ref,
            argument_payload_ref,
            argument_hash,
            ..
        } = &envelope.event
        else {
            continue;
        };
        let model_call_ref = model_call_ref
            .as_ref()
            .ok_or_else(|| LedgerError::ToolOriginModelCallMissing(call_ref.clone()))?;
        let Some((model_scope, model_run_id, model_turn_id)) =
            completed_model_calls.get(model_call_ref)
        else {
            return Err(LedgerError::ToolOriginModelCallUnknown {
                call_ref: call_ref.clone(),
                model_call_ref: model_call_ref.clone(),
            });
        };
        if model_scope != &envelope.scope
            || model_run_id.as_ref() != envelope.run_id.as_ref()
            || model_turn_id.as_ref() != envelope.turn_id.as_ref()
            || envelope.run_id.is_none()
            || envelope.turn_id.is_none()
        {
            return Err(LedgerError::ToolOriginModelCallContextMismatch {
                call_ref: call_ref.clone(),
                model_call_ref: model_call_ref.clone(),
            });
        }
        let payload_ref = argument_payload_ref
            .as_ref()
            .ok_or_else(|| LedgerError::ToolIntentPayloadMissing(call_ref.clone()))?;
        if !envelope.payload_refs.contains(payload_ref) {
            return Err(LedgerError::ToolIntentPayloadReferenceMissing {
                call_ref: call_ref.clone(),
                payload_ref: payload_ref.clone(),
            });
        }
        let descriptor_json: Option<String> = transaction
            .query_row(
                "SELECT descriptor_json FROM payloads WHERE payload_ref = ?1",
                [payload_ref.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(LedgerError::sqlite)?;
        let descriptor_json =
            descriptor_json.ok_or_else(|| LedgerError::ToolIntentPayloadUnknown {
                call_ref: call_ref.clone(),
                payload_ref: payload_ref.clone(),
            })?;
        let descriptor: PayloadDescriptor =
            serde_json::from_str(&descriptor_json).map_err(LedgerError::serialization)?;
        if descriptor.purpose != PayloadPurpose::ToolIntent {
            return Err(LedgerError::ToolIntentPayloadPurposeMismatch {
                call_ref: call_ref.clone(),
                payload_ref: payload_ref.clone(),
            });
        }
        if descriptor.payload_ref != *payload_ref
            || descriptor.media_type != "application/json"
            || descriptor.content_hash != *argument_hash
        {
            return Err(LedgerError::ToolIntentPayloadDescriptorMismatch {
                call_ref: call_ref.clone(),
                payload_ref: payload_ref.clone(),
            });
        }
    }
    Ok(())
}

fn load_transaction_events(
    transaction: &rusqlite::Transaction<'_>,
) -> Result<Vec<EventEnvelope>, LedgerError> {
    let mut statement = transaction
        .prepare(
            "SELECT commit_position, event_id, scope_json, scope_sequence, run_id, turn_id,
                    causation_command_id, payload_refs_json, event_json, occurred_at,
                    previous_hash, event_hash
               FROM events
              ORDER BY commit_position ASC",
        )
        .map_err(LedgerError::sqlite)?;
    let mut rows = statement.query([]).map_err(LedgerError::sqlite)?;
    let mut events = Vec::new();
    while let Some(row) = rows.next().map_err(LedgerError::sqlite)? {
        events.push(decode_event_row(row)?);
    }
    Ok(events)
}

fn insert_event(
    transaction: &rusqlite::Transaction<'_>,
    scope_key: &str,
    event: &EventEnvelope,
) -> Result<(), LedgerError> {
    let scope_json = serde_json::to_string(&event.scope).map_err(LedgerError::serialization)?;
    let payload_refs_json =
        serde_json::to_string(&event.payload_refs).map_err(LedgerError::serialization)?;
    let event_json = serde_json::to_string(&event.event).map_err(LedgerError::serialization)?;
    transaction
        .execute(
            "INSERT INTO events(
                commit_position, event_id, scope_key, scope_json, scope_sequence, run_id,
                turn_id, causation_command_id, payload_refs_json, event_json, occurred_at,
                previous_hash, event_hash
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                to_i64(event.commit_position.get())?,
                event.event_id.as_str(),
                scope_key,
                scope_json,
                to_i64(event.scope_sequence)?,
                event.run_id.as_ref().map(RunId::as_str),
                event.turn_id.as_ref().map(TurnId::as_str),
                event.causation_command_id.as_ref().map(CommandId::as_str),
                payload_refs_json,
                event_json,
                event.occurred_at.as_unix_millis(),
                event.previous_hash.as_ref().map(Sha256Digest::as_str),
                event.event_hash.as_str(),
            ],
        )
        .map_err(LedgerError::sqlite)?;
    Ok(())
}

pub(crate) fn decode_event_row(row: &rusqlite::Row<'_>) -> Result<EventEnvelope, LedgerError> {
    let commit_position_raw: i64 = row.get(0).map_err(LedgerError::sqlite)?;
    let event_id_raw: String = row.get(1).map_err(LedgerError::sqlite)?;
    let scope_json: String = row.get(2).map_err(LedgerError::sqlite)?;
    let scope_sequence_raw: i64 = row.get(3).map_err(LedgerError::sqlite)?;
    let run_id_raw: Option<String> = row.get(4).map_err(LedgerError::sqlite)?;
    let turn_id_raw: Option<String> = row.get(5).map_err(LedgerError::sqlite)?;
    let command_id_raw: Option<String> = row.get(6).map_err(LedgerError::sqlite)?;
    let payload_refs_json: String = row.get(7).map_err(LedgerError::sqlite)?;
    let event_json: String = row.get(8).map_err(LedgerError::sqlite)?;
    let occurred_at: i64 = row.get(9).map_err(LedgerError::sqlite)?;
    let previous_hash_raw: Option<String> = row.get(10).map_err(LedgerError::sqlite)?;
    let event_hash_raw: String = row.get(11).map_err(LedgerError::sqlite)?;

    Ok(EventEnvelope {
        event_id: EventId::parse(event_id_raw).map_err(invalid_data)?,
        commit_position: CommitPosition::new(
            u64::try_from(commit_position_raw)
                .map_err(|_| LedgerError::InvalidPersistedData(commit_position_raw.to_string()))?,
        )
        .map_err(invalid_data)?,
        scope: serde_json::from_str(&scope_json).map_err(LedgerError::serialization)?,
        run_id: run_id_raw
            .map(RunId::parse)
            .transpose()
            .map_err(invalid_data)?,
        turn_id: turn_id_raw
            .map(TurnId::parse)
            .transpose()
            .map_err(invalid_data)?,
        scope_sequence: u64::try_from(scope_sequence_raw)
            .map_err(|_| LedgerError::InvalidPersistedData(scope_sequence_raw.to_string()))?,
        causation_command_id: command_id_raw
            .map(CommandId::parse)
            .transpose()
            .map_err(invalid_data)?,
        payload_refs: serde_json::from_str(&payload_refs_json)
            .map_err(LedgerError::serialization)?,
        event: serde_json::from_str(&event_json).map_err(LedgerError::serialization)?,
        occurred_at: Timestamp::from_unix_millis(occurred_at),
        previous_hash: previous_hash_raw
            .map(Sha256Digest::parse)
            .transpose()
            .map_err(invalid_data)?,
        event_hash: Sha256Digest::parse(event_hash_raw).map_err(invalid_data)?,
    })
}

pub(crate) fn verify_replay(events: &[EventEnvelope]) -> Result<(), LedgerError> {
    let mut last_by_scope = BTreeMap::<EventScope, (u64, Sha256Digest)>::new();
    let mut last_position = None;
    for event in events {
        if hash_event(event)? != event.event_hash {
            return Err(LedgerError::EventHashInvalid(event.event_id.clone()));
        }
        if let Some(position) = last_position
            && event.commit_position.get() <= position
        {
            return Err(LedgerError::GlobalPositionInvalid);
        }
        last_position = Some(event.commit_position.get());
        if let Some((sequence, hash)) = last_by_scope.get(&event.scope)
            && (event.scope_sequence != sequence + 1 || event.previous_hash.as_ref() != Some(hash))
        {
            return Err(LedgerError::ScopeChainInvalid(event.event_id.clone()));
        }
        last_by_scope.insert(
            event.scope.clone(),
            (event.scope_sequence, event.event_hash.clone()),
        );
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandHashMaterial<'a, T> {
    client_instance_id: &'a arcwise_contracts::ClientInstanceId,
    scope: &'a EventScope,
    expected_scope_sequence: Option<u64>,
    session_control_lease: &'a Option<String>,
    payload: &'a T,
}

fn hash_command<T: Serialize>(command: &CommandEnvelope<T>) -> Result<Sha256Digest, LedgerError> {
    let material = CommandHashMaterial {
        client_instance_id: &command.client_instance_id,
        scope: &command.scope,
        expected_scope_sequence: command.expected_scope_sequence,
        session_control_lease: &command.session_control_lease,
        payload: &command.payload,
    };
    let bytes = serde_json::to_vec(&material).map_err(LedgerError::serialization)?;
    Ok(Sha256Digest::hash_bytes(&bytes))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EventHashMaterial<'a> {
    event_id: &'a EventId,
    commit_position: CommitPosition,
    scope: &'a EventScope,
    run_id: &'a Option<RunId>,
    turn_id: &'a Option<TurnId>,
    scope_sequence: u64,
    causation_command_id: &'a Option<CommandId>,
    payload_refs: &'a [PayloadRef],
    event: &'a DomainEvent,
    occurred_at: Timestamp,
    previous_hash: &'a Option<Sha256Digest>,
}

fn hash_event(event: &EventEnvelope) -> Result<Sha256Digest, LedgerError> {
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
    let bytes = serde_json::to_vec(&material).map_err(LedgerError::serialization)?;
    Ok(Sha256Digest::hash_bytes(&bytes))
}

fn scope_key(scope: &EventScope) -> Result<String, LedgerError> {
    serde_json::to_string(scope).map_err(LedgerError::serialization)
}

pub(crate) fn to_i64(value: u64) -> Result<i64, LedgerError> {
    i64::try_from(value).map_err(|_| LedgerError::PositionOverflow)
}

fn invalid_data(error: impl std::fmt::Display) -> LedgerError {
    LedgerError::InvalidPersistedData(error.to_string())
}

fn projection_block_reason(error: &LedgerError) -> Option<(&'static str, String)> {
    match error {
        LedgerError::ProjectionVersionMismatch { .. } => Some((
            "PROJECTION_VERSION_MISMATCH",
            "stored projection version is incompatible".to_owned(),
        )),
        LedgerError::ProjectionMetadataMismatch => Some((
            "PROJECTION_METADATA_MISMATCH",
            "stored projection metadata is inconsistent".to_owned(),
        )),
        LedgerError::Projection(summary) if summary.contains("state hash") => Some((
            "PROJECTION_STATE_HASH_MISMATCH",
            "stored projection state hash is invalid".to_owned(),
        )),
        LedgerError::Projection(_) => Some((
            "PROJECTION_REDUCER_INVALID",
            "stored projection could not be validated".to_owned(),
        )),
        LedgerError::Serialization(_) | LedgerError::InvalidPersistedData(_) => Some((
            "PROJECTION_SNAPSHOT_INVALID",
            "stored projection snapshot is invalid".to_owned(),
        )),
        _ => None,
    }
}

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("SQLite operation failed: {0}")]
    Sqlite(String),
    #[error("serialization failed: {0}")]
    Serialization(String),
    #[error("ledger lock is poisoned")]
    LockPoisoned,
    #[error("method and principal must be explicit")]
    InvalidAdmissionIdentity,
    #[error("command id or idempotency key was reused with different content")]
    CommandIdempotencyConflict,
    #[error("event proposal scope does not match command scope")]
    ScopeMismatch,
    #[error("event batch must not be empty")]
    EmptyEventBatch,
    #[error("expected scope sequence {expected}, current sequence is {actual}")]
    ExpectedSequenceConflict { expected: u64, actual: u64 },
    #[error("commit or scope position overflow")]
    PositionOverflow,
    #[error("replay limit {0} is outside the supported range")]
    InvalidReplayLimit(usize),
    #[error("persisted event {0} has an invalid hash")]
    EventHashInvalid(EventId),
    #[error("persisted event {0} breaks its scope sequence or hash chain")]
    ScopeChainInvalid(EventId),
    #[error("global commit positions are not strictly increasing")]
    GlobalPositionInvalid,
    #[error("canonical lineage validation failed: {0}")]
    Lineage(#[from] LineageError),
    #[error("canonical artifact validation failed: {0}")]
    Artifact(#[from] ArtifactError),
    #[error("canonical Thread Context validation failed: {0}")]
    Context(#[from] ThreadContextStateError),
    #[error("canonical memory workflow validation failed: {0}")]
    Memory(#[from] MemoryValidationError),
    #[error("persisted data is invalid: {0}")]
    InvalidPersistedData(String),
    #[error("schema version {0} is not supported")]
    UnsupportedSchemaVersion(i64),
    #[error("payload {0} conflicts with an existing immutable descriptor")]
    PayloadConflict(PayloadRef),
    #[error("Thread Context revision {0:?} does not reference a protected payload")]
    ContextPayloadMissing(arcwise_contracts::ThreadContextRevisionRef),
    #[error("Thread Context revision {revision_ref:?} does not declare payload {payload_ref}")]
    ContextPayloadReferenceMissing {
        revision_ref: arcwise_contracts::ThreadContextRevisionRef,
        payload_ref: PayloadRef,
    },
    #[error("Thread Context revision {revision_ref:?} references unknown payload {payload_ref}")]
    ContextPayloadUnknown {
        revision_ref: arcwise_contracts::ThreadContextRevisionRef,
        payload_ref: PayloadRef,
    },
    #[error("Thread Context revision {revision_ref:?} payload {payload_ref} is not Context data")]
    ContextPayloadPurposeMismatch {
        revision_ref: arcwise_contracts::ThreadContextRevisionRef,
        payload_ref: PayloadRef,
    },
    #[error(
        "Thread Context revision {revision_ref:?} payload {payload_ref} does not match its descriptor"
    )]
    ContextPayloadDescriptorMismatch {
        revision_ref: arcwise_contracts::ThreadContextRevisionRef,
        payload_ref: PayloadRef,
    },
    #[error("deleted Thread Context revision {0:?} must not carry a payload")]
    ContextDeleteContainsPayload(arcwise_contracts::ThreadContextRevisionRef),
    #[error("memory resource {0} has an invalid protected payload descriptor")]
    MemoryPayloadInvalid(String),
    #[error("Tool call {0} does not identify its originating Model call")]
    ToolOriginModelCallMissing(arcwise_contracts::CallRef),
    #[error("Tool call {call_ref} references incomplete or unknown Model call {model_call_ref}")]
    ToolOriginModelCallUnknown {
        call_ref: arcwise_contracts::CallRef,
        model_call_ref: arcwise_contracts::CallRef,
    },
    #[error(
        "Tool call {call_ref} references Model call {model_call_ref} from another execution context"
    )]
    ToolOriginModelCallContextMismatch {
        call_ref: arcwise_contracts::CallRef,
        model_call_ref: arcwise_contracts::CallRef,
    },
    #[error("Tool call {0} does not reference its protected argument payload")]
    ToolIntentPayloadMissing(arcwise_contracts::CallRef),
    #[error("Tool call {call_ref} payload {payload_ref} is not declared by its event")]
    ToolIntentPayloadReferenceMissing {
        call_ref: arcwise_contracts::CallRef,
        payload_ref: PayloadRef,
    },
    #[error("Tool call {call_ref} references unknown payload {payload_ref}")]
    ToolIntentPayloadUnknown {
        call_ref: arcwise_contracts::CallRef,
        payload_ref: PayloadRef,
    },
    #[error("Tool call {call_ref} payload {payload_ref} is not a Tool intent")]
    ToolIntentPayloadPurposeMismatch {
        call_ref: arcwise_contracts::CallRef,
        payload_ref: PayloadRef,
    },
    #[error("Tool call {call_ref} payload {payload_ref} does not match its descriptor")]
    ToolIntentPayloadDescriptorMismatch {
        call_ref: arcwise_contracts::CallRef,
        payload_ref: PayloadRef,
    },
    #[error("projection rebuild or validation failed: {0}")]
    Projection(String),
    #[error("projection version mismatch: expected {expected}, got {actual}")]
    ProjectionVersionMismatch { expected: u64, actual: i64 },
    #[error("projection metadata does not match its stored snapshot")]
    ProjectionMetadataMismatch,
    #[error("ledger commit rejected with {stable_code}: {safe_summary}")]
    CommitBoundaryRejected {
        stable_code: String,
        safe_summary: String,
    },
    #[error("canonical store is blocked with {stable_code}: {safe_summary}")]
    StoreBlocked {
        stable_code: String,
        safe_summary: String,
    },
}

impl LedgerError {
    fn sqlite(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }

    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }

    fn projection(error: crate::ProjectionError) -> Self {
        Self::Projection(error.to_string())
    }
}
