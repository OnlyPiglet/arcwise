use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ActorRef, CallRef, CheckpointRef, InteractionId, RunId, Sha256Digest, ThreadId, Timestamp,
    ToolEffectClass, TurnId,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    Deny,
    Ask,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionKind {
    ToolPermission,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionResponse {
    Allow,
    Deny,
    Cancel,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolPermissionScope {
    pub tool_name: String,
    pub effect_class: ToolEffectClass,
    pub argument_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInteraction {
    pub interaction_id: InteractionId,
    pub thread_id: ThreadId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub checkpoint_ref: CheckpointRef,
    pub checkpoint_sequence: u64,
    pub kind: InteractionKind,
    pub tool_call_refs: Vec<CallRef>,
    pub permission_scope: ToolPermissionScope,
    pub requested_from: ActorRef,
    pub expires_at: Option<Timestamp>,
    pub request_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum InteractionState {
    Pending,
    Responded {
        response: InteractionResponse,
        responder: ActorRef,
        responded_at: Timestamp,
    },
    Cancelled {
        cancelled_by: ActorRef,
        cancelled_at: Timestamp,
    },
    Expired {
        expired_at: Timestamp,
    },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionView {
    pub interaction: PendingInteraction,
    pub state: InteractionState,
}
