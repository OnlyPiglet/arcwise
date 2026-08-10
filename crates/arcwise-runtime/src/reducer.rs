use std::collections::BTreeMap;

use arcwise_contracts::{
    CallRef, DomainEvent, InteractionId, ModelAttemptId, RunId, RunSnapshot, RunStatus,
    RunTermination, Sha256Digest, ThreadId, ToolAttemptId, TurnId,
};
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct RunProjection {
    run_id: RunId,
    thread_id: ThreadId,
    turn_id: TurnId,
    snapshot_hash: Option<Sha256Digest>,
    snapshot: Option<RunSnapshot>,
    status: RunStatus,
    termination: Option<RunTermination>,
    active_model_attempts: BTreeMap<CallRef, (ModelAttemptId, u32)>,
    last_model_attempts: BTreeMap<CallRef, u32>,
    active_tool_attempts: BTreeMap<CallRef, (ToolAttemptId, u32)>,
    last_tool_attempts: BTreeMap<CallRef, u32>,
    pending_interactions: BTreeMap<InteractionId, Sha256Digest>,
}

impl RunProjection {
    #[must_use]
    pub const fn new(run_id: RunId, thread_id: ThreadId, turn_id: TurnId) -> Self {
        Self {
            run_id,
            thread_id,
            turn_id,
            snapshot_hash: None,
            snapshot: None,
            status: RunStatus::Queued,
            termination: None,
            active_model_attempts: BTreeMap::new(),
            last_model_attempts: BTreeMap::new(),
            active_tool_attempts: BTreeMap::new(),
            last_tool_attempts: BTreeMap::new(),
            pending_interactions: BTreeMap::new(),
        }
    }

    pub fn fold(&mut self, event: &DomainEvent) -> Result<(), ReducerError> {
        match event {
            DomainEvent::RunSnapshotResolved {
                snapshot,
                snapshot_hash,
            } => {
                if self.termination.is_some() {
                    return Err(ReducerError::RunAlreadyTerminal(self.run_id.clone()));
                }
                if self.snapshot.is_some() || self.snapshot_hash.is_some() {
                    return Err(ReducerError::RunSnapshotAlreadyResolved(
                        self.run_id.clone(),
                    ));
                }
                if self.status != RunStatus::Queued {
                    return Err(ReducerError::RunSnapshotResolvedAfterActivation(
                        self.run_id.clone(),
                    ));
                }
                let computed = snapshot
                    .digest()
                    .map_err(|error| ReducerError::InvalidRunSnapshot(error.to_string()))?;
                if &computed != snapshot_hash {
                    return Err(ReducerError::RunSnapshotHashMismatch(self.run_id.clone()));
                }
                self.snapshot_hash = Some(snapshot_hash.clone());
                self.snapshot = Some(snapshot.clone());
            }
            DomainEvent::RunStarted { snapshot_hash } => {
                if self.termination.is_some() {
                    return Err(ReducerError::RunAlreadyTerminal(self.run_id.clone()));
                }
                if !matches!(self.status, RunStatus::Queued | RunStatus::Resolving) {
                    return Err(ReducerError::InvalidTransition {
                        from: self.status,
                        to: RunStatus::Running,
                    });
                }
                if let Some(resolved_hash) = &self.snapshot_hash {
                    if resolved_hash != snapshot_hash {
                        return Err(ReducerError::RunSnapshotHashMismatch(self.run_id.clone()));
                    }
                } else {
                    self.snapshot_hash = Some(snapshot_hash.clone());
                }
                self.status = RunStatus::Running;
            }
            DomainEvent::RunStageChanged { status } => {
                if self.termination.is_some() {
                    return Err(ReducerError::RunAlreadyTerminal(self.run_id.clone()));
                }
                if status.is_terminal() {
                    return Err(ReducerError::TerminalStatusRequiresTermination(*status));
                }
                if !valid_nonterminal_transition(self.status, *status) {
                    return Err(ReducerError::InvalidTransition {
                        from: self.status,
                        to: *status,
                    });
                }
                self.status = *status;
            }
            DomainEvent::RunTerminated(termination) => {
                if self.termination.is_some() {
                    return Err(ReducerError::RunAlreadyTerminal(self.run_id.clone()));
                }
                if !self.active_tool_attempts.is_empty() {
                    return Err(ReducerError::RunTerminatedWithActiveToolAttempt(
                        self.run_id.clone(),
                    ));
                }
                if !self.active_model_attempts.is_empty() {
                    return Err(ReducerError::RunTerminatedWithActiveModelAttempt(
                        self.run_id.clone(),
                    ));
                }
                if !self.pending_interactions.is_empty() {
                    return Err(ReducerError::RunTerminatedWithPendingInteraction(
                        self.run_id.clone(),
                    ));
                }
                termination
                    .validate()
                    .map_err(|error| ReducerError::InvalidTermination(error.to_string()))?;
                self.status = termination.terminal_status;
                self.termination = Some(termination.clone());
            }
            DomainEvent::ToolAttemptStarted {
                call_ref,
                attempt_id,
                attempt,
                ..
            } => {
                let expected = self
                    .last_tool_attempts
                    .get(call_ref)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1);
                if *attempt == 0
                    || *attempt != expected
                    || self.active_tool_attempts.contains_key(call_ref)
                {
                    return Err(ReducerError::InvalidToolAttemptStart(call_ref.clone()));
                }
                self.active_tool_attempts
                    .insert(call_ref.clone(), (attempt_id.clone(), *attempt));
            }
            DomainEvent::ToolAttemptCompleted {
                call_ref,
                attempt_id,
                attempt,
                ..
            }
            | DomainEvent::ToolAttemptFailed {
                call_ref,
                attempt_id,
                attempt,
                ..
            }
            | DomainEvent::ToolAttemptAborted {
                call_ref,
                attempt_id,
                attempt,
                ..
            } => {
                if self.active_tool_attempts.get(call_ref) != Some(&(attempt_id.clone(), *attempt))
                {
                    return Err(ReducerError::InvalidToolAttemptTerminal(call_ref.clone()));
                }
                self.active_tool_attempts.remove(call_ref);
                self.last_tool_attempts.insert(call_ref.clone(), *attempt);
            }
            DomainEvent::ModelAttemptStarted {
                call_ref,
                attempt_id,
                attempt,
                ..
            } => {
                let expected = self
                    .last_model_attempts
                    .get(call_ref)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1);
                if *attempt == 0
                    || *attempt != expected
                    || self.active_model_attempts.contains_key(call_ref)
                {
                    return Err(ReducerError::InvalidModelAttemptStart(call_ref.clone()));
                }
                self.active_model_attempts
                    .insert(call_ref.clone(), (attempt_id.clone(), *attempt));
            }
            DomainEvent::ModelAttemptCompleted {
                call_ref,
                attempt_id,
                attempt,
                ..
            }
            | DomainEvent::ModelAttemptFailed {
                call_ref,
                attempt_id,
                attempt,
                ..
            }
            | DomainEvent::ModelAttemptAborted {
                call_ref,
                attempt_id,
                attempt,
                ..
            } => {
                if self.active_model_attempts.get(call_ref) != Some(&(attempt_id.clone(), *attempt))
                {
                    return Err(ReducerError::InvalidModelAttemptTerminal(call_ref.clone()));
                }
                self.active_model_attempts.remove(call_ref);
                self.last_model_attempts.insert(call_ref.clone(), *attempt);
            }
            DomainEvent::InteractionRequested { interaction, .. } => {
                if interaction.run_id != self.run_id
                    || interaction.thread_id != self.thread_id
                    || interaction.turn_id != self.turn_id
                    || self.status != RunStatus::WaitingForUserApproval
                    || interaction.tool_call_refs.is_empty()
                    || self
                        .pending_interactions
                        .insert(
                            interaction.interaction_id.clone(),
                            interaction.request_hash.clone(),
                        )
                        .is_some()
                {
                    return Err(ReducerError::InvalidInteractionRequest(
                        interaction.interaction_id.clone(),
                    ));
                }
            }
            DomainEvent::InteractionResponded {
                interaction_id,
                request_hash,
                ..
            }
            | DomainEvent::InteractionCancelled {
                interaction_id,
                request_hash,
                ..
            }
            | DomainEvent::InteractionExpired {
                interaction_id,
                request_hash,
                ..
            } => {
                if self.pending_interactions.remove(interaction_id).as_ref() != Some(request_hash) {
                    return Err(ReducerError::InvalidInteractionTerminal(
                        interaction_id.clone(),
                    ));
                }
            }
            DomainEvent::UserActionRecorded { .. }
            | DomainEvent::UserMessageRecorded { .. }
            | DomainEvent::ModelCallStarted { .. }
            | DomainEvent::ModelCallCompleted { .. }
            | DomainEvent::ModelCallFailed { .. }
            | DomainEvent::ModelCallAborted { .. }
            | DomainEvent::ToolCallStarted { .. }
            | DomainEvent::ToolCallCompleted { .. }
            | DomainEvent::ToolCallFailed { .. }
            | DomainEvent::ToolCallAborted { .. }
            | DomainEvent::RunStopRequested { .. }
            | DomainEvent::RunRecoveryAborted { .. }
            | DomainEvent::ThreadContextWritten { .. }
            | DomainEvent::ThreadContextDeleted { .. }
            | DomainEvent::ThreadContextForked { .. }
            | DomainEvent::ThreadContextProposalCreated { .. }
            | DomainEvent::ThreadContextProposalAccepted { .. }
            | DomainEvent::ThreadContextProposalRejected { .. }
            | DomainEvent::ThreadContextNamespaceAuthorized { .. }
            | DomainEvent::ThreadContextRecallCompleted { .. }
            | DomainEvent::ThreadContextRecallFailed { .. }
            | DomainEvent::ModelContextAssembled { .. }
            | DomainEvent::ModelContextAssemblyFailed { .. }
            | DomainEvent::SourceCaptured { .. }
            | DomainEvent::ExternalOutcomeResolved { .. }
            | DomainEvent::ExternalOutcomeAbandoned { .. }
            | DomainEvent::ExternalOutcomeQueryStarted { .. }
            | DomainEvent::ExternalOutcomeQueryCompleted { .. }
            | DomainEvent::ExternalOutcomeQueryFailed { .. }
            | DomainEvent::ExternalOutcomeQueryAborted { .. }
            | DomainEvent::MessageStarted { .. }
            | DomainEvent::MessageDelta { .. }
            | DomainEvent::ModelRecoveryCheckpointVerified { .. }
            | DomainEvent::MessageEnded { .. }
            | DomainEvent::MessageAborted { .. }
            | DomainEvent::LineageNodeCreated(_)
            | DomainEvent::DerivationEdgeCreated(_)
            | DomainEvent::ProvenanceRejected { .. }
            | DomainEvent::ArtifactSealed { .. }
            | DomainEvent::ArtifactValidationStarted { .. }
            | DomainEvent::ArtifactValidated { .. }
            | DomainEvent::ArtifactPublished { .. }
            | DomainEvent::ArtifactRejected { .. }
            | DomainEvent::ArtifactSuperseded { .. } => {}
        }
        Ok(())
    }

    #[must_use]
    pub const fn status(&self) -> RunStatus {
        self.status
    }

    #[must_use]
    pub const fn termination_count(&self) -> usize {
        if self.termination.is_some() { 1 } else { 0 }
    }

    #[must_use]
    pub fn run_id(&self) -> &RunId {
        &self.run_id
    }

    #[must_use]
    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    #[must_use]
    pub fn turn_id(&self) -> &TurnId {
        &self.turn_id
    }

    #[must_use]
    pub fn snapshot_hash(&self) -> Option<&Sha256Digest> {
        self.snapshot_hash.as_ref()
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<&RunSnapshot> {
        self.snapshot.as_ref()
    }

    #[must_use]
    pub fn termination(&self) -> Option<&RunTermination> {
        self.termination.as_ref()
    }
}

fn valid_nonterminal_transition(from: RunStatus, to: RunStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        RunStatus::Queued => matches!(to, RunStatus::Resolving),
        RunStatus::Resolving => matches!(to, RunStatus::Running),
        RunStatus::Running
        | RunStatus::WaitingForModel
        | RunStatus::WaitingForTool
        | RunStatus::WaitingForUserApproval
        | RunStatus::CompilingProvenance
        | RunStatus::Validating => matches!(
            to,
            RunStatus::Running
                | RunStatus::WaitingForModel
                | RunStatus::WaitingForTool
                | RunStatus::WaitingForUserApproval
                | RunStatus::CompilingProvenance
                | RunStatus::Validating
                | RunStatus::Cancelling
        ),
        RunStatus::Cancelling => false,
        RunStatus::Completed
        | RunStatus::Failed
        | RunStatus::Cancelled
        | RunStatus::Aborted
        | RunStatus::BudgetExhausted
        | RunStatus::DeadlineExhausted => false,
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ReducerError {
    #[error("run {0} already has a terminal event")]
    RunAlreadyTerminal(RunId),
    #[error("run {0} snapshot was resolved more than once")]
    RunSnapshotAlreadyResolved(RunId),
    #[error("run {0} snapshot was resolved after activation")]
    RunSnapshotResolvedAfterActivation(RunId),
    #[error("run {0} snapshot hash does not match its content or activation")]
    RunSnapshotHashMismatch(RunId),
    #[error("run snapshot is invalid: {0}")]
    InvalidRunSnapshot(String),
    #[error("invalid run transition from {from:?} to {to:?}")]
    InvalidTransition { from: RunStatus, to: RunStatus },
    #[error("terminal status {0:?} requires a typed run termination")]
    TerminalStatusRequiresTermination(RunStatus),
    #[error("run termination is invalid: {0}")]
    InvalidTermination(String),
    #[error("Tool call {0} has an invalid attempt start")]
    InvalidToolAttemptStart(CallRef),
    #[error("Tool call {0} has an invalid attempt terminal")]
    InvalidToolAttemptTerminal(CallRef),
    #[error("run {0} terminated with an active Tool attempt")]
    RunTerminatedWithActiveToolAttempt(RunId),
    #[error("Model call {0} has an invalid attempt start")]
    InvalidModelAttemptStart(CallRef),
    #[error("Model call {0} has an invalid attempt terminal")]
    InvalidModelAttemptTerminal(CallRef),
    #[error("run {0} terminated with an active Model attempt")]
    RunTerminatedWithActiveModelAttempt(RunId),
    #[error("interaction {0} has an invalid request")]
    InvalidInteractionRequest(InteractionId),
    #[error("interaction {0} has an invalid terminal event")]
    InvalidInteractionTerminal(InteractionId),
    #[error("run {0} terminated with a pending interaction")]
    RunTerminatedWithPendingInteraction(RunId),
}
