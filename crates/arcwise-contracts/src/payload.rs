use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{KeyRef, PayloadRef, SessionId, Sha256Digest};

#[derive(
    Clone, Copy, Debug, Deserialize, Hash, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PayloadPurpose {
    UserInput,
    Message,
    ToolResult,
    ToolIntent,
    Source,
    Context,
    Artifact,
    Voice,
    Diagnostic,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadDescriptor {
    pub payload_ref: PayloadRef,
    pub owner_session_id: SessionId,
    pub purpose: PayloadPurpose,
    pub key_ref: KeyRef,
    pub media_type: String,
    pub byte_length: u64,
    pub content_hash: Sha256Digest,
    pub ciphertext_hash: Sha256Digest,
    pub nonce: [u8; 24],
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyDestructionReceipt {
    pub session_id: SessionId,
    pub destroyed_key_count: u64,
    pub receipt_hash: Sha256Digest,
}
