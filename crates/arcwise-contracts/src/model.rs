use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    CallRef, ModelContextSnapshot, ModelContextSnapshotId, ProviderCheckpointRef, RunId,
    Sha256Digest, TurnId,
};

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
    pub run_snapshot_hash: Sha256Digest,
    pub model_context_snapshot_id: ModelContextSnapshotId,
    pub model_context_snapshot_hash: Sha256Digest,
    pub inputs: Vec<ModelInput>,
    #[serde(default)]
    pub tool_rounds: Vec<ModelToolRound>,
}

impl ModelRequest {
    pub fn provider_request_hash(&self) -> Result<Sha256Digest, ModelRequestValidationError> {
        self.validate_content_hashes()?;
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ProviderRequestMaterial<'a> {
            call_ref: &'a CallRef,
            run_id: &'a RunId,
            turn_id: &'a TurnId,
            run_snapshot_hash: &'a Sha256Digest,
            inputs: &'a [ModelInput],
            tool_rounds: &'a [ModelToolRound],
        }

        serde_json::to_vec(&ProviderRequestMaterial {
            call_ref: &self.call_ref,
            run_id: &self.run_id,
            turn_id: &self.turn_id,
            run_snapshot_hash: &self.run_snapshot_hash,
            inputs: &self.inputs,
            tool_rounds: &self.tool_rounds,
        })
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
        .map_err(|error| ModelRequestValidationError::Serialization(error.to_string()))
    }

    pub fn validate_for_snapshot(
        &self,
        snapshot: &ModelContextSnapshot,
    ) -> Result<(), ModelRequestValidationError> {
        snapshot
            .validate_hash()
            .map_err(|_| ModelRequestValidationError::SnapshotHashInvalid)?;
        if self.model_context_snapshot_id != snapshot.snapshot_id {
            return Err(ModelRequestValidationError::SnapshotIdMismatch);
        }
        if self.model_context_snapshot_hash != snapshot.snapshot_hash {
            return Err(ModelRequestValidationError::SnapshotHashMismatch);
        }
        if self.call_ref != snapshot.model_call_ref
            || self.run_id != snapshot.run_id
            || self.turn_id != snapshot.turn_id
            || self.run_snapshot_hash != snapshot.run_snapshot_hash
        {
            return Err(ModelRequestValidationError::ExecutionIdentityMismatch);
        }
        if self.provider_request_hash()? != snapshot.provider_request_hash {
            return Err(ModelRequestValidationError::ProviderRequestHashMismatch);
        }
        Ok(())
    }

    fn validate_content_hashes(&self) -> Result<(), ModelRequestValidationError> {
        if self
            .inputs
            .iter()
            .any(|input| Sha256Digest::hash_bytes(input.content.as_bytes()) != input.content_hash)
        {
            return Err(ModelRequestValidationError::InputContentHashMismatch);
        }
        if self.tool_rounds.iter().any(|round| {
            round.results.iter().any(|result| {
                Sha256Digest::hash_bytes(result.content.as_bytes()) != result.content_hash
            })
        }) {
            return Err(ModelRequestValidationError::ToolResultContentHashMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ModelRequestValidationError {
    #[error("model input content hash does not match its bytes")]
    InputContentHashMismatch,
    #[error("model Tool result content hash does not match its bytes")]
    ToolResultContentHashMismatch,
    #[error("model request snapshot ID does not match the committed Model Context snapshot")]
    SnapshotIdMismatch,
    #[error("model request snapshot hash does not match the committed Model Context snapshot")]
    SnapshotHashMismatch,
    #[error("committed Model Context snapshot hash is invalid")]
    SnapshotHashInvalid,
    #[error("model request Run, Turn, Call, or Run Snapshot identity is inconsistent")]
    ExecutionIdentityMismatch,
    #[error("model request material does not match the committed provider request hash")]
    ProviderRequestHashMismatch,
    #[error("model request could not be serialized: {0}")]
    Serialization(String),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelToolCall {
    pub provider_call_id: String,
    pub tool_name: String,
    pub arguments: serde_json::Value,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelToolResult {
    pub call_ref: CallRef,
    pub provider_call_id: String,
    pub tool_name: String,
    pub arguments: serde_json::Value,
    pub content: String,
    pub content_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelToolRound {
    pub model_call_ref: CallRef,
    pub results: Vec<ModelToolResult>,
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
    ToolCalls {
        calls: Vec<ModelToolCall>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    pub tokens: Option<ModelTokenUsage>,
    pub cost_microunits: Option<u64>,
}

impl ModelUsage {
    #[must_use]
    pub const fn unknown() -> Self {
        Self {
            tokens: None,
            cost_microunits: None,
        }
    }

    #[must_use]
    pub const fn known(input_tokens: u64, output_tokens: u64, cost_microunits: u64) -> Self {
        Self {
            tokens: Some(ModelTokenUsage {
                input_tokens,
                output_tokens,
            }),
            cost_microunits: Some(cost_microunits),
        }
    }

    #[must_use]
    pub const fn tokens_known(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            tokens: Some(ModelTokenUsage {
                input_tokens,
                output_tokens,
            }),
            cost_microunits: None,
        }
    }

    #[must_use]
    pub const fn known_zero() -> Self {
        Self::known(0, 0, 0)
    }

    #[must_use]
    pub const fn total_tokens(&self) -> Option<u64> {
        let Some(tokens) = self.tokens else {
            return None;
        };
        tokens.input_tokens.checked_add(tokens.output_tokens)
    }

    #[must_use]
    pub const fn checked_add(&self, other: &Self) -> Option<Self> {
        let tokens = match (self.tokens, other.tokens) {
            (Some(left), Some(right)) => {
                let input_tokens = match left.input_tokens.checked_add(right.input_tokens) {
                    Some(value) => value,
                    None => return None,
                };
                let output_tokens = match left.output_tokens.checked_add(right.output_tokens) {
                    Some(value) => value,
                    None => return None,
                };
                Some(ModelTokenUsage {
                    input_tokens,
                    output_tokens,
                })
            }
            _ => None,
        };
        let cost_microunits = match (self.cost_microunits, other.cost_microunits) {
            (Some(left), Some(right)) => match left.checked_add(right) {
                Some(value) => Some(value),
                None => return None,
            },
            _ => None,
        };
        Some(Self {
            tokens,
            cost_microunits,
        })
    }
}

impl Default for ModelUsage {
    fn default() -> Self {
        Self::unknown()
    }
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
    pub usage: ModelUsage,
}
