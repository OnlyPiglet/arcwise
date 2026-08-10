use arcwise_contracts::{
    CallRef, PermissionDecision, PermissionScopeKind, RunId, ToolDescriptor, ToolPermissionScope,
    TurnId,
};
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct ToolPermissionRequest {
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub call_ref: CallRef,
    pub descriptor: ToolDescriptor,
    pub permission_scope: ToolPermissionScope,
}

pub trait ToolPermissionPolicy: std::fmt::Debug + Send + Sync {
    fn decide(
        &self,
        request: &ToolPermissionRequest,
    ) -> Result<PermissionDecision, ToolPermissionPolicyError>;
}

#[derive(Debug, Default)]
pub struct DefaultToolPermissionPolicy;

impl ToolPermissionPolicy for DefaultToolPermissionPolicy {
    fn decide(
        &self,
        request: &ToolPermissionRequest,
    ) -> Result<PermissionDecision, ToolPermissionPolicyError> {
        let has_resource_scope = request
            .permission_scope
            .targets
            .iter()
            .any(|target| target.kind != PermissionScopeKind::Tool);
        Ok(match request.descriptor.effect_class {
            arcwise_contracts::ToolEffectClass::ReadOnly if !has_resource_scope => {
                PermissionDecision::Allow
            }
            arcwise_contracts::ToolEffectClass::ReadOnly => PermissionDecision::Ask,
            arcwise_contracts::ToolEffectClass::LocalMutation
            | arcwise_contracts::ToolEffectClass::IdempotentExternalMutation
            | arcwise_contracts::ToolEffectClass::NonIdempotentExternalMutation => {
                PermissionDecision::Ask
            }
        })
    }
}

#[derive(Debug)]
pub struct StaticToolPermissionPolicy {
    decision: PermissionDecision,
}

impl StaticToolPermissionPolicy {
    #[must_use]
    pub const fn new(decision: PermissionDecision) -> Self {
        Self { decision }
    }
}

impl ToolPermissionPolicy for StaticToolPermissionPolicy {
    fn decide(
        &self,
        _request: &ToolPermissionRequest,
    ) -> Result<PermissionDecision, ToolPermissionPolicyError> {
        Ok(self.decision)
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ToolPermissionPolicyError {
    #[error("tool permission policy failed: {0}")]
    EvaluationFailed(String),
}
