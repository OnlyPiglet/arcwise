use core::{fmt, str::FromStr};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

const MAX_IDENTIFIER_LENGTH: usize = 256;

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentifierError {
    #[error("identifier must not be empty")]
    Empty,
    #[error("identifier exceeds {MAX_IDENTIFIER_LENGTH} bytes")]
    TooLong,
    #[error("identifier must not contain whitespace or control characters")]
    InvalidCharacter,
}

fn validate_identifier(value: &str) -> Result<(), IdentifierError> {
    if value.is_empty() {
        return Err(IdentifierError::Empty);
    }
    if value.len() > MAX_IDENTIFIER_LENGTH {
        return Err(IdentifierError::TooLong);
    }
    if value
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(IdentifierError::InvalidCharacter);
    }
    Ok(())
}

macro_rules! string_id {
    ($name:ident, $prefix:literal) => {
        #[derive(
            Clone, Debug, Deserialize, Hash, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self, IdentifierError> {
                let value = value.into();
                validate_identifier(&value)?;
                Ok(Self(value))
            }

            #[must_use]
            pub fn generate() -> Self {
                Self(format!(concat!($prefix, "-{}"), Uuid::new_v4()))
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdentifierError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value)
            }
        }
    };
}

string_id!(ProfileId, "profile");
string_id!(WorkspaceId, "workspace");
string_id!(SessionId, "session");
string_id!(ThreadId, "thread");
string_id!(RunId, "run");
string_id!(TurnId, "turn");
string_id!(MessageId, "message");
string_id!(EventId, "event");
string_id!(CommandId, "command");
string_id!(UserActionId, "user-action");
string_id!(RequestId, "request");
string_id!(IdempotencyKey, "idempotency");
string_id!(ClientInstanceId, "client");
string_id!(LineageNodeId, "lineage-node");
string_id!(DerivationEdgeId, "derivation-edge");
string_id!(TraceEventId, "trace-event");
string_id!(TraceId, "trace");
string_id!(DiagnosticId, "diagnostic");
string_id!(DiagnosticHealthId, "diagnostic-health");
string_id!(ArtifactRef, "artifact");
string_id!(CheckpointRef, "checkpoint");
string_id!(ProviderCheckpointRef, "provider-checkpoint");
string_id!(ErrorRef, "error");
string_id!(CallRef, "call");
string_id!(ModelAttemptId, "model-attempt");
string_id!(ToolAttemptId, "tool-attempt");
string_id!(InteractionId, "interaction");
string_id!(PayloadRef, "payload");
string_id!(TraceRef, "trace-ref");
string_id!(SchemaRef, "schema");
string_id!(ResourceRef, "resource");
string_id!(ExternalOperationRef, "external-operation");
string_id!(SourceRevisionRef, "source-revision");
string_id!(KeyRef, "key");
string_id!(ThreadContextProposalId, "context-proposal");
string_id!(ThreadContextRecallId, "context-recall");
string_id!(ModelContextSnapshotId, "model-context-snapshot");
string_id!(ContextSegmentId, "context-segment");

#[derive(
    Clone, Debug, Deserialize, Hash, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
)]
#[serde(transparent)]
pub struct Sha256Digest(String);

impl Sha256Digest {
    pub fn parse(value: impl Into<String>) -> Result<Self, DigestError> {
        let value = value.into();
        if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(DigestError::InvalidSha256);
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    #[must_use]
    pub fn hash_bytes(value: &[u8]) -> Self {
        let digest = Sha256::digest(value);
        Self(format!("{digest:x}"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DigestError {
    #[error("value is not a 64-character SHA-256 hexadecimal digest")]
    InvalidSha256,
}
