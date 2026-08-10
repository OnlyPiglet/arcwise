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
    Sha256Digest, ToolDescriptor, ToolEffectClass, ToolFailure, ToolOutcomeQueryFailure,
    ToolOutcomeQueryOutput, ToolOutcomeQueryRequest, ToolOutcomeQuerySupport, ToolOutput,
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
            },
            responses: Mutex::new(responses.into()),
            request_count: AtomicUsize::new(0),
        }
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
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ToolDispatchError {
    #[error("tool {0} is not registered")]
    UnknownTool(String),
    #[error("tool arguments do not match the registered schema")]
    ArgumentsInvalid,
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
