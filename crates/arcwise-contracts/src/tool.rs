use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    CallRef, ExternalEffectState, ExternalOperationRef, RunId, Sha256Digest, ToolAttemptId,
    ToolPermissionRequirement, TurnId,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffectClass {
    ReadOnly,
    LocalMutation,
    IdempotentExternalMutation,
    NonIdempotentExternalMutation,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcomeQuerySupport {
    #[default]
    Unsupported,
    OperationStatus,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDescriptor {
    pub name: String,
    pub argument_schema: serde_json::Value,
    pub effect_class: ToolEffectClass,
    #[serde(default)]
    pub outcome_query_support: ToolOutcomeQuerySupport,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permission_requirements: Vec<ToolPermissionRequirement>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRequest {
    pub call_ref: CallRef,
    pub attempt_id: ToolAttemptId,
    pub attempt: u32,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub snapshot_hash: Sha256Digest,
    pub tool_name: String,
    pub arguments: serde_json::Value,
    pub argument_hash: Sha256Digest,
    pub idempotency_key_hash: Sha256Digest,
    pub operation_ref: Option<ExternalOperationRef>,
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

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcomeQueryRequest {
    pub query_call_ref: CallRef,
    pub original_call_ref: CallRef,
    pub run_id: RunId,
    pub snapshot_hash: Sha256Digest,
    pub tool_name: String,
    pub operation_ref: ExternalOperationRef,
    pub timeout_millis: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcomeQueryStatus {
    Pending,
    Applied,
    KnownNotApplied,
}

impl ToolOutcomeQueryStatus {
    #[must_use]
    pub const fn resolution(self) -> Option<crate::ExternalOutcomeResolution> {
        match self {
            Self::Pending => None,
            Self::Applied => Some(crate::ExternalOutcomeResolution::Applied),
            Self::KnownNotApplied => Some(crate::ExternalOutcomeResolution::KnownNotApplied),
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcomeQueryOutput {
    pub status: ToolOutcomeQueryStatus,
    pub content: serde_json::Value,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcomeQueryFailure {
    pub stable_code: String,
    pub safe_summary: String,
    pub retryable: bool,
}
