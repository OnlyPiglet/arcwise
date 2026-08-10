use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    ArtifactRef, CallRef, CheckpointRef, ErrorRef, EventId, ExternalOperationRef, MessageId,
    ModelUsage, PayloadRef, RunId, Sha256Digest, SourceRevisionRef, Timestamp,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinuationReason {
    RuntimeRecovery,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuationRef {
    pub reason: ContinuationReason,
    pub predecessor_run_id: RunId,
    pub adopted_checkpoint_ref: Option<CheckpointRef>,
    pub adopted_message_ids: Vec<MessageId>,
    #[serde(default)]
    pub adopted_source_revision_refs: Vec<SourceRevisionRef>,
    #[serde(default)]
    pub adopted_call_refs: Vec<CallRef>,
    pub created_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    pub snapshot_version: u64,
    pub base_agent_policy_hash: Sha256Digest,
    pub input_message_id: MessageId,
    pub input_content_hash: Sha256Digest,
    pub budgets: ResolvedRunBudgets,
    pub retry_policy: ResolvedRetryPolicy,
    pub continuation: Option<ContinuationRef>,
}

impl RunSnapshot {
    pub fn digest(&self) -> Result<Sha256Digest, serde_json::Error> {
        serde_json::to_vec(self).map(|bytes| Sha256Digest::hash_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRetryPolicy {
    pub max_model_attempts: u32,
    pub retryable_model_error_codes: Vec<String>,
    pub model_backoff_millis: Vec<u64>,
    pub max_tool_attempts: u32,
    pub retryable_tool_error_codes: Vec<String>,
    pub tool_backoff_millis: Vec<u64>,
}

impl ResolvedRetryPolicy {
    pub fn new(
        max_tool_attempts: u32,
        mut retryable_tool_error_codes: Vec<String>,
        tool_backoff_millis: Vec<u64>,
    ) -> Result<Self, RetryPolicyError> {
        retryable_tool_error_codes.sort();
        retryable_tool_error_codes.dedup();
        let policy = Self {
            max_model_attempts: 1,
            retryable_model_error_codes: Vec::new(),
            model_backoff_millis: Vec::new(),
            max_tool_attempts,
            retryable_tool_error_codes,
            tool_backoff_millis,
        };
        policy.validate()?;
        Ok(policy)
    }

    #[must_use]
    pub fn no_retries() -> Self {
        Self {
            max_model_attempts: 1,
            retryable_model_error_codes: Vec::new(),
            model_backoff_millis: Vec::new(),
            max_tool_attempts: 1,
            retryable_tool_error_codes: Vec::new(),
            tool_backoff_millis: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), RetryPolicyError> {
        if !(1..=10).contains(&self.max_model_attempts)
            || !(1..=10).contains(&self.max_tool_attempts)
        {
            return Err(RetryPolicyError::AttemptLimitInvalid);
        }
        if self.model_backoff_millis.len() != self.max_model_attempts.saturating_sub(1) as usize
            || self
                .model_backoff_millis
                .iter()
                .any(|delay| *delay > 60_000)
            || self.tool_backoff_millis.len() != self.max_tool_attempts.saturating_sub(1) as usize
            || self.tool_backoff_millis.iter().any(|delay| *delay > 60_000)
        {
            return Err(RetryPolicyError::BackoffInvalid);
        }
        if !stable_error_codes_are_valid(&self.retryable_model_error_codes)
            || !stable_error_codes_are_valid(&self.retryable_tool_error_codes)
        {
            return Err(RetryPolicyError::ErrorCodeInvalid);
        }
        Ok(())
    }

    pub fn with_model_retries(
        mut self,
        max_model_attempts: u32,
        mut retryable_model_error_codes: Vec<String>,
        model_backoff_millis: Vec<u64>,
    ) -> Result<Self, RetryPolicyError> {
        retryable_model_error_codes.sort();
        retryable_model_error_codes.dedup();
        self.max_model_attempts = max_model_attempts;
        self.retryable_model_error_codes = retryable_model_error_codes;
        self.model_backoff_millis = model_backoff_millis;
        self.validate()?;
        Ok(self)
    }

    #[must_use]
    pub fn allows_model_retry(&self, stable_code: &str, completed_attempt: u32) -> bool {
        completed_attempt < self.max_model_attempts
            && self
                .retryable_model_error_codes
                .binary_search_by(|candidate| candidate.as_str().cmp(stable_code))
                .is_ok()
    }

    #[must_use]
    pub fn model_backoff_after(&self, completed_attempt: u32) -> Option<u64> {
        let index = completed_attempt.checked_sub(1)? as usize;
        self.model_backoff_millis.get(index).copied()
    }

    #[must_use]
    pub fn allows_tool_retry(&self, stable_code: &str, completed_attempt: u32) -> bool {
        completed_attempt < self.max_tool_attempts
            && self
                .retryable_tool_error_codes
                .binary_search_by(|candidate| candidate.as_str().cmp(stable_code))
                .is_ok()
    }

    #[must_use]
    pub fn tool_backoff_after(&self, completed_attempt: u32) -> Option<u64> {
        let index = completed_attempt.checked_sub(1)? as usize;
        self.tool_backoff_millis.get(index).copied()
    }

    #[must_use]
    pub fn backoff_after(&self, completed_attempt: u32) -> Option<u64> {
        self.tool_backoff_after(completed_attempt)
    }
}

fn stable_error_codes_are_valid(codes: &[String]) -> bool {
    !codes.iter().any(|code| {
        code.is_empty()
            || code.len() > 128
            || !code
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    }) && !codes.windows(2).any(|pair| pair[0] >= pair[1])
}

impl Default for ResolvedRetryPolicy {
    fn default() -> Self {
        Self::no_retries()
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetryPolicyError {
    #[error("retry attempt limits must be between one and ten")]
    AttemptLimitInvalid,
    #[error("retry backoff count or duration is invalid")]
    BackoffInvalid,
    #[error("retry error codes must be sorted stable uppercase codes")]
    ErrorCodeInvalid,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRunBudgets {
    pub max_model_tokens: Option<u64>,
    pub max_model_cost_microunits: Option<u64>,
    pub max_elapsed_millis: Option<u64>,
    pub model_retry_reservation: ModelUsage,
}

impl ResolvedRunBudgets {
    pub fn new(
        max_model_tokens: Option<u64>,
        max_model_cost_microunits: Option<u64>,
        max_elapsed_millis: Option<u64>,
        model_retry_reservation: ModelUsage,
    ) -> Result<Self, RunBudgetError> {
        let budgets = Self {
            max_model_tokens,
            max_model_cost_microunits,
            max_elapsed_millis,
            model_retry_reservation,
        };
        budgets.validate()?;
        Ok(budgets)
    }

    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_model_tokens: None,
            max_model_cost_microunits: None,
            max_elapsed_millis: None,
            model_retry_reservation: ModelUsage::unknown(),
        }
    }

    pub fn validate(&self) -> Result<(), RunBudgetError> {
        if self.max_model_tokens == Some(0)
            || self.max_model_cost_microunits == Some(0)
            || self.max_elapsed_millis == Some(0)
        {
            return Err(RunBudgetError::LimitInvalid);
        }
        if let Some(limit) = self.max_model_tokens {
            if self.model_retry_reservation.tokens.is_none() {
                return Err(RunBudgetError::ReservationUnknown);
            }
            let reserved_tokens = self
                .model_retry_reservation
                .total_tokens()
                .ok_or(RunBudgetError::ReservationOverflow)?;
            if reserved_tokens > limit {
                return Err(RunBudgetError::ReservationExceedsLimit);
            }
        }
        if let Some(limit) = self.max_model_cost_microunits {
            let reserved_cost = self
                .model_retry_reservation
                .cost_microunits
                .ok_or(RunBudgetError::ReservationUnknown)?;
            if reserved_cost > limit {
                return Err(RunBudgetError::ReservationExceedsLimit);
            }
        }
        Ok(())
    }
}

impl Default for ResolvedRunBudgets {
    fn default() -> Self {
        Self::unlimited()
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunBudgetError {
    #[error("run budget limits must be greater than zero")]
    LimitInvalid,
    #[error("model retry token reservation overflowed")]
    ReservationOverflow,
    #[error("model retry reservation is unknown for a constrained budget")]
    ReservationUnknown,
    #[error("model retry reservation exceeds its run budget")]
    ReservationExceedsLimit,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActorRef {
    Runtime,
    User { subject_id: String },
    Model { resource_ref: String },
    Tool { resource_ref: String },
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Resolving,
    Running,
    WaitingForModel,
    WaitingForTool,
    WaitingForUserApproval,
    CompilingProvenance,
    Validating,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    Aborted,
    BudgetExhausted,
    DeadlineExhausted,
}

impl RunStatus {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::Failed
                | Self::Cancelled
                | Self::Aborted
                | Self::BudgetExhausted
                | Self::DeadlineExhausted
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTerminationKind {
    NormalCompletion,
    UserRequestedStop,
    ModelFailure,
    ToolFailure,
    PolicyDenied,
    InteractionExpired,
    ProvenanceRejected,
    BudgetExceeded,
    DeadlineExceeded,
    RuntimeFailure,
    DependencyLost,
    Superseded,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalEffectState {
    NotApplicable,
    NotDispatched,
    KnownNotApplied,
    Applied,
    OutcomeUnknown,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalOutcomeResolution {
    Applied,
    KnownNotApplied,
}

impl ExternalOutcomeResolution {
    #[must_use]
    pub const fn effect_state(self) -> ExternalEffectState {
        match self {
            Self::Applied => ExternalEffectState::Applied,
            Self::KnownNotApplied => ExternalEffectState::KnownNotApplied,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExternalOutcomeDisposition {
    Unresolved,
    Abandoned {
        reason_code: String,
    },
    Resolved {
        resolution: ExternalOutcomeResolution,
        source_revision_ref: SourceRevisionRef,
        source_content_hash: Sha256Digest,
    },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalOutcomeView {
    pub run_id: RunId,
    pub call_ref: CallRef,
    pub original_status: ExternalSideEffectStatus,
    pub disposition: ExternalOutcomeDisposition,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSideEffectStatus {
    pub state: ExternalEffectState,
    pub operation_ref: Option<ExternalOperationRef>,
    pub idempotency_key_hash: Option<Sha256Digest>,
    pub receipt_ref: Option<PayloadRef>,
    pub reason_code: Option<String>,
    pub checked_at: Timestamp,
}

impl ExternalSideEffectStatus {
    #[must_use]
    pub const fn none(checked_at: Timestamp) -> Self {
        Self {
            state: ExternalEffectState::NotApplicable,
            operation_ref: None,
            idempotency_key_hash: None,
            receipt_ref: None,
            reason_code: None,
            checked_at,
        }
    }

    #[must_use]
    pub const fn outcome_unknown(&self) -> bool {
        matches!(self.state, ExternalEffectState::OutcomeUnknown)
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTermination {
    pub kind: RunTerminationKind,
    pub terminal_status: RunStatus,
    pub initiator: ActorRef,
    pub requested_at: Option<Timestamp>,
    pub effective_at: Timestamp,
    pub last_committed_event_id: EventId,
    pub last_checkpoint_ref: Option<CheckpointRef>,
    pub error_ref: Option<ErrorRef>,
    pub affected_call_refs: Vec<CallRef>,
    pub partial_artifact_refs: Vec<ArtifactRef>,
    pub external_side_effect_status: ExternalSideEffectStatus,
}

impl RunTermination {
    pub fn validate(&self) -> Result<(), RunTerminationError> {
        if !self.terminal_status.is_terminal() {
            return Err(RunTerminationError::NonTerminalStatus(self.terminal_status));
        }
        let status_matches_kind = match self.kind {
            RunTerminationKind::NormalCompletion => self.terminal_status == RunStatus::Completed,
            RunTerminationKind::UserRequestedStop => self.terminal_status == RunStatus::Cancelled,
            RunTerminationKind::BudgetExceeded => {
                self.terminal_status == RunStatus::BudgetExhausted
            }
            RunTerminationKind::DeadlineExceeded => {
                self.terminal_status == RunStatus::DeadlineExhausted
            }
            RunTerminationKind::RuntimeFailure
            | RunTerminationKind::DependencyLost
            | RunTerminationKind::Superseded => {
                matches!(self.terminal_status, RunStatus::Failed | RunStatus::Aborted)
            }
            RunTerminationKind::ModelFailure
            | RunTerminationKind::ToolFailure
            | RunTerminationKind::PolicyDenied
            | RunTerminationKind::InteractionExpired
            | RunTerminationKind::ProvenanceRejected => self.terminal_status == RunStatus::Failed,
        };
        if !status_matches_kind {
            return Err(RunTerminationError::KindStatusMismatch {
                kind: self.kind,
                status: self.terminal_status,
            });
        }
        if self.kind == RunTerminationKind::NormalCompletion
            && self.external_side_effect_status.outcome_unknown()
        {
            return Err(RunTerminationError::NormalCompletionWithUnknownEffect);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTerminationError {
    #[error("run termination uses non-terminal status {0:?}")]
    NonTerminalStatus(RunStatus),
    #[error("run termination kind {kind:?} does not match status {status:?}")]
    KindStatusMismatch {
        kind: RunTerminationKind,
        status: RunStatus,
    },
    #[error("normal completion cannot retain an unknown external side effect")]
    NormalCompletionWithUnknownEffect,
}
