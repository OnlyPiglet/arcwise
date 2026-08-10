use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    CallRef, CheckpointRef, CommandId, DiagnosticHealthId, DiagnosticId, EventId,
    ExternalSideEffectStatus, PayloadRef, RunId, Sha256Digest, ThreadId, Timestamp, TraceEventId,
    TraceId, TurnId,
};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    CommandIdempotencyConflict,
    ExpectedSequenceConflict,
    InvalidStateTransition,
    RunAlreadyTerminal,
    RunCancelled,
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
    DiagnosticContextInvalid,
    DiagnosticSchemaInvalid,
    DiagnosticLifecycleInvalid,
    DiagnosticStoreFailure,
    DiagnosticRedactionFailure,
    DiagnosticExporterFailure,
    RuntimeRestartInterrupted,
    InternalInvariantViolation,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    CommandAdmission,
    LedgerAppend,
    LedgerFold,
    LedgerReplay,
    RunTransition,
    PromptAssembly,
    ModelAttempt,
    ToolValidation,
    ToolExecution,
    PolicyDecision,
    SandboxLifecycle,
    ArtifactImport,
    ArtifactPublication,
    ProvenanceValidation,
    TeamHandoff,
    TeamMemberRun,
    VoiceStage,
    ProtocolRequest,
    HelperLifecycle,
    DiagnosticHealth,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStage {
    Parsing,
    Preflight,
    Admission,
    Dispatch,
    ExternalCall,
    ResultValidation,
    Persistence,
    Projection,
    Publication,
    Recovery,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStatus {
    Started,
    Succeeded,
    Failed,
    Cancelled,
    Abandoned,
}

impl DiagnosticStatus {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Started)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    Model,
    Tool,
    Provenance,
    Storage,
    Protocol,
    Policy,
    Sandbox,
    Voice,
    Runtime,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticHealthComponent {
    Context,
    Schema,
    Redaction,
    Exporter,
}

impl DiagnosticHealthComponent {
    #[must_use]
    pub const fn error_code(self) -> ErrorCode {
        match self {
            Self::Context => ErrorCode::DiagnosticContextInvalid,
            Self::Schema => ErrorCode::DiagnosticSchemaInvalid,
            Self::Redaction => ErrorCode::DiagnosticRedactionFailure,
            Self::Exporter => ErrorCode::DiagnosticExporterFailure,
        }
    }

    #[must_use]
    pub const fn safe_summary(self) -> &'static str {
        match self {
            Self::Context => "diagnostic context validation failed",
            Self::Schema => "diagnostic schema validation failed",
            Self::Redaction => "diagnostic redaction failed",
            Self::Exporter => "diagnostic export failed",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticContext {
    pub scenario_id: Option<String>,
    pub trace_id: Option<TraceId>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub parent_diagnostic_id: Option<DiagnosticId>,
    pub call_ref: Option<CallRef>,
    pub command_id: Option<CommandId>,
    pub resource_refs: Vec<String>,
    pub ledger_event_refs: Vec<EventId>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticPayload {
    pub payload_ref: Option<PayloadRef>,
    pub payload_hash: Sha256Digest,
    pub tombstoned: bool,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticOutcome {
    pub provider_request_id: Option<String>,
    pub checkpoint_ref: Option<CheckpointRef>,
    pub output_payload_ref: Option<PayloadRef>,
    pub output_hash: Option<Sha256Digest>,
    pub trace_event_refs: Vec<TraceEventId>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticFailure {
    pub error_code: ErrorCode,
    pub failure_class: FailureClass,
    pub safe_summary: String,
    pub cause_diagnostic_id: Option<DiagnosticId>,
    pub provider_error_ref: Option<PayloadRef>,
    pub external_side_effect_status: ExternalSideEffectStatus,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationDiagnostic {
    pub diagnostic_id: DiagnosticId,
    pub trace_id: TraceId,
    pub parent_diagnostic_id: Option<DiagnosticId>,
    pub operation_kind: OperationKind,
    pub stage: OperationStage,
    pub status: DiagnosticStatus,
    pub scenario_id: Option<String>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub call_ref: Option<CallRef>,
    pub resource_refs: Vec<String>,
    pub causation_command_id: Option<CommandId>,
    pub ledger_event_refs: Vec<EventId>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub attempt: u32,
    pub payload: Option<DiagnosticPayload>,
    pub outcome: DiagnosticOutcome,
    pub failure: Option<DiagnosticFailure>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticQuery {
    pub diagnostic_id: Option<DiagnosticId>,
    pub trace_id: Option<TraceId>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub call_ref: Option<CallRef>,
    pub resource_ref: Option<String>,
    pub operation_kind: Option<OperationKind>,
    pub stage: Option<OperationStage>,
    pub status: Option<DiagnosticStatus>,
    pub error_code: Option<ErrorCode>,
    pub cause_diagnostic_id: Option<DiagnosticId>,
    pub started_at_or_after: Option<Timestamp>,
    pub started_before: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticHealthRecord {
    pub health_id: DiagnosticHealthId,
    pub component: DiagnosticHealthComponent,
    pub error_code: ErrorCode,
    pub safe_summary: String,
    pub scenario_id: Option<String>,
    pub trace_id: Option<TraceId>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub call_ref: Option<CallRef>,
    pub resource_refs: Vec<String>,
    pub occurred_at: Timestamp,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticHealthQuery {
    pub health_id: Option<DiagnosticHealthId>,
    pub component: Option<DiagnosticHealthComponent>,
    pub error_code: Option<ErrorCode>,
    pub trace_id: Option<TraceId>,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub call_ref: Option<CallRef>,
    pub resource_ref: Option<String>,
    pub occurred_at_or_after: Option<Timestamp>,
    pub occurred_before: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerializedError {
    pub code: ErrorCode,
    pub safe_summary: String,
    pub context: DiagnosticContext,
}
