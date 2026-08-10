use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    CommandId, CommitPosition, DomainEvent, EventId, PayloadRef, RunId, Sha256Digest, ThreadId,
    Timestamp, TurnId,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainEventKind {
    UserActionRecorded,
    UserMessageRecorded,
    RunSnapshotResolved,
    RunStarted,
    RunStageChanged,
    ModelCallStarted,
    ModelAttemptStarted,
    ModelAttemptCompleted,
    ModelAttemptFailed,
    ModelAttemptAborted,
    ModelCallCompleted,
    ModelCallFailed,
    ModelCallAborted,
    ToolCallStarted,
    ToolAttemptStarted,
    ToolAttemptCompleted,
    ToolAttemptFailed,
    ToolAttemptAborted,
    ToolCallCompleted,
    ToolCallFailed,
    ToolCallAborted,
    InteractionRequested,
    InteractionResponded,
    InteractionCancelled,
    InteractionExpired,
    RunStopRequested,
    RunRecoveryAborted,
    ThreadContextWritten,
    ThreadContextDeleted,
    ThreadContextForked,
    ThreadContextProposalCreated,
    ThreadContextProposalAccepted,
    ThreadContextProposalRejected,
    ThreadContextNamespaceAuthorized,
    ThreadContextRecallCompleted,
    ThreadContextRecallFailed,
    ModelContextAssembled,
    ModelContextAssemblyFailed,
    SourceCaptured,
    ExternalOutcomeResolved,
    ExternalOutcomeAbandoned,
    ExternalOutcomeQueryStarted,
    ExternalOutcomeQueryCompleted,
    ExternalOutcomeQueryFailed,
    ExternalOutcomeQueryAborted,
    MessageStarted,
    MessageDelta,
    ModelRecoveryCheckpointVerified,
    MessageEnded,
    MessageAborted,
    LineageNodeCreated,
    DerivationEdgeCreated,
    ProvenanceRejected,
    ArtifactSealed,
    ArtifactValidationStarted,
    ArtifactValidated,
    ArtifactPublished,
    ArtifactRejected,
    ArtifactSuperseded,
    RunTerminated,
}

impl DomainEvent {
    #[must_use]
    pub const fn kind(&self) -> DomainEventKind {
        match self {
            Self::UserActionRecorded { .. } => DomainEventKind::UserActionRecorded,
            Self::UserMessageRecorded { .. } => DomainEventKind::UserMessageRecorded,
            Self::RunSnapshotResolved { .. } => DomainEventKind::RunSnapshotResolved,
            Self::RunStarted { .. } => DomainEventKind::RunStarted,
            Self::RunStageChanged { .. } => DomainEventKind::RunStageChanged,
            Self::ModelCallStarted { .. } => DomainEventKind::ModelCallStarted,
            Self::ModelAttemptStarted { .. } => DomainEventKind::ModelAttemptStarted,
            Self::ModelAttemptCompleted { .. } => DomainEventKind::ModelAttemptCompleted,
            Self::ModelAttemptFailed { .. } => DomainEventKind::ModelAttemptFailed,
            Self::ModelAttemptAborted { .. } => DomainEventKind::ModelAttemptAborted,
            Self::ModelCallCompleted { .. } => DomainEventKind::ModelCallCompleted,
            Self::ModelCallFailed { .. } => DomainEventKind::ModelCallFailed,
            Self::ModelCallAborted { .. } => DomainEventKind::ModelCallAborted,
            Self::ToolCallStarted { .. } => DomainEventKind::ToolCallStarted,
            Self::ToolAttemptStarted { .. } => DomainEventKind::ToolAttemptStarted,
            Self::ToolAttemptCompleted { .. } => DomainEventKind::ToolAttemptCompleted,
            Self::ToolAttemptFailed { .. } => DomainEventKind::ToolAttemptFailed,
            Self::ToolAttemptAborted { .. } => DomainEventKind::ToolAttemptAborted,
            Self::ToolCallCompleted { .. } => DomainEventKind::ToolCallCompleted,
            Self::ToolCallFailed { .. } => DomainEventKind::ToolCallFailed,
            Self::ToolCallAborted { .. } => DomainEventKind::ToolCallAborted,
            Self::InteractionRequested { .. } => DomainEventKind::InteractionRequested,
            Self::InteractionResponded { .. } => DomainEventKind::InteractionResponded,
            Self::InteractionCancelled { .. } => DomainEventKind::InteractionCancelled,
            Self::InteractionExpired { .. } => DomainEventKind::InteractionExpired,
            Self::RunStopRequested { .. } => DomainEventKind::RunStopRequested,
            Self::RunRecoveryAborted { .. } => DomainEventKind::RunRecoveryAborted,
            Self::ThreadContextWritten { .. } => DomainEventKind::ThreadContextWritten,
            Self::ThreadContextDeleted { .. } => DomainEventKind::ThreadContextDeleted,
            Self::ThreadContextForked { .. } => DomainEventKind::ThreadContextForked,
            Self::ThreadContextProposalCreated { .. } => {
                DomainEventKind::ThreadContextProposalCreated
            }
            Self::ThreadContextProposalAccepted { .. } => {
                DomainEventKind::ThreadContextProposalAccepted
            }
            Self::ThreadContextProposalRejected { .. } => {
                DomainEventKind::ThreadContextProposalRejected
            }
            Self::ThreadContextNamespaceAuthorized { .. } => {
                DomainEventKind::ThreadContextNamespaceAuthorized
            }
            Self::ThreadContextRecallCompleted { .. } => {
                DomainEventKind::ThreadContextRecallCompleted
            }
            Self::ThreadContextRecallFailed { .. } => DomainEventKind::ThreadContextRecallFailed,
            Self::ModelContextAssembled { .. } => DomainEventKind::ModelContextAssembled,
            Self::ModelContextAssemblyFailed { .. } => DomainEventKind::ModelContextAssemblyFailed,
            Self::SourceCaptured { .. } => DomainEventKind::SourceCaptured,
            Self::ExternalOutcomeResolved { .. } => DomainEventKind::ExternalOutcomeResolved,
            Self::ExternalOutcomeAbandoned { .. } => DomainEventKind::ExternalOutcomeAbandoned,
            Self::ExternalOutcomeQueryStarted { .. } => {
                DomainEventKind::ExternalOutcomeQueryStarted
            }
            Self::ExternalOutcomeQueryCompleted { .. } => {
                DomainEventKind::ExternalOutcomeQueryCompleted
            }
            Self::ExternalOutcomeQueryFailed { .. } => DomainEventKind::ExternalOutcomeQueryFailed,
            Self::ExternalOutcomeQueryAborted { .. } => {
                DomainEventKind::ExternalOutcomeQueryAborted
            }
            Self::MessageStarted { .. } => DomainEventKind::MessageStarted,
            Self::MessageDelta { .. } => DomainEventKind::MessageDelta,
            Self::ModelRecoveryCheckpointVerified { .. } => {
                DomainEventKind::ModelRecoveryCheckpointVerified
            }
            Self::MessageEnded { .. } => DomainEventKind::MessageEnded,
            Self::MessageAborted { .. } => DomainEventKind::MessageAborted,
            Self::LineageNodeCreated(_) => DomainEventKind::LineageNodeCreated,
            Self::DerivationEdgeCreated(_) => DomainEventKind::DerivationEdgeCreated,
            Self::ProvenanceRejected { .. } => DomainEventKind::ProvenanceRejected,
            Self::ArtifactSealed { .. } => DomainEventKind::ArtifactSealed,
            Self::ArtifactValidationStarted { .. } => DomainEventKind::ArtifactValidationStarted,
            Self::ArtifactValidated { .. } => DomainEventKind::ArtifactValidated,
            Self::ArtifactPublished { .. } => DomainEventKind::ArtifactPublished,
            Self::ArtifactRejected { .. } => DomainEventKind::ArtifactRejected,
            Self::ArtifactSuperseded { .. } => DomainEventKind::ArtifactSuperseded,
            Self::RunTerminated(_) => DomainEventKind::RunTerminated,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceEventRecord {
    pub event_id: EventId,
    pub commit_position: CommitPosition,
    pub scope_sequence: u64,
    pub causation_command_id: Option<CommandId>,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub payload_refs: Vec<PayloadRef>,
    pub kind: DomainEventKind,
    pub occurred_at: Timestamp,
    pub previous_hash: Option<Sha256Digest>,
    pub event_hash: Sha256Digest,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTraceSummary {
    pub schema_version: u64,
    pub thread_id: ThreadId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub as_of_commit_position: CommitPosition,
    pub events: Vec<TraceEventRecord>,
    pub state_hash: Sha256Digest,
}

impl RunTraceSummary {
    pub fn new(
        thread_id: ThreadId,
        run_id: RunId,
        turn_id: TurnId,
        as_of_commit_position: CommitPosition,
        events: Vec<TraceEventRecord>,
    ) -> Result<Self, serde_json::Error> {
        let mut summary = Self {
            schema_version: 1,
            thread_id,
            run_id,
            turn_id,
            as_of_commit_position,
            events,
            state_hash: Sha256Digest::hash_bytes(b"pending"),
        };
        summary.state_hash = summary.compute_hash()?;
        Ok(summary)
    }

    pub fn validate_hash(&self) -> Result<(), TraceSummaryError> {
        let expected = self
            .compute_hash()
            .map_err(|error| TraceSummaryError::Serialization(error.to_string()))?;
        if expected != self.state_hash {
            return Err(TraceSummaryError::StateHashMismatch);
        }
        Ok(())
    }

    fn compute_hash(&self) -> Result<Sha256Digest, serde_json::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct HashInput<'a> {
            schema_version: u64,
            thread_id: &'a ThreadId,
            run_id: &'a RunId,
            turn_id: &'a TurnId,
            as_of_commit_position: CommitPosition,
            events: &'a [TraceEventRecord],
        }
        serde_json::to_vec(&HashInput {
            schema_version: self.schema_version,
            thread_id: &self.thread_id,
            run_id: &self.run_id,
            turn_id: &self.turn_id,
            as_of_commit_position: self.as_of_commit_position,
            events: &self.events,
        })
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, thiserror::Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceSummaryError {
    #[error("trace summary serialization failed: {0}")]
    Serialization(String),
    #[error("trace summary state hash does not match its records")]
    StateHashMismatch,
}
