use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use arcwise_contracts::{
    PermissionAccess, PermissionRisk, PermissionScopeKind, PermissionTarget,
    PermissionTargetSource, Sha256Digest, ToolDescriptor, ToolEffectClass, ToolFailure,
    ToolOutcomeQueryFailure, ToolOutcomeQueryOutput, ToolOutcomeQueryRequest,
    ToolOutcomeQuerySupport, ToolOutput, ToolPermissionRequirement, ToolPermissionScope,
    ToolRequest,
};
use arcwise_providers::CancellationToken;
use thiserror::Error;

pub trait ToolExecutor: Send + Sync {
    fn descriptor(&self) -> ToolDescriptor;
    fn execute(
        &self,
        request: &ToolRequest,
        cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure>;

    fn query_outcome(
        &self,
        request: &ToolOutcomeQueryRequest,
        cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure>;
}

struct RegisteredTool {
    descriptor: ToolDescriptor,
    validator: jsonschema::Validator,
    executor: Arc<dyn ToolExecutor>,
}

pub struct ToolRegistry {
    tools: BTreeMap<String, RegisteredTool>,
}

impl ToolRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tools: BTreeMap::new(),
        }
    }

    pub fn register<T: ToolExecutor + 'static>(
        &mut self,
        executor: Arc<T>,
    ) -> Result<(), ToolRegistryError> {
        let descriptor = executor.descriptor();
        validate_tool_name(&descriptor.name)?;
        if descriptor.outcome_query_support == ToolOutcomeQuerySupport::OperationStatus
            && !matches!(
                descriptor.effect_class,
                ToolEffectClass::IdempotentExternalMutation
                    | ToolEffectClass::NonIdempotentExternalMutation
            )
        {
            return Err(ToolRegistryError::InvalidOutcomeQueryDeclaration);
        }
        if self.tools.contains_key(&descriptor.name) {
            return Err(ToolRegistryError::DuplicateTool(descriptor.name));
        }
        validate_permission_requirements(&descriptor.permission_requirements)?;
        let validator = jsonschema::validator_for(&descriptor.argument_schema)
            .map_err(|error| ToolRegistryError::InvalidSchema(error.to_string()))?;
        self.tools.insert(
            descriptor.name.clone(),
            RegisteredTool {
                descriptor,
                validator,
                executor,
            },
        );
        Ok(())
    }

    pub fn resolve(
        &self,
        tool_name: &str,
        arguments: &serde_json::Value,
    ) -> Result<ToolDescriptor, ToolDispatchError> {
        let registered = self
            .tools
            .get(tool_name)
            .ok_or_else(|| ToolDispatchError::UnknownTool(tool_name.to_owned()))?;
        registered
            .validator
            .validate(arguments)
            .map_err(|_| ToolDispatchError::ArgumentsInvalid)?;
        Ok(registered.descriptor.clone())
    }

    pub fn resolve_permission_scope(
        &self,
        tool_name: &str,
        arguments: &serde_json::Value,
    ) -> Result<(ToolDescriptor, ToolPermissionScope), ToolDispatchError> {
        let descriptor = self.resolve(tool_name, arguments)?;
        let encoded =
            serde_json::to_vec(arguments).map_err(|_| ToolDispatchError::ArgumentsInvalid)?;
        let mut targets = vec![PermissionTarget {
            kind: PermissionScopeKind::Tool,
            access: PermissionAccess::Invoke,
            value: descriptor.name.clone(),
            purpose: "invoke_tool".to_owned(),
            risk: if descriptor.effect_class == ToolEffectClass::NonIdempotentExternalMutation {
                PermissionRisk::HighImpact
            } else {
                PermissionRisk::Standard
            },
        }];
        for requirement in &descriptor.permission_requirements {
            let values = permission_target_values(arguments, &requirement.target)?;
            for value in values {
                let target = PermissionTarget {
                    kind: requirement.kind,
                    access: requirement.access,
                    value,
                    purpose: requirement.purpose.clone(),
                    risk: requirement.risk,
                };
                if targets.iter().any(|existing| {
                    existing.kind == target.kind
                        && existing.access == target.access
                        && existing.value == target.value
                }) {
                    return Err(ToolDispatchError::PermissionTargetInvalid);
                }
                targets.push(target);
            }
        }
        Ok((
            descriptor.clone(),
            ToolPermissionScope {
                tool_name: descriptor.name,
                effect_class: descriptor.effect_class,
                argument_hash: Sha256Digest::hash_bytes(&encoded),
                targets,
            },
        ))
    }

    pub fn execute(
        &self,
        request: &ToolRequest,
        cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolDispatchError> {
        let registered = self
            .tools
            .get(&request.tool_name)
            .ok_or_else(|| ToolDispatchError::UnknownTool(request.tool_name.clone()))?;
        registered
            .validator
            .validate(&request.arguments)
            .map_err(|_| ToolDispatchError::ArgumentsInvalid)?;
        let encoded = serde_json::to_vec(&request.arguments)
            .map_err(|_| ToolDispatchError::ArgumentsInvalid)?;
        if Sha256Digest::hash_bytes(&encoded) != request.argument_hash {
            return Err(ToolDispatchError::ArgumentHashMismatch);
        }
        registered
            .executor
            .execute(request, cancellation)
            .map_err(ToolDispatchError::Execution)
    }

    pub fn query_outcome(
        &self,
        request: &ToolOutcomeQueryRequest,
        timeout: Duration,
        cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryDispatchError> {
        let registered = self
            .tools
            .get(&request.tool_name)
            .ok_or_else(|| ToolOutcomeQueryDispatchError::UnknownTool(request.tool_name.clone()))?;
        if registered.descriptor.outcome_query_support != ToolOutcomeQuerySupport::OperationStatus {
            return Err(ToolOutcomeQueryDispatchError::Unsupported(
                request.tool_name.clone(),
            ));
        }
        if timeout.is_zero()
            || request.timeout_millis
                != u64::try_from(timeout.as_millis())
                    .map_err(|_| ToolOutcomeQueryDispatchError::InvalidTimeout)?
        {
            return Err(ToolOutcomeQueryDispatchError::InvalidTimeout);
        }

        let executor = registered.executor.clone();
        let request = request.clone();
        let worker_cancellation = cancellation.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("arcwise-tool-outcome-query".to_owned())
            .spawn(move || {
                let result = executor.query_outcome(&request, &worker_cancellation);
                let _ignored = sender.send(result);
            })
            .map_err(|_| ToolOutcomeQueryDispatchError::WorkerStartFailed)?;
        match receiver.recv_timeout(timeout) {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(failure)) => Err(ToolOutcomeQueryDispatchError::Query(failure)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                cancellation.cancel();
                Err(ToolOutcomeQueryDispatchError::TimedOut)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(ToolOutcomeQueryDispatchError::WorkerDisconnected)
            }
        }
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ToolRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ToolRegistry")
            .field("tool_names", &self.tools.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Debug)]
pub struct ScriptedTool {
    descriptor: ToolDescriptor,
    responses: Mutex<VecDeque<Result<ToolOutput, ToolFailure>>>,
    request_count: AtomicUsize,
}

impl ScriptedTool {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        argument_schema: serde_json::Value,
        effect_class: ToolEffectClass,
        responses: Vec<Result<ToolOutput, ToolFailure>>,
    ) -> Self {
        Self {
            descriptor: ToolDescriptor {
                name: name.into(),
                argument_schema,
                effect_class,
                outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
                permission_requirements: Vec::new(),
            },
            responses: Mutex::new(responses.into()),
            request_count: AtomicUsize::new(0),
        }
    }

    #[must_use]
    pub fn with_permission_requirements(
        mut self,
        permission_requirements: Vec<ToolPermissionRequirement>,
    ) -> Self {
        self.descriptor.permission_requirements = permission_requirements;
        self
    }

    #[must_use]
    pub fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }
}

impl ToolExecutor for ScriptedTool {
    fn descriptor(&self) -> ToolDescriptor {
        self.descriptor.clone()
    }

    fn execute(
        &self,
        _request: &ToolRequest,
        cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        if cancellation.is_cancelled() {
            return Err(ToolFailure {
                stable_code: "TOOL_CANCELLED_BEFORE_DISPATCH".to_owned(),
                safe_summary: "tool request was cancelled before dispatch".to_owned(),
                external_effect_state: arcwise_contracts::ExternalEffectState::NotDispatched,
                retryable: false,
            });
        }
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let mut responses = self.responses.lock().map_err(|_| ToolFailure {
            stable_code: "TOOL_STATE_CORRUPT".to_owned(),
            safe_summary: "tool state is unavailable".to_owned(),
            external_effect_state: arcwise_contracts::ExternalEffectState::OutcomeUnknown,
            retryable: false,
        })?;
        responses.pop_front().unwrap_or_else(|| {
            Err(ToolFailure {
                stable_code: "TOOL_SCRIPT_EXHAUSTED".to_owned(),
                safe_summary: "tool has no configured result".to_owned(),
                external_effect_state: arcwise_contracts::ExternalEffectState::NotDispatched,
                retryable: false,
            })
        })
    }

    fn query_outcome(
        &self,
        _request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        Err(ToolOutcomeQueryFailure {
            stable_code: "TOOL_OUTCOME_QUERY_UNSUPPORTED".to_owned(),
            safe_summary: "tool does not support operation status queries".to_owned(),
            retryable: false,
        })
    }
}

fn validate_tool_name(name: &str) -> Result<(), ToolRegistryError> {
    if name.is_empty()
        || name.len() > 128
        || name
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(ToolRegistryError::InvalidToolName);
    }
    Ok(())
}

fn validate_permission_requirements(
    requirements: &[ToolPermissionRequirement],
) -> Result<(), ToolRegistryError> {
    for (index, requirement) in requirements.iter().enumerate() {
        let kind_and_access_match = matches!(
            (requirement.kind, requirement.access),
            (
                PermissionScopeKind::File,
                PermissionAccess::Read | PermissionAccess::Write
            ) | (PermissionScopeKind::Network, PermissionAccess::Connect)
                | (
                    PermissionScopeKind::ThreadContext,
                    PermissionAccess::Read | PermissionAccess::Write
                )
                | (PermissionScopeKind::Sandbox, PermissionAccess::Execute)
        );
        let target_is_valid = match &requirement.target {
            PermissionTargetSource::Literal { value } => valid_permission_text(value),
            PermissionTargetSource::Argument { json_pointer } => {
                json_pointer.starts_with('/') && valid_permission_text(json_pointer)
            }
        };
        if !kind_and_access_match
            || !target_is_valid
            || !valid_permission_text(&requirement.purpose)
            || requirements[..index].iter().any(|prior| {
                prior.kind == requirement.kind
                    && prior.access == requirement.access
                    && prior.target == requirement.target
            })
        {
            return Err(ToolRegistryError::InvalidPermissionRequirement);
        }
    }
    Ok(())
}

fn permission_target_values(
    arguments: &serde_json::Value,
    source: &PermissionTargetSource,
) -> Result<Vec<String>, ToolDispatchError> {
    let value = match source {
        PermissionTargetSource::Literal { value } => {
            return valid_permission_text(value)
                .then(|| vec![value.clone()])
                .ok_or(ToolDispatchError::PermissionTargetInvalid);
        }
        PermissionTargetSource::Argument { json_pointer } => arguments
            .pointer(json_pointer)
            .ok_or(ToolDispatchError::PermissionTargetInvalid)?,
    };
    match value {
        serde_json::Value::String(value) if valid_permission_text(value) => Ok(vec![value.clone()]),
        serde_json::Value::Array(values) if !values.is_empty() => values
            .iter()
            .map(|value| match value {
                serde_json::Value::String(value) if valid_permission_text(value) => {
                    Ok(value.clone())
                }
                _ => Err(ToolDispatchError::PermissionTargetInvalid),
            })
            .collect(),
        _ => Err(ToolDispatchError::PermissionTargetInvalid),
    }
}

fn valid_permission_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ToolRegistryError {
    #[error("tool name is invalid")]
    InvalidToolName,
    #[error("tool {0} is already registered")]
    DuplicateTool(String),
    #[error("tool argument schema is invalid: {0}")]
    InvalidSchema(String),
    #[error("operation-status queries are only valid for external mutation tools")]
    InvalidOutcomeQueryDeclaration,
    #[error("tool permission requirement is invalid")]
    InvalidPermissionRequirement,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ToolDispatchError {
    #[error("tool {0} is not registered")]
    UnknownTool(String),
    #[error("tool arguments do not match the registered schema")]
    ArgumentsInvalid,
    #[error("tool permission target is missing, empty, duplicated, or not text")]
    PermissionTargetInvalid,
    #[error("tool argument hash does not match the validated request")]
    ArgumentHashMismatch,
    #[error("tool execution failed: {0:?}")]
    Execution(ToolFailure),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ToolOutcomeQueryDispatchError {
    #[error("tool {0} is not registered")]
    UnknownTool(String),
    #[error("tool {0} does not support operation status queries")]
    Unsupported(String),
    #[error("tool outcome query timeout is invalid")]
    InvalidTimeout,
    #[error("tool outcome query worker could not start")]
    WorkerStartFailed,
    #[error("tool outcome query timed out")]
    TimedOut,
    #[error("tool outcome query worker disconnected")]
    WorkerDisconnected,
    #[error("tool outcome query failed: {0:?}")]
    Query(ToolOutcomeQueryFailure),
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcwise_contracts::{
        CallRef, ExternalOperationRef, RunId, Sha256Digest, ToolOutcomeQueryStatus,
    };

    #[derive(Debug)]
    struct BlockingQueryTool;

    impl ToolExecutor for BlockingQueryTool {
        fn descriptor(&self) -> ToolDescriptor {
            ToolDescriptor {
                name: "external.blocking_query".to_owned(),
                argument_schema: serde_json::json!({"type": "object"}),
                effect_class: ToolEffectClass::IdempotentExternalMutation,
                outcome_query_support: ToolOutcomeQuerySupport::OperationStatus,
                permission_requirements: Vec::new(),
            }
        }

        fn execute(
            &self,
            _request: &ToolRequest,
            _cancellation: &CancellationToken,
        ) -> Result<ToolOutput, ToolFailure> {
            Err(ToolFailure {
                stable_code: "NOT_USED".to_owned(),
                safe_summary: "execution is not used by this test".to_owned(),
                external_effect_state: arcwise_contracts::ExternalEffectState::NotDispatched,
                retryable: false,
            })
        }

        fn query_outcome(
            &self,
            _request: &ToolOutcomeQueryRequest,
            cancellation: &CancellationToken,
        ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
            cancellation
                .wait_cancelled()
                .map_err(|_| ToolOutcomeQueryFailure {
                    stable_code: "CANCELLATION_STATE_CORRUPT".to_owned(),
                    safe_summary: "query cancellation state is unavailable".to_owned(),
                    retryable: false,
                })?;
            Ok(ToolOutcomeQueryOutput {
                status: ToolOutcomeQueryStatus::Pending,
                content: serde_json::json!({"status": "late"}),
            })
        }
    }

    #[test]
    fn operation_status_query_enforces_the_runtime_timeout() {
        let mut registry = ToolRegistry::new();
        let registration = registry.register(Arc::new(BlockingQueryTool));
        assert!(registration.is_ok(), "test tool registration failed");
        let request = ToolOutcomeQueryRequest {
            query_call_ref: CallRef::generate(),
            original_call_ref: CallRef::generate(),
            run_id: RunId::generate(),
            snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
            tool_name: "external.blocking_query".to_owned(),
            operation_ref: ExternalOperationRef::generate(),
            timeout_millis: 10,
        };
        let cancellation = CancellationToken::new();
        let result = registry.query_outcome(&request, Duration::from_millis(10), &cancellation);
        assert_eq!(result, Err(ToolOutcomeQueryDispatchError::TimedOut));
    }
}
