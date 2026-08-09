PRAGMA foreign_keys = ON;
CREATE TABLE schema_info (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    schema_version INTEGER NOT NULL
);
INSERT INTO schema_info(singleton, schema_version) VALUES (1, 1);
CREATE TABLE commands (
    command_id TEXT PRIMARY KEY,
    idempotency_key TEXT NOT NULL,
    method TEXT NOT NULL,
    principal TEXT NOT NULL,
    command_hash TEXT NOT NULL,
    result_json TEXT NOT NULL,
    UNIQUE(principal, method, idempotency_key)
);
CREATE TABLE events (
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
CREATE INDEX events_scope_position ON events(scope_key, commit_position);
CREATE TABLE payloads (
    payload_ref TEXT PRIMARY KEY,
    descriptor_json TEXT NOT NULL
);
CREATE TABLE projection_snapshot (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    projection_version INTEGER NOT NULL,
    as_of_commit_position INTEGER,
    state_hash TEXT NOT NULL,
    snapshot_json TEXT NOT NULL
);
