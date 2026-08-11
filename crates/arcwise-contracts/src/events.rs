use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ActorRef, CallRef, CheckpointRef, ClientInstanceId, CommandId, DerivationEdge, EventId,
    ExternalOperationRef, ExternalOutcomeResolution, ExternalSideEffectStatus, IdempotencyKey,
    InteractionId, InteractionResponse, LineageNode, LineageNodeId, MessageId, ModelAttemptId,
    ModelContextSnapshot, ModelUsage, PayloadRef, PendingInteraction, ProfileId,
    ProviderCheckpointRef, RequestId, RunId, RunSnapshot, RunStatus, RunTermination,
    SerializedError, SessionId, Sha256Digest, SourceRevisionRef, ThreadContextEntry,
    ThreadContextProposal, ThreadContextProposalId, ThreadContextRecallId,
    ThreadContextRecallRecord, ThreadContextRevisionRef, ThreadContextSnapshotRef, ThreadId,
    Timestamp, ToolAttemptId, ToolEffectClass, ToolOutcomeQueryStatus, ToolOutcomeQuerySupport,
    TurnId, UserActionId, WorkspaceId,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRole {
    Intermediate,
    Deliverable,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAudience {
    Runtime,
    Team,
    User,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactStatus {
    Sealed,
    Validating,
    Validated,
    Published,
    Rejected,
    Superseded,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageContentType {
    Text,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageEndReason {
    ProviderCompleted,
}

#[derive(
    Clone, Copy, Debug, Deserialize, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize,
)]
#[serde(transparent)]
pub struct CommitPosition(u64);

impl CommitPosition {
    pub fn new(value: u64) -> Result<Self, PositionError> {
        if value == 0 {
            return Err(PositionError::Zero);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum PositionError {
    #[error("commit position starts at one")]
    Zero,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Ord, PartialEq, Eq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventScope {
    Profile(ProfileId),
    Workspace(WorkspaceId),
    Session(SessionId),
    Thread(ThreadId),
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UserActionKind {
    StopRun,
    ContinueRun,
    ResolveExternalOutcome,
    AbandonExternalOutcome,
    QueryExternalOutcome,
    RespondInteraction,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandEnvelope<T> {
    pub request_id: RequestId,
    pub command_id: CommandId,
    pub idempotency_key: IdempotencyKey,
    pub client_instance_id: ClientInstanceId,
    pub scope: EventScope,
    pub expected_scope_sequence: Option<u64>,
    pub session_control_lease: Option<String>,
    pub payload: T,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum DomainEvent {
    UserActionRecorded {
        action_id: UserActionId,
        action: UserActionKind,
        actor: ActorRef,
    },
    UserMessageRecorded {
        message_id: MessageId,
        payload_ref: PayloadRef,
        content_hash: Sha256Digest,
        content_code_point_length: u64,
    },
    RunSnapshotResolved {
        snapshot: RunSnapshot,
        snapshot_hash: Sha256Digest,
    },
    RunStarted {
        snapshot_hash: Sha256Digest,
    },
    RunStageChanged {
        status: RunStatus,
    },
    ModelCallStarted {
        call_ref: CallRef,
        model_context_snapshot_id: crate::ModelContextSnapshotId,
        model_context_snapshot_hash: Sha256Digest,
    },
    ModelAttemptStarted {
        call_ref: CallRef,
        attempt_id: ModelAttemptId,
        attempt: u32,
        snapshot_hash: Sha256Digest,
        request_hash: Sha256Digest,
    },
    ModelAttemptCompleted {
        call_ref: CallRef,
        attempt_id: ModelAttemptId,
        attempt: u32,
        provider_request_id: String,
        usage: ModelUsage,
    },
    ModelAttemptFailed {
        call_ref: CallRef,
        attempt_id: ModelAttemptId,
        attempt: u32,
        provider_request_id: Option<String>,
        provider_error_code: String,
        error: SerializedError,
        usage: ModelUsage,
        retry_scheduled: bool,
    },
    ModelAttemptAborted {
        call_ref: CallRef,
        attempt_id: ModelAttemptId,
        attempt: u32,
        provider_request_id: Option<String>,
        reason_code: String,
        usage: ModelUsage,
    },
    ModelCallCompleted {
        call_ref: CallRef,
        provider_request_id: String,
    },
    ModelCallFailed {
        call_ref: CallRef,
        provider_request_id: Option<String>,
        provider_error_code: String,
        error: SerializedError,
    },
    ModelCallAborted {
        call_ref: CallRef,
        provider_request_id: Option<String>,
        reason_code: String,
        error: Option<SerializedError>,
    },
    ToolCallStarted {
        call_ref: CallRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_call_ref: Option<CallRef>,
        #[serde(default)]
        provider_call_id: String,
        tool_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        argument_payload_ref: Option<PayloadRef>,
        argument_hash: Sha256Digest,
        effect_class: ToolEffectClass,
        operation_ref: Option<ExternalOperationRef>,
        idempotency_key_hash: Sha256Digest,
        outcome_query_support: ToolOutcomeQuerySupport,
    },
    ToolAttemptStarted {
        call_ref: CallRef,
        attempt_id: ToolAttemptId,
        attempt: u32,
        snapshot_hash: Sha256Digest,
        argument_hash: Sha256Digest,
        effect_class: ToolEffectClass,
        operation_ref: Option<ExternalOperationRef>,
        idempotency_key_hash: Sha256Digest,
    },
    ToolAttemptCompleted {
        call_ref: CallRef,
        attempt_id: ToolAttemptId,
        attempt: u32,
        side_effect_status: ExternalSideEffectStatus,
    },
    ToolAttemptFailed {
        call_ref: CallRef,
        attempt_id: ToolAttemptId,
        attempt: u32,
        tool_error_code: String,
        error: SerializedError,
        side_effect_status: ExternalSideEffectStatus,
        retry_scheduled: bool,
    },
    ToolAttemptAborted {
        call_ref: CallRef,
        attempt_id: ToolAttemptId,
        attempt: u32,
        reason_code: String,
        side_effect_status: ExternalSideEffectStatus,
    },
    ToolCallCompleted {
        call_ref: CallRef,
        payload_ref: PayloadRef,
        output_hash: Sha256Digest,
        side_effect_status: ExternalSideEffectStatus,
    },
    ToolCallFailed {
        call_ref: CallRef,
        tool_error_code: String,
        error: SerializedError,
        side_effect_status: ExternalSideEffectStatus,
    },
    ToolCallAborted {
        call_ref: CallRef,
        tool_error_code: String,
        side_effect_status: ExternalSideEffectStatus,
    },
    InteractionRequested {
        interaction: PendingInteraction,
        request_payload_ref: PayloadRef,
        request_payload_hash: Sha256Digest,
    },
    InteractionResponded {
        interaction_id: InteractionId,
        request_hash: Sha256Digest,
        response: InteractionResponse,
        responder: ActorRef,
        responded_at: Timestamp,
    },
    InteractionCancelled {
        interaction_id: InteractionId,
        request_hash: Sha256Digest,
        cancelled_by: ActorRef,
        cancelled_at: Timestamp,
    },
    InteractionExpired {
        interaction_id: InteractionId,
        request_hash: Sha256Digest,
        expired_at: Timestamp,
    },
    RunStopRequested {
        action_id: UserActionId,
        requested_at: Timestamp,
        affected_call_refs: Vec<CallRef>,
        external_side_effect_status: ExternalSideEffectStatus,
    },
    RunRecoveryAborted {
        reason_code: String,
        interrupted_call_refs: Vec<CallRef>,
    },
    ThreadContextWritten {
        entry: ThreadContextEntry,
    },
    ThreadContextDeleted {
        entry: ThreadContextEntry,
    },
    ThreadContextForked {
        session_id: SessionId,
        parent_snapshot_ref: ThreadContextSnapshotRef,
        forked_by: ActorRef,
    },
    ThreadContextProposalCreated {
        proposal: ThreadContextProposal,
    },
    ThreadContextProposalAccepted {
        proposal_id: ThreadContextProposalId,
        revision_ref: ThreadContextRevisionRef,
        accepted_by: ActorRef,
    },
    ThreadContextProposalRejected {
        proposal_id: ThreadContextProposalId,
        reason_code: String,
        rejected_by: ActorRef,
    },
    ThreadContextNamespaceAuthorized {
        session_id: SessionId,
        actor: ActorRef,
        namespace: String,
        proposal_id: ThreadContextProposalId,
        authorized_by: ActorRef,
    },
    ThreadContextRecallCompleted {
        record: ThreadContextRecallRecord,
    },
    ThreadContextRecallFailed {
        recall_id: ThreadContextRecallId,
        reason_code: String,
    },
    ModelContextAssembled {
        snapshot: ModelContextSnapshot,
    },
    ModelContextAssemblyFailed {
        model_call_ref: CallRef,
        recall_id: ThreadContextRecallId,
        reason_code: String,
    },
    SourceCaptured {
        source_revision_ref: SourceRevisionRef,
        payload_ref: PayloadRef,
        media_type: String,
        content_hash: Sha256Digest,
        content_code_point_length: u64,
        captured_by: ActorRef,
    },
    ExternalOutcomeResolved {
        call_ref: CallRef,
        resolution: ExternalOutcomeResolution,
        source_revision_ref: SourceRevisionRef,
        source_content_hash: Sha256Digest,
        resolved_by: ActorRef,
    },
    ExternalOutcomeAbandoned {
        call_ref: CallRef,
        reason_code: String,
        abandoned_by: ActorRef,
    },
    ExternalOutcomeQueryStarted {
        query_call_ref: CallRef,
        call_ref: CallRef,
        operation_ref: ExternalOperationRef,
        tool_name: String,
        attempt: u32,
        timeout_millis: u64,
    },
    ExternalOutcomeQueryCompleted {
        query_call_ref: CallRef,
        call_ref: CallRef,
        operation_ref: ExternalOperationRef,
        status: ToolOutcomeQueryStatus,
        source_revision_ref: SourceRevisionRef,
        source_content_hash: Sha256Digest,
    },
    ExternalOutcomeQueryFailed {
        query_call_ref: CallRef,
        call_ref: CallRef,
        operation_ref: ExternalOperationRef,
        tool_error_code: String,
        error: SerializedError,
    },
    ExternalOutcomeQueryAborted {
        query_call_ref: CallRef,
        call_ref: CallRef,
        operation_ref: ExternalOperationRef,
        reason_code: String,
    },
    MessageStarted {
        message_id: MessageId,
        model_call_ref: CallRef,
        snapshot_hash: Sha256Digest,
        stream_generation: u64,
        stream_policy_version: u64,
        content_type: MessageContentType,
    },
    MessageDelta {
        message_id: MessageId,
        stream_generation: u64,
        delta_index: u64,
        payload_ref: PayloadRef,
        delta_content_hash: Sha256Digest,
        cumulative_content_hash: Sha256Digest,
        code_point_start: u64,
        code_point_end: u64,
        previous_delta_hash: Option<Sha256Digest>,
        checkpoint_ref: CheckpointRef,
    },
    ModelRecoveryCheckpointVerified {
        call_ref: CallRef,
        message_id: MessageId,
        checkpoint_ref: CheckpointRef,
        provider_request_id: String,
        provider_checkpoint_ref: ProviderCheckpointRef,
        cumulative_content_hash: Sha256Digest,
        content_code_point_length: u64,
        delta_count: u64,
        lineage_node_id: LineageNodeId,
    },
    MessageEnded {
        message_id: MessageId,
        stream_generation: u64,
        payload_ref: PayloadRef,
        content_hash: Sha256Digest,
        content_code_point_length: u64,
        delta_count: u64,
        last_delta_hash: Option<Sha256Digest>,
        end_reason: MessageEndReason,
    },
    MessageAborted {
        message_id: MessageId,
        stream_generation: u64,
        delta_count: u64,
        last_checkpoint_ref: Option<CheckpointRef>,
        error: SerializedError,
    },
    LineageNodeCreated(LineageNode),
    DerivationEdgeCreated(DerivationEdge),
    ProvenanceRejected {
        error: SerializedError,
    },
    ArtifactSealed {
        artifact_ref: crate::ArtifactRef,
        role: ArtifactRole,
        audience: ArtifactAudience,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload_ref: Option<PayloadRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        byte_length: Option<u64>,
        content_hash: Sha256Digest,
        lineage_node_id: crate::LineageNodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        producer_trace_event_id: Option<crate::TraceEventId>,
    },
    ArtifactValidationStarted {
        artifact_ref: crate::ArtifactRef,
    },
    ArtifactValidated {
        artifact_ref: crate::ArtifactRef,
    },
    ArtifactPublished {
        artifact_ref: crate::ArtifactRef,
        content_hash: Sha256Digest,
    },
    ArtifactRejected {
        artifact_ref: crate::ArtifactRef,
        candidate_hash: Sha256Digest,
        error: SerializedError,
    },
    ArtifactSuperseded {
        artifact_ref: crate::ArtifactRef,
        superseded_by: crate::ArtifactRef,
    },
    RunTerminated(RunTermination),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub event_id: EventId,
    pub commit_position: CommitPosition,
    pub scope: EventScope,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub scope_sequence: u64,
    pub causation_command_id: Option<CommandId>,
    pub payload_refs: Vec<PayloadRef>,
    pub event: DomainEvent,
    pub occurred_at: Timestamp,
    pub previous_hash: Option<Sha256Digest>,
    pub event_hash: Sha256Digest,
}
