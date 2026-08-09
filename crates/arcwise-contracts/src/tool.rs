use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CallRef, ExternalEffectState, RunId, Sha256Digest, TurnId};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffectClass {
    ReadOnly,
    LocalMutation,
    IdempotentExternalMutation,
    NonIdempotentExternalMutation,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDescriptor {
    pub name: String,
    pub argument_schema: serde_json::Value,
    pub effect_class: ToolEffectClass,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRequest {
    pub call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub snapshot_hash: Sha256Digest,
    pub tool_name: String,
    pub arguments: serde_json::Value,
    pub argument_hash: Sha256Digest,
    pub idempotency_key_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub content: serde_json::Value,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolFailure {
    pub stable_code: String,
    pub safe_summary: String,
    pub external_effect_state: ExternalEffectState,
    pub retryable: bool,
}
