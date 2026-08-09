use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use arcwise_contracts::{
    Sha256Digest, ToolDescriptor, ToolEffectClass, ToolFailure, ToolOutput, ToolRequest,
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
