#![forbid(unsafe_code)]

use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use arcwise_contracts::{
    ModelDirective, ModelFailure, ModelInputRole, ModelRequest, ModelResponse, ModelUsage,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct CancellationToken {
    state: Arc<CancellationState>,
}

#[derive(Debug)]
struct CancellationState {
    cancelled: AtomicBool,
    wait_lock: Mutex<()>,
    changed: Condvar,
}

impl CancellationToken {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(CancellationState {
                cancelled: AtomicBool::new(false),
                wait_lock: Mutex::new(()),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::SeqCst);
        self.state.changed.notify_all();
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::SeqCst)
    }

    pub fn wait_cancelled(&self) -> Result<(), CancellationWaitError> {
        let mut guard = self
            .state
            .wait_lock
            .lock()
            .map_err(|_| CancellationWaitError::StateCorrupt)?;
        while !self.is_cancelled() {
            guard = self
                .state
                .changed
                .wait(guard)
                .map_err(|_| CancellationWaitError::StateCorrupt)?;
        }
        Ok(())
    }
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum CancellationWaitError {
    #[error("cancellation state is corrupt")]
    StateCorrupt,
}

pub trait ModelProvider: Send + Sync {
    fn complete(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure>;
}

#[derive(Clone)]
pub struct OpenAiCompatibleConfig {
    pub endpoint: String,
    pub api_key: Option<String>,
    pub model: String,
    pub request_timeout: Duration,
}

impl fmt::Debug for OpenAiCompatibleConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenAiCompatibleConfig")
            .field("endpoint", &self.endpoint)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("model", &self.model)
            .field("request_timeout", &self.request_timeout)
            .finish()
    }
}

#[derive(Clone)]
pub struct OpenAiCompatibleProvider {
    client: reqwest::blocking::Client,
    endpoint: reqwest::Url,
    api_key: Option<String>,
    model: String,
}

impl OpenAiCompatibleProvider {
    pub fn new(config: OpenAiCompatibleConfig) -> Result<Self, OpenAiCompatibleConfigError> {
        let endpoint = reqwest::Url::parse(&config.endpoint)
            .map_err(|_| OpenAiCompatibleConfigError::InvalidEndpoint)?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err(OpenAiCompatibleConfigError::InvalidEndpoint);
        }
        if config.model.is_empty() || config.model.chars().any(char::is_control) {
            return Err(OpenAiCompatibleConfigError::InvalidModel);
        }
        if config.api_key.as_ref().is_some_and(String::is_empty) {
            return Err(OpenAiCompatibleConfigError::InvalidApiKey);
        }
        if config.request_timeout.is_zero() {
            return Err(OpenAiCompatibleConfigError::InvalidTimeout);
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(config.request_timeout)
            .build()
            .map_err(|error| OpenAiCompatibleConfigError::ClientBuild(error.to_string()))?;
        Ok(Self {
            client,
            endpoint,
            api_key: config.api_key,
            model: config.model,
        })
    }
}

impl fmt::Debug for OpenAiCompatibleProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenAiCompatibleProvider")
            .field("endpoint", &self.endpoint)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("model", &self.model)
            .finish()
    }
}

impl ModelProvider for OpenAiCompatibleProvider {
    fn complete(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(cancelled_before_dispatch());
        }
        let payload = OpenAiRequest {
            model: self.model.clone(),
            stream: false,
            messages: request
                .inputs
                .iter()
                .map(|input| OpenAiMessage {
                    role: match input.role {
                        ModelInputRole::System => "system",
                        ModelInputRole::User => "user",
                        ModelInputRole::Assistant => "assistant",
                        ModelInputRole::Tool => "tool",
                    },
                    content: input.content.clone(),
                })
                .collect(),
        };
        let client = self.client.clone();
        let endpoint = self.endpoint.clone();
        let api_key = self.api_key.clone();
        let (result_sender, result_receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcwise-model-http".to_owned())
            .spawn(move || {
                let result = send_openai_request(&client, endpoint, api_key.as_deref(), &payload);
                let _ignored = result_sender.send(result);
            })
            .map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_WORKER_START_FAILED".to_owned(),
                safe_summary: "model request worker could not start".to_owned(),
                retryable: false,
            })?;

        loop {
            if cancellation.is_cancelled() {
                return Err(ModelFailure {
                    provider_request_id: None,
                    stable_code: "MODEL_CANCELLED".to_owned(),
                    safe_summary: "model request was cancelled".to_owned(),
                    retryable: false,
                });
            }
            match result_receiver.recv_timeout(Duration::from_millis(20)) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(ModelFailure {
                        provider_request_id: None,
                        stable_code: "MODEL_WORKER_DISCONNECTED".to_owned(),
                        safe_summary: "model request worker disconnected".to_owned(),
                        retryable: false,
                    });
                }
            }
        }
    }
}

fn send_openai_request(
    client: &reqwest::blocking::Client,
    endpoint: reqwest::Url,
    api_key: Option<&str>,
    payload: &OpenAiRequest,
) -> Result<ModelResponse, ModelFailure> {
    let mut request = client.post(endpoint).json(payload);
    if let Some(api_key) = api_key {
        request = request.bearer_auth(api_key);
    }
    let response = request.send().map_err(map_request_error)?;
    let header_request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let status = response.status();
    if !status.is_success() {
        return Err(ModelFailure {
            provider_request_id: header_request_id,
            stable_code: format!("MODEL_HTTP_{}", status.as_u16()),
            safe_summary: format!("model provider returned HTTP status {}", status.as_u16()),
            retryable: status.is_server_error() || status.as_u16() == 429,
        });
    }
    let response: OpenAiResponse = response.json().map_err(|_| ModelFailure {
        provider_request_id: header_request_id.clone(),
        stable_code: "MODEL_RESPONSE_INVALID_JSON".to_owned(),
        safe_summary: "model provider returned invalid JSON".to_owned(),
        retryable: false,
    })?;
    if response.choices.len() != 1 {
        return Err(ModelFailure {
            provider_request_id: nonempty(response.id).or(header_request_id),
            stable_code: "MODEL_RESPONSE_CHOICE_COUNT_INVALID".to_owned(),
            safe_summary: "model provider returned an invalid choice count".to_owned(),
            retryable: false,
        });
    }
    let choice = response
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| ModelFailure {
            provider_request_id: nonempty(response.id.clone()).or(header_request_id.clone()),
            stable_code: "MODEL_RESPONSE_CHOICE_MISSING".to_owned(),
            safe_summary: "model provider response has no choice".to_owned(),
            retryable: false,
        })?;
    let content = choice.message.content.ok_or_else(|| ModelFailure {
        provider_request_id: nonempty(response.id.clone()).or(header_request_id.clone()),
        stable_code: "MODEL_RESPONSE_CONTENT_MISSING".to_owned(),
        safe_summary: "model provider response has no text content".to_owned(),
        retryable: false,
    })?;
    let provider_request_id =
        nonempty(response.id)
            .or(header_request_id)
            .ok_or_else(|| ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_RESPONSE_REQUEST_ID_MISSING".to_owned(),
                safe_summary: "model provider response has no request identifier".to_owned(),
                retryable: false,
            })?;
    Ok(ModelResponse {
        provider_request_id,
        directive: ModelDirective::FinalText { content },
        usage: response
            .usage
            .map_or_else(ModelUsage::default, |usage| ModelUsage {
                input_tokens: usage.prompt_tokens,
                output_tokens: usage.completion_tokens,
            }),
    })
}

fn map_request_error(error: reqwest::Error) -> ModelFailure {
    let (stable_code, safe_summary, retryable) = if error.is_timeout() {
        ("MODEL_REQUEST_TIMEOUT", "model request timed out", true)
    } else if error.is_connect() {
        (
            "MODEL_CONNECTION_FAILED",
            "model provider connection failed",
            true,
        )
    } else {
        ("MODEL_REQUEST_FAILED", "model request failed", false)
    };
    ModelFailure {
        provider_request_id: None,
        stable_code: stable_code.to_owned(),
        safe_summary: safe_summary.to_owned(),
        retryable,
    }
}

fn cancelled_before_dispatch() -> ModelFailure {
    ModelFailure {
        provider_request_id: None,
        stable_code: "MODEL_CANCELLED_BEFORE_DISPATCH".to_owned(),
        safe_summary: "model request was cancelled before dispatch".to_owned(),
        retryable: false,
    }
}

fn nonempty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiRequest {
    model: String,
    stream: bool,
    messages: Vec<OpenAiMessage>,
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiMessage {
    role: &'static str,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponse {
    id: String,
    choices: Vec<OpenAiChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiResponseMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponseMessage {
    content: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct OpenAiUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum OpenAiCompatibleConfigError {
    #[error("model endpoint must be an absolute HTTP(S) URL")]
    InvalidEndpoint,
    #[error("model API key must not be empty")]
    InvalidApiKey,
    #[error("model name is invalid")]
    InvalidModel,
    #[error("model request timeout must be greater than zero")]
    InvalidTimeout,
    #[error("model HTTP client could not be constructed: {0}")]
    ClientBuild(String),
}

#[derive(Debug)]
pub struct ScriptedProvider {
    responses: Mutex<VecDeque<Result<ModelResponse, ModelFailure>>>,
    request_count: AtomicUsize,
}

impl ScriptedProvider {
    #[must_use]
    pub fn new(responses: Vec<Result<ModelResponse, ModelFailure>>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            request_count: AtomicUsize::new(0),
        }
    }

    #[must_use]
    pub fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }
}

impl ModelProvider for ScriptedProvider {
    fn complete(
        &self,
        _request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_CANCELLED_BEFORE_DISPATCH".to_owned(),
                safe_summary: "model request was cancelled before dispatch".to_owned(),
                retryable: false,
            });
        }
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let mut responses = self.responses.lock().map_err(|_| ModelFailure {
            provider_request_id: None,
            stable_code: "PROVIDER_STATE_CORRUPT".to_owned(),
            safe_summary: "provider state is unavailable".to_owned(),
            retryable: false,
        })?;
        responses.pop_front().unwrap_or_else(|| {
            Err(ModelFailure {
                provider_request_id: None,
                stable_code: "PROVIDER_SCRIPT_EXHAUSTED".to_owned(),
                safe_summary: "provider has no configured response".to_owned(),
                retryable: false,
            })
        })
    }
}
