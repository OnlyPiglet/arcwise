use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use arcwise_contracts::ResourceRef;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreOwnerMetadata {
    pub process_id: u32,
    pub started_at_unix_millis: u64,
    pub generation: String,
    pub endpoint: Option<String>,
}

pub struct StoreOwnerLock {
    _file: File,
    metadata: StoreOwnerMetadata,
}

impl StoreOwnerLock {
    pub fn acquire(path: impl AsRef<Path>) -> Result<Self, StoreOwnerError> {
        let path = path.as_ref();
        let parent = path.parent().ok_or(StoreOwnerError::InvalidPath)?;
        fs::create_dir_all(parent).map_err(StoreOwnerError::io)?;
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(StoreOwnerError::io)?;
        if let Err(error) = file.try_lock_exclusive() {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                return Err(StoreOwnerError::Busy {
                    owner: read_owner_metadata(path),
                });
            }
            return Err(StoreOwnerError::io(error));
        }

        let started_at_unix_millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| StoreOwnerError::ClockBeforeEpoch)?
            .as_millis()
            .try_into()
            .map_err(|_| StoreOwnerError::TimestampOverflow)?;
        let metadata = StoreOwnerMetadata {
            process_id: std::process::id(),
            started_at_unix_millis,
            generation: ResourceRef::generate().to_string(),
            endpoint: None,
        };
        let bytes = serde_json::to_vec(&metadata).map_err(StoreOwnerError::serialization)?;
        file.set_len(0).map_err(StoreOwnerError::io)?;
        file.write_all(&bytes).map_err(StoreOwnerError::io)?;
        file.sync_all().map_err(StoreOwnerError::io)?;
        Ok(Self {
            _file: file,
            metadata,
        })
    }

    #[must_use]
    pub const fn metadata(&self) -> &StoreOwnerMetadata {
        &self.metadata
    }
}

impl fmt::Debug for StoreOwnerLock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoreOwnerLock")
            .field("file", &"<locked>")
            .field("metadata", &self.metadata)
            .finish()
    }
}

fn read_owner_metadata(path: &Path) -> Option<StoreOwnerMetadata> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum StoreOwnerError {
    #[error("canonical store already has an active owner")]
    Busy { owner: Option<StoreOwnerMetadata> },
    #[error("store owner lock I/O failed: {0}")]
    Io(String),
    #[error("store owner lock metadata serialization failed: {0}")]
    Serialization(String),
    #[error("store owner lock path is invalid")]
    InvalidPath,
    #[error("system clock is before the Unix epoch")]
    ClockBeforeEpoch,
    #[error("store owner timestamp exceeds the supported range")]
    TimestampOverflow,
}

impl StoreOwnerError {
    fn io(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }

    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}
