use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CallRef, ProviderCheckpointRef, RunId, Sha256Digest, TurnId};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelInputRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInput {
    pub role: ModelInputRole,
    pub content: String,
    pub content_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequest {
    pub call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub snapshot_hash: Sha256Digest,
    pub inputs: Vec<ModelInput>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelDirective {
    FinalText {
        content: String,
    },
    ToolCall {
        tool_name: String,
        arguments: serde_json::Value,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelResponse {
    pub provider_request_id: String,
    pub directive: ModelDirective,
    pub usage: ModelUsage,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelStreamEvent {
    Started {
        provider_request_id: String,
    },
    TextDelta {
        content: String,
    },
    RecoveryCheckpoint {
        provider_checkpoint_ref: ProviderCheckpointRef,
        cumulative_content_hash: Sha256Digest,
        content_code_point_length: u64,
    },
    Completed {
        response: ModelResponse,
    },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFailure {
    pub provider_request_id: Option<String>,
    pub stable_code: String,
    pub safe_summary: String,
    pub retryable: bool,
}
