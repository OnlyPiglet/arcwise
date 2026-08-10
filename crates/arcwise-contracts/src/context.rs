use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    ActorRef, CommitPosition, EventId, LineageNodeId, PayloadRef, SchemaRef, SessionId,
    Sha256Digest, SourceRevisionRef, ThreadContextProposalId, ThreadId, Timestamp,
};

const MAX_CONTEXT_KEY_PART_BYTES: usize = 128;

#[derive(
    Clone, Debug, Deserialize, Hash, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextKey {
    pub namespace: String,
    pub key: String,
}

impl ThreadContextKey {
    pub fn new(
        namespace: impl Into<String>,
        key: impl Into<String>,
    ) -> Result<Self, ThreadContextKeyError> {
        let value = Self {
            namespace: namespace.into(),
            key: key.into(),
        };
        validate_key_part(&value.namespace)?;
        validate_key_part(&value.key)?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<(), ThreadContextKeyError> {
        validate_key_part(&self.namespace)?;
        validate_key_part(&self.key)
    }
}

fn validate_key_part(value: &str) -> Result<(), ThreadContextKeyError> {
    if value.is_empty() {
        return Err(ThreadContextKeyError::Empty);
    }
    if value.len() > MAX_CONTEXT_KEY_PART_BYTES {
        return Err(ThreadContextKeyError::TooLong);
    }
    if value
        .bytes()
        .any(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')))
    {
        return Err(ThreadContextKeyError::InvalidCharacter);
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextKeyError {
    #[error("Thread Context namespace and key must not be empty")]
    Empty,
    #[error("Thread Context namespace and key must be at most 128 bytes")]
    TooLong,
    #[error("Thread Context namespace and key use only ASCII letters, digits, '.', '_' and '-'")]
    InvalidCharacter,
}

#[derive(
    Clone, Debug, Deserialize, Hash, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextRevisionRef {
    pub thread_id: ThreadId,
    pub namespace: String,
    pub key: String,
    pub revision: u64,
}

impl ThreadContextRevisionRef {
    #[must_use]
    pub fn logical_key(&self) -> ThreadContextKey {
        ThreadContextKey {
            namespace: self.namespace.clone(),
            key: self.key.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextModelUse {
    Allowed,
    UserExcluded,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextCapability {
    Read,
    Write,
    Delete,
    Extract,
    ModelUse,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextNamespaceGrant {
    pub session_id: SessionId,
    pub actor: ActorRef,
    pub namespace: String,
    pub capabilities: Vec<ThreadContextCapability>,
}

impl ThreadContextNamespaceGrant {
    pub fn validate(&self) -> Result<(), ThreadContextKeyError> {
        validate_key_part(&self.namespace)
    }

    #[must_use]
    pub fn allows(&self, capability: ThreadContextCapability) -> bool {
        self.capabilities.contains(&capability)
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ThreadContextValue {
    Inline(serde_json::Value),
    SecureReference { secure_ref: String },
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextValueKind {
    Inline,
    SecureReference,
}

impl ThreadContextValue {
    #[must_use]
    pub const fn kind(&self) -> ThreadContextValueKind {
        match self {
            Self::Inline(_) => ThreadContextValueKind::Inline,
            Self::SecureReference { .. } => ThreadContextValueKind::SecureReference,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextEntry {
    pub session_id: SessionId,
    pub revision_ref: ThreadContextRevisionRef,
    pub previous_revision_ref: Option<ThreadContextRevisionRef>,
    pub schema_ref: SchemaRef,
    pub value_kind: ThreadContextValueKind,
    pub value_payload_ref: Option<PayloadRef>,
    pub value_hash: Sha256Digest,
    #[serde(default)]
    pub evidence_refs: Vec<SourceRevisionRef>,
    pub written_by: ActorRef,
    pub write_event_id: EventId,
    pub created_at: Timestamp,
    pub tombstone: bool,
    pub model_use: ThreadContextModelUse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<ThreadContextProposalId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_node_id: Option<LineageNodeId>,
}

impl ThreadContextEntry {
    #[must_use]
    pub fn logical_key(&self) -> ThreadContextKey {
        self.revision_ref.logical_key()
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedThreadContextEntry {
    pub entry: ThreadContextEntry,
    pub value: Option<ThreadContextValue>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextSnapshotRef {
    pub thread_id: ThreadId,
    pub snapshot_revision: u64,
    pub as_of_commit_position: Option<CommitPosition>,
    pub snapshot_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextSnapshot {
    pub thread_id: ThreadId,
    pub snapshot_revision: u64,
    pub entries: Vec<ThreadContextEntry>,
    pub as_of_commit_position: Option<CommitPosition>,
    pub snapshot_hash: Sha256Digest,
}

impl ThreadContextSnapshot {
    pub fn new(
        thread_id: ThreadId,
        snapshot_revision: u64,
        mut entries: Vec<ThreadContextEntry>,
        as_of_commit_position: Option<CommitPosition>,
    ) -> Result<Self, serde_json::Error> {
        entries.sort_by(|left, right| {
            left.revision_ref
                .namespace
                .cmp(&right.revision_ref.namespace)
                .then_with(|| left.revision_ref.key.cmp(&right.revision_ref.key))
                .then_with(|| left.revision_ref.revision.cmp(&right.revision_ref.revision))
                .then_with(|| {
                    left.revision_ref
                        .thread_id
                        .cmp(&right.revision_ref.thread_id)
                })
        });
        let mut snapshot = Self {
            thread_id,
            snapshot_revision,
            entries,
            as_of_commit_position,
            snapshot_hash: Sha256Digest::hash_bytes(b"pending"),
        };
        snapshot.snapshot_hash = snapshot.compute_hash()?;
        Ok(snapshot)
    }

    #[must_use]
    pub fn as_ref(&self) -> ThreadContextSnapshotRef {
        ThreadContextSnapshotRef {
            thread_id: self.thread_id.clone(),
            snapshot_revision: self.snapshot_revision,
            as_of_commit_position: self.as_of_commit_position,
            snapshot_hash: self.snapshot_hash.clone(),
        }
    }

    pub fn validate_hash(&self) -> Result<(), ThreadContextSnapshotError> {
        let expected = self
            .compute_hash()
            .map_err(|error| ThreadContextSnapshotError::Serialization(error.to_string()))?;
        if expected != self.snapshot_hash {
            return Err(ThreadContextSnapshotError::HashMismatch);
        }
        Ok(())
    }

    fn compute_hash(&self) -> Result<Sha256Digest, serde_json::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct HashInput<'a> {
            thread_id: &'a ThreadId,
            snapshot_revision: u64,
            entries: &'a [ThreadContextEntry],
            as_of_commit_position: Option<CommitPosition>,
        }
        serde_json::to_vec(&HashInput {
            thread_id: &self.thread_id,
            snapshot_revision: self.snapshot_revision,
            entries: &self.entries,
            as_of_commit_position: self.as_of_commit_position,
        })
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextSnapshotError {
    #[error("Thread Context snapshot serialization failed: {0}")]
    Serialization(String),
    #[error("Thread Context snapshot hash does not match its content")]
    HashMismatch,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextMutationReceipt {
    pub entry: ThreadContextEntry,
    pub snapshot: ThreadContextSnapshot,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PutThreadContextCommand {
    pub session_id: SessionId,
    pub key: ThreadContextKey,
    pub schema_ref: SchemaRef,
    pub value: ThreadContextValue,
    pub expected_revision: Option<u64>,
    pub model_use: ThreadContextModelUse,
    #[serde(default)]
    pub evidence_refs: Vec<SourceRevisionRef>,
    pub written_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteThreadContextCommand {
    pub session_id: SessionId,
    pub key: ThreadContextKey,
    pub expected_revision: u64,
    pub deleted_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkThreadContextCommand {
    pub session_id: SessionId,
    pub parent_thread_id: ThreadId,
    pub forked_by: ActorRef,
}
