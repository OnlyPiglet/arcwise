use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Mutex,
};

use arcwise_contracts::{
    DiagnosticContext, DiagnosticFailure, DiagnosticId, DiagnosticOutcome, DiagnosticPayload,
    DiagnosticQuery, DiagnosticStatus, EventId, OperationDiagnostic, OperationKind, OperationStage,
    Timestamp, TraceId,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const DIAGNOSTIC_SCHEMA_VERSION: i64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOperationDiagnostic {
    pub context: DiagnosticContext,
    pub parent_diagnostic_id: Option<DiagnosticId>,
    pub operation_kind: OperationKind,
    pub stage: OperationStage,
    pub resource_refs: Vec<String>,
    pub started_at: Timestamp,
    pub attempt: u32,
    pub payload: Option<DiagnosticPayload>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalDiagnostic {
    pub status: DiagnosticStatus,
    pub ended_at: Timestamp,
    pub ledger_event_refs: Vec<EventId>,
    pub outcome: DiagnosticOutcome,
    pub failure: Option<DiagnosticFailure>,
}

#[derive(Debug)]
pub struct DiagnosticStore {
    connection: Mutex<Connection>,
}

impl DiagnosticStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DiagnosticStoreError> {
        let connection = Connection::open(path).map_err(DiagnosticStoreError::sqlite)?;
        Self::initialize(connection)
    }

    pub fn open_in_memory() -> Result<Self, DiagnosticStoreError> {
        let connection = Connection::open_in_memory().map_err(DiagnosticStoreError::sqlite)?;
        Self::initialize(connection)
    }

    fn initialize(connection: Connection) -> Result<Self, DiagnosticStoreError> {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS diagnostic_schema_info (
                     singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                     schema_version INTEGER NOT NULL
                 );
                 INSERT INTO diagnostic_schema_info(singleton, schema_version)
                     VALUES (1, 1)
                     ON CONFLICT(singleton) DO NOTHING;",
            )
            .map_err(DiagnosticStoreError::sqlite)?;
        let version = connection
            .query_row(
                "SELECT schema_version FROM diagnostic_schema_info WHERE singleton = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(DiagnosticStoreError::sqlite)?;
        if version != DIAGNOSTIC_SCHEMA_VERSION {
            return Err(DiagnosticStoreError::UnsupportedSchemaVersion(version));
        }
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS diagnostic_events (
                     position INTEGER PRIMARY KEY AUTOINCREMENT,
                     diagnostic_id TEXT NOT NULL,
                     event_json TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS diagnostic_events_by_id
                     ON diagnostic_events(diagnostic_id, position);",
            )
            .map_err(DiagnosticStoreError::sqlite)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn start(
        &self,
        new_diagnostic: NewOperationDiagnostic,
    ) -> Result<DiagnosticId, DiagnosticStoreError> {
        validate_start(&new_diagnostic)?;
        let trace_id = new_diagnostic
            .context
            .trace_id
            .clone()
            .ok_or(DiagnosticStoreError::ContextMissingTraceId)?;
        let parent_diagnostic_id = resolve_parent(&new_diagnostic)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        let records = load_records(&connection)?;
        validate_parent(&records, parent_diagnostic_id.as_ref(), &trace_id)?;

        let diagnostic_id = DiagnosticId::generate();
        let resource_refs = merged_resource_refs(&new_diagnostic);
        let record = OperationDiagnostic {
            diagnostic_id: diagnostic_id.clone(),
            trace_id,
            parent_diagnostic_id,
            operation_kind: new_diagnostic.operation_kind,
            stage: new_diagnostic.stage,
            status: DiagnosticStatus::Started,
            scenario_id: new_diagnostic.context.scenario_id,
            thread_id: new_diagnostic.context.thread_id,
            run_id: new_diagnostic.context.run_id,
            turn_id: new_diagnostic.context.turn_id,
            call_ref: new_diagnostic.context.call_ref,
            resource_refs,
            causation_command_id: new_diagnostic.context.command_id,
            ledger_event_refs: deduplicate(new_diagnostic.context.ledger_event_refs),
            started_at: new_diagnostic.started_at,
            ended_at: None,
            attempt: new_diagnostic.attempt,
            payload: new_diagnostic.payload,
            outcome: DiagnosticOutcome::default(),
            failure: None,
        };
        append_event(
            &connection,
            &diagnostic_id,
            &DiagnosticStreamEvent::Started(Box::new(record)),
        )?;
        Ok(diagnostic_id)
    }

    pub fn finish(
        &self,
        diagnostic_id: &DiagnosticId,
        terminal: TerminalDiagnostic,
    ) -> Result<(), DiagnosticStoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        let records = load_records(&connection)?;
        let record = records
            .get(diagnostic_id)
            .ok_or_else(|| DiagnosticStoreError::UnknownDiagnostic(diagnostic_id.clone()))?;
        validate_terminal(record, &terminal)?;
        if let Some(child) = records.values().find(|candidate| {
            candidate.parent_diagnostic_id.as_ref() == Some(diagnostic_id)
                && !candidate.status.is_terminal()
        }) {
            return Err(DiagnosticStoreError::ChildStillStarted(
                child.diagnostic_id.clone(),
            ));
        }
        append_event(
            &connection,
            diagnostic_id,
            &DiagnosticStreamEvent::Finished(Box::new(terminal)),
        )
    }

    pub fn tombstone_payload(
        &self,
        diagnostic_id: &DiagnosticId,
    ) -> Result<(), DiagnosticStoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        let records = load_records(&connection)?;
        let record = records
            .get(diagnostic_id)
            .ok_or_else(|| DiagnosticStoreError::UnknownDiagnostic(diagnostic_id.clone()))?;
        let payload = record
            .payload
            .as_ref()
            .ok_or_else(|| DiagnosticStoreError::PayloadMissing(diagnostic_id.clone()))?;
        if payload.tombstoned {
            return Err(DiagnosticStoreError::PayloadAlreadyTombstoned(
                diagnostic_id.clone(),
            ));
        }
        append_event(
            &connection,
            diagnostic_id,
            &DiagnosticStreamEvent::PayloadTombstoned {
                payload_hash: payload.payload_hash.clone(),
            },
        )
    }

    pub fn get(
        &self,
        diagnostic_id: &DiagnosticId,
    ) -> Result<Option<OperationDiagnostic>, DiagnosticStoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        Ok(load_records(&connection)?.remove(diagnostic_id))
    }

    pub fn query(
        &self,
        query: &DiagnosticQuery,
    ) -> Result<Vec<OperationDiagnostic>, DiagnosticStoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        let mut records = load_records(&connection)?
            .into_values()
            .filter(|record| matches_query(record, query))
            .collect::<Vec<_>>();
        sort_records(&mut records);
        Ok(records)
    }

    pub fn get_tree(
        &self,
        resource_ref: &str,
    ) -> Result<Vec<OperationDiagnostic>, DiagnosticStoreError> {
        if resource_ref.is_empty() {
            return Err(DiagnosticStoreError::EmptyResourceRef);
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| DiagnosticStoreError::LockPoisoned)?;
        let records = load_records(&connection)?;
        let mut included = records
            .values()
            .filter(|record| record_has_resource(record, resource_ref))
            .map(|record| record.diagnostic_id.clone())
            .collect::<BTreeSet<_>>();

        loop {
            let before = included.len();
            for record in records.values() {
                let parent_connected = record.parent_diagnostic_id.as_ref().is_some_and(|parent| {
                    included.contains(parent) || included.contains(&record.diagnostic_id)
                });
                let cause_connected = record
                    .failure
                    .as_ref()
                    .and_then(|failure| failure.cause_diagnostic_id.as_ref())
                    .is_some_and(|cause| {
                        included.contains(cause) || included.contains(&record.diagnostic_id)
                    });
                if parent_connected || cause_connected {
                    included.insert(record.diagnostic_id.clone());
                    if let Some(parent) = &record.parent_diagnostic_id {
                        included.insert(parent.clone());
                    }
                    if let Some(cause) = record
                        .failure
                        .as_ref()
                        .and_then(|failure| failure.cause_diagnostic_id.as_ref())
                    {
                        included.insert(cause.clone());
                    }
                }
            }
            if included.len() == before {
                break;
            }
        }

        let mut tree = records
            .into_values()
            .filter(|record| included.contains(&record.diagnostic_id))
            .collect::<Vec<_>>();
        sort_records(&mut tree);
        Ok(tree)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
enum DiagnosticStreamEvent {
    Started(Box<OperationDiagnostic>),
    Finished(Box<TerminalDiagnostic>),
    PayloadTombstoned {
        payload_hash: arcwise_contracts::Sha256Digest,
    },
}

fn validate_start(new_diagnostic: &NewOperationDiagnostic) -> Result<(), DiagnosticStoreError> {
    if new_diagnostic.attempt == 0 {
        return Err(DiagnosticStoreError::AttemptMustBePositive);
    }
    if new_diagnostic
        .resource_refs
        .iter()
        .chain(new_diagnostic.context.resource_refs.iter())
        .any(String::is_empty)
    {
        return Err(DiagnosticStoreError::EmptyResourceRef);
    }
    if let Some(payload) = &new_diagnostic.payload
        && (payload.tombstoned || payload.payload_ref.is_none())
    {
        return Err(DiagnosticStoreError::InvalidInitialPayload);
    }
    Ok(())
}

fn resolve_parent(
    new_diagnostic: &NewOperationDiagnostic,
) -> Result<Option<DiagnosticId>, DiagnosticStoreError> {
    match (
        &new_diagnostic.parent_diagnostic_id,
        &new_diagnostic.context.parent_diagnostic_id,
    ) {
        (Some(explicit), Some(context)) if explicit != context => {
            Err(DiagnosticStoreError::ContextParentConflict)
        }
        (Some(explicit), _) => Ok(Some(explicit.clone())),
        (None, context) => Ok(context.clone()),
    }
}

fn validate_parent(
    records: &BTreeMap<DiagnosticId, OperationDiagnostic>,
    parent_diagnostic_id: Option<&DiagnosticId>,
    trace_id: &TraceId,
) -> Result<(), DiagnosticStoreError> {
    let Some(parent_diagnostic_id) = parent_diagnostic_id else {
        return Ok(());
    };
    let parent = records
        .get(parent_diagnostic_id)
        .ok_or_else(|| DiagnosticStoreError::UnknownParent(parent_diagnostic_id.clone()))?;
    if parent.status.is_terminal() {
        return Err(DiagnosticStoreError::ParentAlreadyTerminal(
            parent_diagnostic_id.clone(),
        ));
    }
    if &parent.trace_id != trace_id {
        return Err(DiagnosticStoreError::ParentTraceMismatch(
            parent_diagnostic_id.clone(),
        ));
    }
    Ok(())
}

fn validate_terminal(
    record: &OperationDiagnostic,
    terminal: &TerminalDiagnostic,
) -> Result<(), DiagnosticStoreError> {
    if record.status.is_terminal() {
        return Err(DiagnosticStoreError::DiagnosticAlreadyTerminal(
            record.diagnostic_id.clone(),
        ));
    }
    if !terminal.status.is_terminal() {
        return Err(DiagnosticStoreError::TerminalStatusRequired);
    }
    if terminal.ended_at < record.started_at {
        return Err(DiagnosticStoreError::TerminalBeforeStart);
    }
    match (terminal.status, &terminal.failure) {
        (DiagnosticStatus::Failed, None) => Err(DiagnosticStoreError::FailureRequired),
        (DiagnosticStatus::Succeeded, Some(_)) => Err(DiagnosticStoreError::FailureOnSuccess),
        (_, Some(failure)) if failure.safe_summary.trim().is_empty() => {
            Err(DiagnosticStoreError::EmptySafeSummary)
        }
        _ => Ok(()),
    }
}

fn merged_resource_refs(new_diagnostic: &NewOperationDiagnostic) -> Vec<String> {
    let refs = if new_diagnostic.resource_refs.is_empty() {
        &new_diagnostic.context.resource_refs
    } else {
        &new_diagnostic.resource_refs
    };
    refs.iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn deduplicate<T: Ord>(values: Vec<T>) -> Vec<T> {
    values
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn append_event(
    connection: &Connection,
    diagnostic_id: &DiagnosticId,
    event: &DiagnosticStreamEvent,
) -> Result<(), DiagnosticStoreError> {
    let event_json = serde_json::to_string(event).map_err(DiagnosticStoreError::serialization)?;
    connection
        .execute(
            "INSERT INTO diagnostic_events(diagnostic_id, event_json) VALUES (?1, ?2)",
            params![diagnostic_id.as_str(), event_json],
        )
        .map_err(DiagnosticStoreError::sqlite)?;
    Ok(())
}

fn load_records(
    connection: &Connection,
) -> Result<BTreeMap<DiagnosticId, OperationDiagnostic>, DiagnosticStoreError> {
    let mut statement = connection
        .prepare("SELECT diagnostic_id, event_json FROM diagnostic_events ORDER BY position")
        .map_err(DiagnosticStoreError::sqlite)?;
    let mut rows = statement.query([]).map_err(DiagnosticStoreError::sqlite)?;
    let mut records = BTreeMap::new();
    while let Some(row) = rows.next().map_err(DiagnosticStoreError::sqlite)? {
        let persisted_id = row
            .get::<_, String>(0)
            .map_err(DiagnosticStoreError::sqlite)?;
        let event_json = row
            .get::<_, String>(1)
            .map_err(DiagnosticStoreError::sqlite)?;
        let event: DiagnosticStreamEvent = serde_json::from_str(&event_json)
            .map_err(DiagnosticStoreError::invalid_persisted_serialization)?;
        fold_event(&mut records, &persisted_id, event)?;
    }
    Ok(records)
}

fn fold_event(
    records: &mut BTreeMap<DiagnosticId, OperationDiagnostic>,
    persisted_id: &str,
    event: DiagnosticStreamEvent,
) -> Result<(), DiagnosticStoreError> {
    match event {
        DiagnosticStreamEvent::Started(record) => {
            let record = *record;
            if record.diagnostic_id.as_str() != persisted_id {
                return Err(DiagnosticStoreError::PersistedIdentifierMismatch);
            }
            if records
                .insert(record.diagnostic_id.clone(), record)
                .is_some()
            {
                return Err(DiagnosticStoreError::DuplicateStart);
            }
        }
        DiagnosticStreamEvent::Finished(terminal) => {
            let terminal = *terminal;
            let record = record_by_persisted_id(records, persisted_id)?;
            validate_terminal(record, &terminal)?;
            record.status = terminal.status;
            record.ended_at = Some(terminal.ended_at);
            record.ledger_event_refs.extend(terminal.ledger_event_refs);
            record.ledger_event_refs.sort();
            record.ledger_event_refs.dedup();
            record.outcome = terminal.outcome;
            record.failure = terminal.failure;
        }
        DiagnosticStreamEvent::PayloadTombstoned { payload_hash } => {
            let record = record_by_persisted_id(records, persisted_id)?;
            let payload = record.payload.as_mut().ok_or_else(|| {
                DiagnosticStoreError::PayloadMissing(record.diagnostic_id.clone())
            })?;
            if payload.tombstoned {
                return Err(DiagnosticStoreError::PayloadAlreadyTombstoned(
                    record.diagnostic_id.clone(),
                ));
            }
            if payload.payload_hash != payload_hash {
                return Err(DiagnosticStoreError::PayloadHashMismatch(
                    record.diagnostic_id.clone(),
                ));
            }
            payload.payload_ref = None;
            payload.tombstoned = true;
        }
    }
    Ok(())
}

fn record_by_persisted_id<'a>(
    records: &'a mut BTreeMap<DiagnosticId, OperationDiagnostic>,
    persisted_id: &str,
) -> Result<&'a mut OperationDiagnostic, DiagnosticStoreError> {
    records
        .iter_mut()
        .find_map(|(id, record)| (id.as_str() == persisted_id).then_some(record))
        .ok_or_else(|| DiagnosticStoreError::TerminalWithoutStart(persisted_id.to_owned()))
}

fn matches_query(record: &OperationDiagnostic, query: &DiagnosticQuery) -> bool {
    query
        .diagnostic_id
        .as_ref()
        .is_none_or(|value| value == &record.diagnostic_id)
        && query
            .trace_id
            .as_ref()
            .is_none_or(|value| value == &record.trace_id)
        && query
            .thread_id
            .as_ref()
            .is_none_or(|value| Some(value) == record.thread_id.as_ref())
        && query
            .run_id
            .as_ref()
            .is_none_or(|value| Some(value) == record.run_id.as_ref())
        && query
            .turn_id
            .as_ref()
            .is_none_or(|value| Some(value) == record.turn_id.as_ref())
        && query
            .call_ref
            .as_ref()
            .is_none_or(|value| Some(value) == record.call_ref.as_ref())
        && query
            .resource_ref
            .as_deref()
            .is_none_or(|value| record_has_resource(record, value))
        && query
            .operation_kind
            .is_none_or(|value| value == record.operation_kind)
        && query.stage.is_none_or(|value| value == record.stage)
        && query.status.is_none_or(|value| value == record.status)
        && query.error_code.as_ref().is_none_or(|value| {
            record
                .failure
                .as_ref()
                .is_some_and(|failure| &failure.error_code == value)
        })
        && query.cause_diagnostic_id.as_ref().is_none_or(|value| {
            record
                .failure
                .as_ref()
                .and_then(|failure| failure.cause_diagnostic_id.as_ref())
                == Some(value)
        })
        && query
            .started_at_or_after
            .is_none_or(|value| record.started_at >= value)
        && query
            .started_before
            .is_none_or(|value| record.started_at < value)
}

fn record_has_resource(record: &OperationDiagnostic, resource_ref: &str) -> bool {
    record
        .resource_refs
        .iter()
        .any(|value| value == resource_ref)
}

fn sort_records(records: &mut [OperationDiagnostic]) {
    records.sort_by(|left, right| {
        left.started_at
            .cmp(&right.started_at)
            .then_with(|| left.diagnostic_id.cmp(&right.diagnostic_id))
    });
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DiagnosticStoreError {
    #[error("diagnostic SQLite operation failed: {0}")]
    Sqlite(String),
    #[error("diagnostic serialization failed: {0}")]
    Serialization(String),
    #[error("persisted diagnostic stream is invalid: {0}")]
    InvalidPersistedData(String),
    #[error("diagnostic store lock is poisoned")]
    LockPoisoned,
    #[error("diagnostic schema version {0} is not supported")]
    UnsupportedSchemaVersion(i64),
    #[error("DiagnosticContext must contain trace_id")]
    ContextMissingTraceId,
    #[error("explicit and contextual parent diagnostic IDs conflict")]
    ContextParentConflict,
    #[error("diagnostic attempt must be greater than zero")]
    AttemptMustBePositive,
    #[error("diagnostic resource reference must not be empty")]
    EmptyResourceRef,
    #[error("initial diagnostic payload must contain a ref and cannot be tombstoned")]
    InvalidInitialPayload,
    #[error("parent diagnostic {0} does not exist")]
    UnknownParent(DiagnosticId),
    #[error("parent diagnostic {0} is already terminal")]
    ParentAlreadyTerminal(DiagnosticId),
    #[error("parent diagnostic {0} belongs to another trace")]
    ParentTraceMismatch(DiagnosticId),
    #[error("diagnostic {0} does not exist")]
    UnknownDiagnostic(DiagnosticId),
    #[error("diagnostic {0} already has a terminal state")]
    DiagnosticAlreadyTerminal(DiagnosticId),
    #[error("finish requires succeeded, failed, cancelled, or abandoned status")]
    TerminalStatusRequired,
    #[error("diagnostic terminal timestamp precedes its start")]
    TerminalBeforeStart,
    #[error("failed diagnostic requires a typed failure")]
    FailureRequired,
    #[error("successful diagnostic cannot contain a failure")]
    FailureOnSuccess,
    #[error("diagnostic failure safe summary must not be empty")]
    EmptySafeSummary,
    #[error("child diagnostic {0} is still started")]
    ChildStillStarted(DiagnosticId),
    #[error("diagnostic {0} has no retained payload")]
    PayloadMissing(DiagnosticId),
    #[error("diagnostic {0} payload is already tombstoned")]
    PayloadAlreadyTombstoned(DiagnosticId),
    #[error("diagnostic {0} payload tombstone hash does not match")]
    PayloadHashMismatch(DiagnosticId),
    #[error("persisted diagnostic event ID does not match its record")]
    PersistedIdentifierMismatch,
    #[error("persisted diagnostic stream contains a duplicate start")]
    DuplicateStart,
    #[error("persisted terminal event for {0} has no start")]
    TerminalWithoutStart(String),
}

impl DiagnosticStoreError {
    fn sqlite(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }

    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }

    fn invalid_persisted_serialization(error: serde_json::Error) -> Self {
        Self::InvalidPersistedData(error.to_string())
    }
}
