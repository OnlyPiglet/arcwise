use arcwise_contracts::{
    DomainEvent, RunId, RunSnapshot, RunStatus, RunTermination, Sha256Digest, ThreadId, TurnId,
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
                termination
                    .validate()
                    .map_err(|error| ReducerError::InvalidTermination(error.to_string()))?;
                self.status = termination.terminal_status;
                self.termination = Some(termination.clone());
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
            | DomainEvent::SourceCaptured { .. }
            | DomainEvent::ExternalOutcomeResolved { .. }
            | DomainEvent::ExternalOutcomeAbandoned { .. }
            | DomainEvent::ExternalOutcomeQueryStarted { .. }
            | DomainEvent::ExternalOutcomeQueryCompleted { .. }
            | DomainEvent::ExternalOutcomeQueryFailed { .. }
            | DomainEvent::ExternalOutcomeQueryAborted { .. }
            | DomainEvent::MessageStarted { .. }
            | DomainEvent::MessageDelta { .. }
            | DomainEvent::MessageEnded { .. }
            | DomainEvent::MessageAborted { .. }
            | DomainEvent::LineageNodeCreated(_)
            | DomainEvent::DerivationEdgeCreated(_)
            | DomainEvent::ProvenanceRejected { .. }
            | DomainEvent::ArtifactSealed { .. }
            | DomainEvent::ArtifactValidated { .. }
            | DomainEvent::ArtifactPublished { .. } => {}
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
        | RunStatus::CompilingProvenance
        | RunStatus::Validating => matches!(
            to,
            RunStatus::Running
                | RunStatus::WaitingForModel
                | RunStatus::WaitingForTool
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
}
