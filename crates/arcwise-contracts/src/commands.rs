use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ActorRef, CallRef, ExternalOutcomeResolution, InteractionId, InteractionResponse, RunId,
    SessionId, Sha256Digest,
};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitTextCommand {
    pub session_id: SessionId,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopRunCommand {
    pub run_id: RunId,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueRunCommand {
    pub session_id: SessionId,
    pub predecessor_run_id: RunId,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalOutcomeSourceInput {
    pub media_type: String,
    pub content: String,
    pub content_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveExternalOutcomeCommand {
    pub session_id: SessionId,
    pub run_id: RunId,
    pub call_ref: CallRef,
    pub resolution: ExternalOutcomeResolution,
    pub source: ExternalOutcomeSourceInput,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AbandonExternalOutcomeCommand {
    pub run_id: RunId,
    pub call_ref: CallRef,
    pub reason_code: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryExternalOutcomeCommand {
    pub session_id: SessionId,
    pub run_id: RunId,
    pub call_ref: CallRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RespondInteractionCommand {
    pub session_id: SessionId,
    pub interaction_id: InteractionId,
    pub request_hash: Sha256Digest,
    pub response: InteractionResponse,
    pub responder: ActorRef,
}
