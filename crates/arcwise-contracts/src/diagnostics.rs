use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CallRef, EventId, RunId, ThreadId, TurnId};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    CommandIdempotencyConflict,
    ExpectedSequenceConflict,
    InvalidStateTransition,
    RunAlreadyTerminal,
    ModelProviderFailure,
    ModelProtocolFailure,
    ToolArgumentInvalid,
    ToolNotFound,
    ToolSchemaInvalid,
    ToolExecutionFailed,
    StorageCommitFailed,
    EventSequenceInvalid,
    EventHashInvalid,
    LineageUnknownNode,
    LineageUnknownParent,
    LineageSelfEdge,
    LineageCycle,
    LineageInvalidRoot,
    LineageClosureIncomplete,
    ProvenanceCoverageGap,
    PublicationRejected,
    InternalInvariantViolation,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticContext {
    pub scenario_id: Option<String>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub call_ref: Option<CallRef>,
    pub resource_ref: Option<String>,
    pub ledger_event_id: Option<EventId>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerializedError {
    pub code: ErrorCode,
    pub safe_summary: String,
    pub context: DiagnosticContext,
}
