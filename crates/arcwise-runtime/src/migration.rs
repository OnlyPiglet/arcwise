use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use arcwise_contracts::{EventEnvelope, Sha256Digest};
use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use rand_core::{OsRng, RngCore};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::{
    PROJECTION_VERSION, ProjectionSnapshot, StoreOwnerLock, build_projection,
    ledger::{SCHEMA_VERSION, decode_event_row, to_i64, verify_replay},
};

const SOURCE_SCHEMA_VERSION: u64 = 1;
const BACKUP_FORMAT_VERSION: u64 = 1;
const BACKUP_MAGIC: &[u8] = b"ARCWISE-MIGRATION-BACKUP-V1\0";

pub struct MigrationRequest<'a> {
    pub database_path: &'a Path,
    pub blob_root: &'a Path,
    pub backup_path: &'a Path,
    pub cipher: &'a XChaChaMigrationBackupCipher,
    pub boundary: &'a dyn MigrationBoundary,
    pub owner: &'a StoreOwnerLock,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationReport {
    pub from_schema_version: u64,
    pub to_schema_version: u64,
    pub backup_digest: Sha256Digest,
    pub projection_state_hash: Sha256Digest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationStage {
    BeforeBackup,
    AfterBackup,
    BeforeSchema,
    AfterSchema,
    BeforeRebuild,
    AfterRebuild,
    BeforeIntegrity,
    AfterIntegrity,
    BeforeVersionSwitch,
    AfterVersionSwitch,
}

impl MigrationStage {
    pub const ALL: [Self; 10] = [
        Self::BeforeBackup,
        Self::AfterBackup,
        Self::BeforeSchema,
        Self::AfterSchema,
        Self::BeforeRebuild,
        Self::AfterRebuild,
        Self::BeforeIntegrity,
        Self::AfterIntegrity,
        Self::BeforeVersionSwitch,
        Self::AfterVersionSwitch,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationFault {
    pub stable_code: String,
    pub safe_summary: String,
}

pub trait MigrationBoundary: std::fmt::Debug + Send + Sync {
    fn checkpoint(&self, stage: MigrationStage) -> Result<(), MigrationFault>;
}

pub struct XChaChaMigrationBackupCipher {
    key: Zeroizing<[u8; 32]>,
}

impl XChaChaMigrationBackupCipher {
    #[must_use]
    pub fn new(key: [u8; 32]) -> Self {
        Self {
            key: Zeroizing::new(key),
        }
    }

    fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>, MigrationError> {
        let mut nonce = [0_u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&*self.key));
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: BACKUP_MAGIC,
                },
            )
            .map_err(|_| MigrationError::BackupEncryptionFailed)?;
        let mut backup = Vec::with_capacity(BACKUP_MAGIC.len() + nonce.len() + ciphertext.len());
        backup.extend_from_slice(BACKUP_MAGIC);
        backup.extend_from_slice(&nonce);
        backup.extend_from_slice(&ciphertext);
        Ok(backup)
    }

    fn decrypt(&self, backup: &[u8]) -> Result<Zeroizing<Vec<u8>>, MigrationError> {
        let header_length = BACKUP_MAGIC.len() + 24;
        if backup.len() <= header_length || !backup.starts_with(BACKUP_MAGIC) {
            return Err(MigrationError::BackupFormatInvalid);
        }
        let nonce = &backup[BACKUP_MAGIC.len()..header_length];
        let ciphertext = &backup[header_length..];
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&*self.key));
        let plaintext = cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: BACKUP_MAGIC,
                },
            )
            .map_err(|_| MigrationError::BackupDecryptionFailed)?;
        Ok(Zeroizing::new(plaintext))
    }
}

impl std::fmt::Debug for XChaChaMigrationBackupCipher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("XChaChaMigrationBackupCipher")
            .field("key", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationBackupManifest {
    pub source_schema_version: u64,
    pub database_digest: Sha256Digest,
    pub database_byte_length: u64,
    pub blobs: Vec<MigrationBackupBlobManifest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationBackupBlobManifest {
    pub file_name: String,
    pub ciphertext_digest: Sha256Digest,
    pub byte_length: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationBackupArchive {
    format_version: u64,
    source_schema_version: u64,
    database_bytes: Vec<u8>,
    database_digest: Sha256Digest,
    blobs: Vec<MigrationBackupBlob>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationBackupBlob {
    file_name: String,
    ciphertext: Vec<u8>,
    ciphertext_digest: Sha256Digest,
}

pub fn migrate_store(request: MigrationRequest<'_>) -> Result<MigrationReport, MigrationError> {
    let _owner_generation = &request.owner.metadata().generation;
    let mut connection = Connection::open(request.database_path).map_err(MigrationError::sqlite)?;
    connection
        .execute_batch("PRAGMA foreign_keys = ON; PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(MigrationError::sqlite)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Exclusive)
        .map_err(MigrationError::sqlite)?;
    let source_version = schema_version(&transaction)?;
    if source_version != SOURCE_SCHEMA_VERSION {
        return Err(MigrationError::UnsupportedSourceSchemaVersion(
            source_version,
        ));
    }

    checkpoint(request.boundary, MigrationStage::BeforeBackup)?;
    let backup_digest = create_encrypted_backup(
        request.database_path,
        request.blob_root,
        request.backup_path,
        request.cipher,
    )?;
    checkpoint(request.boundary, MigrationStage::AfterBackup)?;

    checkpoint(request.boundary, MigrationStage::BeforeSchema)?;
    transaction
        .execute_batch(
            "CREATE TABLE migration_history (
                 migration_id INTEGER PRIMARY KEY AUTOINCREMENT,
                 from_schema_version INTEGER NOT NULL,
                 to_schema_version INTEGER NOT NULL,
                 backup_digest TEXT NOT NULL,
                 projection_state_hash TEXT NOT NULL,
                 migrated_at_unix_millis INTEGER NOT NULL
             );",
        )
        .map_err(MigrationError::sqlite)?;
    checkpoint(request.boundary, MigrationStage::AfterSchema)?;

    checkpoint(request.boundary, MigrationStage::BeforeRebuild)?;
    let events = read_all_events(&transaction)?;
    let projection = build_projection(&events).map_err(MigrationError::projection)?;
    write_projection(&transaction, &projection)?;
    checkpoint(request.boundary, MigrationStage::AfterRebuild)?;

    checkpoint(request.boundary, MigrationStage::BeforeIntegrity)?;
    projection
        .validate_hash()
        .map_err(MigrationError::projection)?;
    let integrity: String = transaction
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(MigrationError::sqlite)?;
    if integrity != "ok" {
        return Err(MigrationError::IntegrityCheckFailed);
    }
    checkpoint(request.boundary, MigrationStage::AfterIntegrity)?;

    checkpoint(request.boundary, MigrationStage::BeforeVersionSwitch)?;
    transaction
        .execute(
            "UPDATE schema_info SET schema_version = ?1 WHERE singleton = 1",
            [to_i64(SCHEMA_VERSION).map_err(MigrationError::ledger)?],
        )
        .map_err(MigrationError::sqlite)?;
    let migrated_at = current_unix_millis()?;
    transaction
        .execute(
            "INSERT INTO migration_history(
                from_schema_version, to_schema_version, backup_digest,
                projection_state_hash, migrated_at_unix_millis
             ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                to_i64(source_version).map_err(MigrationError::ledger)?,
                to_i64(SCHEMA_VERSION).map_err(MigrationError::ledger)?,
                backup_digest.as_str(),
                projection.state_hash.as_str(),
                migrated_at,
            ],
        )
        .map_err(MigrationError::sqlite)?;
    checkpoint(request.boundary, MigrationStage::AfterVersionSwitch)?;
    transaction.commit().map_err(MigrationError::sqlite)?;

    Ok(MigrationReport {
        from_schema_version: source_version,
        to_schema_version: SCHEMA_VERSION,
        backup_digest,
        projection_state_hash: projection.state_hash,
    })
}

pub fn verify_migration_backup(
    path: impl AsRef<Path>,
    cipher: &XChaChaMigrationBackupCipher,
) -> Result<MigrationBackupManifest, MigrationError> {
    let encrypted = fs::read(path).map_err(MigrationError::io)?;
    let plaintext = cipher.decrypt(&encrypted)?;
    let archive: MigrationBackupArchive =
        serde_json::from_slice(&plaintext).map_err(|_| MigrationError::BackupFormatInvalid)?;
    validate_archive(&archive)?;
    Ok(MigrationBackupManifest {
        source_schema_version: archive.source_schema_version,
        database_digest: archive.database_digest,
        database_byte_length: archive
            .database_bytes
            .len()
            .try_into()
            .map_err(|_| MigrationError::SizeOverflow)?,
        blobs: archive
            .blobs
            .into_iter()
            .map(|blob| {
                Ok(MigrationBackupBlobManifest {
                    file_name: blob.file_name,
                    ciphertext_digest: blob.ciphertext_digest,
                    byte_length: blob
                        .ciphertext
                        .len()
                        .try_into()
                        .map_err(|_| MigrationError::SizeOverflow)?,
                })
            })
            .collect::<Result<Vec<_>, MigrationError>>()?,
    })
}

fn create_encrypted_backup(
    database_path: &Path,
    blob_root: &Path,
    backup_path: &Path,
    cipher: &XChaChaMigrationBackupCipher,
) -> Result<Sha256Digest, MigrationError> {
    let database_bytes = fs::read(database_path).map_err(MigrationError::io)?;
    let database_digest = Sha256Digest::hash_bytes(&database_bytes);
    let blobs = read_blobs(blob_root)?;
    let archive = MigrationBackupArchive {
        format_version: BACKUP_FORMAT_VERSION,
        source_schema_version: SOURCE_SCHEMA_VERSION,
        database_bytes,
        database_digest,
        blobs,
    };
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&archive).map_err(|_| MigrationError::BackupSerializationFailed)?,
    );
    let encrypted = cipher.encrypt(&plaintext)?;
    let digest = Sha256Digest::hash_bytes(&encrypted);
    write_atomic(backup_path, &encrypted)?;
    Ok(digest)
}

fn read_blobs(root: &Path) -> Result<Vec<MigrationBackupBlob>, MigrationError> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut paths = fs::read_dir(root)
        .map_err(MigrationError::io)?
        .map(|entry| entry.map(|entry| entry.path()).map_err(MigrationError::io))
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    let mut blobs = Vec::with_capacity(paths.len());
    for path in paths {
        let metadata = fs::symlink_metadata(&path).map_err(MigrationError::io)?;
        if !metadata.file_type().is_file() {
            return Err(MigrationError::InvalidBlobEntry);
        }
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(MigrationError::InvalidBlobEntry)?
            .to_owned();
        validate_blob_file_name(&file_name)?;
        let ciphertext = fs::read(&path).map_err(MigrationError::io)?;
        let ciphertext_digest = Sha256Digest::hash_bytes(&ciphertext);
        blobs.push(MigrationBackupBlob {
            file_name,
            ciphertext,
            ciphertext_digest,
        });
    }
    Ok(blobs)
}

fn validate_blob_file_name(file_name: &str) -> Result<(), MigrationError> {
    let Some(digest) = file_name.strip_suffix(".blob") else {
        return Err(MigrationError::InvalidBlobEntry);
    };
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(MigrationError::InvalidBlobEntry);
    }
    Ok(())
}

fn validate_archive(archive: &MigrationBackupArchive) -> Result<(), MigrationError> {
    if archive.format_version != BACKUP_FORMAT_VERSION
        || archive.source_schema_version != SOURCE_SCHEMA_VERSION
        || Sha256Digest::hash_bytes(&archive.database_bytes) != archive.database_digest
    {
        return Err(MigrationError::BackupFormatInvalid);
    }
    for blob in &archive.blobs {
        validate_blob_file_name(&blob.file_name)?;
        if Sha256Digest::hash_bytes(&blob.ciphertext) != blob.ciphertext_digest {
            return Err(MigrationError::BackupFormatInvalid);
        }
    }
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), MigrationError> {
    let parent = path.parent().ok_or(MigrationError::InvalidBackupPath)?;
    fs::create_dir_all(parent).map_err(MigrationError::io)?;
    let temporary_path = temporary_path(path);
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary_path).map_err(MigrationError::io)?;
    file.write_all(bytes).map_err(MigrationError::io)?;
    file.sync_all().map_err(MigrationError::io)?;
    fs::rename(&temporary_path, path).map_err(MigrationError::io)?;
    let directory = fs::File::open(parent).map_err(MigrationError::io)?;
    directory.sync_all().map_err(MigrationError::io)
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut nonce = [0_u8; 8];
    OsRng.fill_bytes(&mut nonce);
    let suffix = nonce
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    path.with_extension(format!("tmp-{suffix}"))
}

fn schema_version(connection: &Connection) -> Result<u64, MigrationError> {
    let value: i64 = connection
        .query_row(
            "SELECT schema_version FROM schema_info WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .map_err(MigrationError::sqlite)?;
    value
        .try_into()
        .map_err(|_| MigrationError::InvalidSchemaVersion(value))
}

fn read_all_events(connection: &Connection) -> Result<Vec<EventEnvelope>, MigrationError> {
    let mut statement = connection
        .prepare(
            "SELECT commit_position, event_id, scope_json, scope_sequence, run_id, turn_id,
                    causation_command_id, payload_refs_json, event_json, occurred_at,
                    previous_hash, event_hash
               FROM events
              ORDER BY commit_position ASC",
        )
        .map_err(MigrationError::sqlite)?;
    let mut rows = statement.query([]).map_err(MigrationError::sqlite)?;
    let mut events = Vec::new();
    while let Some(row) = rows.next().map_err(MigrationError::sqlite)? {
        events.push(decode_event_row(row).map_err(MigrationError::ledger)?);
    }
    verify_replay(&events).map_err(MigrationError::ledger)?;
    Ok(events)
}

fn write_projection(
    connection: &Connection,
    projection: &ProjectionSnapshot,
) -> Result<(), MigrationError> {
    let snapshot_json = serde_json::to_string(projection)
        .map_err(|_| MigrationError::ProjectionSerializationFailed)?;
    let as_of = projection
        .as_of_commit_position
        .map(|position| to_i64(position.get()).map_err(MigrationError::ledger))
        .transpose()?;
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
                to_i64(PROJECTION_VERSION).map_err(MigrationError::ledger)?,
                as_of,
                projection.state_hash.as_str(),
                snapshot_json,
            ],
        )
        .map_err(MigrationError::sqlite)?;
    Ok(())
}

fn checkpoint(
    boundary: &dyn MigrationBoundary,
    stage: MigrationStage,
) -> Result<(), MigrationError> {
    boundary
        .checkpoint(stage)
        .map_err(|fault| MigrationError::FaultInjected {
            stage,
            stable_code: fault.stable_code,
            safe_summary: fault.safe_summary,
        })
}

fn current_unix_millis() -> Result<i64, MigrationError> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| MigrationError::ClockBeforeEpoch)?
        .as_millis();
    millis.try_into().map_err(|_| MigrationError::SizeOverflow)
}

#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("migration I/O failed: {0}")]
    Io(String),
    #[error("migration SQLite operation failed: {0}")]
    Sqlite(String),
    #[error("migration from schema version {0} is unsupported")]
    UnsupportedSourceSchemaVersion(u64),
    #[error("persisted schema version {0} is invalid")]
    InvalidSchemaVersion(i64),
    #[error("migration backup encryption failed")]
    BackupEncryptionFailed,
    #[error("migration backup decryption failed")]
    BackupDecryptionFailed,
    #[error("migration backup format is invalid")]
    BackupFormatInvalid,
    #[error("migration backup serialization failed")]
    BackupSerializationFailed,
    #[error("migration projection serialization failed")]
    ProjectionSerializationFailed,
    #[error("migration backup path is invalid")]
    InvalidBackupPath,
    #[error("migration blob entry is invalid")]
    InvalidBlobEntry,
    #[error("migration integrity check failed")]
    IntegrityCheckFailed,
    #[error("migration value exceeds the supported range")]
    SizeOverflow,
    #[error("system clock is before the Unix epoch")]
    ClockBeforeEpoch,
    #[error("migration ledger validation failed: {0}")]
    Ledger(String),
    #[error("migration projection validation failed: {0}")]
    Projection(String),
    #[error("migration checkpoint {stage:?} rejected with {stable_code}: {safe_summary}")]
    FaultInjected {
        stage: MigrationStage,
        stable_code: String,
        safe_summary: String,
    },
}

impl MigrationError {
    fn io(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }

    fn sqlite(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }

    fn ledger(error: crate::LedgerError) -> Self {
        Self::Ledger(error.to_string())
    }

    fn projection(error: crate::ProjectionError) -> Self {
        Self::Projection(error.to_string())
    }
}
