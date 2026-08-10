#![forbid(unsafe_code)]

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    io::{BufRead, BufReader},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use arcwise_contracts::{
    ModelDirective, ModelFailure, ModelInputRole, ModelRequest, ModelResponse, ModelStreamEvent,
    ModelToolCall, ModelUsage,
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

    fn stream(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<Box<dyn ModelEventStream>, ModelFailure> {
        let response = self.complete(request, cancellation)?;
        Ok(Box::new(CompletedModelEventStream::new(response)))
    }
}

pub trait ModelEventStream: Send {
    fn next_event(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<Option<ModelStreamEvent>, ModelFailure>;
}

struct CompletedModelEventStream {
    events: VecDeque<ModelStreamEvent>,
}

impl CompletedModelEventStream {
    fn new(response: ModelResponse) -> Self {
        Self {
            events: VecDeque::from([
                ModelStreamEvent::Started {
                    provider_request_id: response.provider_request_id.clone(),
                },
                ModelStreamEvent::Completed { response },
            ]),
        }
    }
}

impl ModelEventStream for CompletedModelEventStream {
    fn next_event(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<Option<ModelStreamEvent>, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(cancelled_before_dispatch());
        }
        Ok(self.events.pop_front())
    }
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
            stream_options: None,
            messages: openai_messages(request)?,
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
                usage: ModelUsage::default(),
            })?;

        loop {
            if cancellation.is_cancelled() {
                return Err(ModelFailure {
                    provider_request_id: None,
                    stable_code: "MODEL_CANCELLED".to_owned(),
                    safe_summary: "model request was cancelled".to_owned(),
                    retryable: false,
                    usage: ModelUsage::default(),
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
                        usage: ModelUsage::default(),
                    });
                }
            }
        }
    }

    fn stream(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<Box<dyn ModelEventStream>, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(cancelled_before_dispatch());
        }
        let payload = OpenAiRequest {
            model: self.model.clone(),
            stream: true,
            stream_options: Some(OpenAiStreamOptions {
                include_usage: true,
            }),
            messages: openai_messages(request)?,
        };
        let client = self.client.clone();
        let endpoint = self.endpoint.clone();
        let api_key = self.api_key.clone();
        let (sender, receiver) = mpsc::sync_channel(16);
        std::thread::Builder::new()
            .name("arcwise-model-sse".to_owned())
            .spawn(move || {
                if let Err(failure) =
                    send_openai_stream(&client, endpoint, api_key.as_deref(), &payload, &sender)
                {
                    let _ignored = sender.send(Err(failure));
                }
            })
            .map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_WORKER_START_FAILED".to_owned(),
                safe_summary: "model stream worker could not start".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?;
        Ok(Box::new(ChannelModelEventStream {
            receiver,
            provider_request_id: None,
            terminal: false,
        }))
    }
}

struct ChannelModelEventStream {
    receiver: mpsc::Receiver<Result<ModelStreamEvent, ModelFailure>>,
    provider_request_id: Option<String>,
    terminal: bool,
}

impl ModelEventStream for ChannelModelEventStream {
    fn next_event(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<Option<ModelStreamEvent>, ModelFailure> {
        if self.terminal {
            return Ok(None);
        }
        loop {
            if cancellation.is_cancelled() {
                self.terminal = true;
                return Err(ModelFailure {
                    provider_request_id: self.provider_request_id.clone(),
                    stable_code: "MODEL_CANCELLED".to_owned(),
                    safe_summary: "model stream was cancelled".to_owned(),
                    retryable: false,
                    usage: ModelUsage::default(),
                });
            }
            match self.receiver.recv_timeout(Duration::from_millis(20)) {
                Ok(Ok(event)) => {
                    if let ModelStreamEvent::Started {
                        provider_request_id,
                    } = &event
                    {
                        self.provider_request_id = Some(provider_request_id.clone());
                    }
                    if matches!(event, ModelStreamEvent::Completed { .. }) {
                        self.terminal = true;
                    }
                    return Ok(Some(event));
                }
                Ok(Err(failure)) => {
                    self.terminal = true;
                    return Err(failure);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.terminal = true;
                    return Err(ModelFailure {
                        provider_request_id: self.provider_request_id.clone(),
                        stable_code: "MODEL_STREAM_WORKER_DISCONNECTED".to_owned(),
                        safe_summary: "model stream worker disconnected before completion"
                            .to_owned(),
                        retryable: true,
                        usage: ModelUsage::default(),
                    });
                }
            }
        }
    }
}

const MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;

fn send_openai_stream(
    client: &reqwest::blocking::Client,
    endpoint: reqwest::Url,
    api_key: Option<&str>,
    payload: &OpenAiRequest,
    sender: &mpsc::SyncSender<Result<ModelStreamEvent, ModelFailure>>,
) -> Result<(), ModelFailure> {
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
            usage: ModelUsage::default(),
        });
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    if !content_type.is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|media_type| media_type.trim() == "text/event-stream")
    }) {
        return Err(ModelFailure {
            provider_request_id: header_request_id,
            stable_code: "MODEL_STREAM_CONTENT_TYPE_INVALID".to_owned(),
            safe_summary: "model provider did not return an event stream".to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
        });
    }

    let mut reader = BufReader::new(response);
    let mut line = String::new();
    let mut data_lines = Vec::new();
    let mut state = OpenAiStreamState {
        provider_request_id: header_request_id,
        ..OpenAiStreamState::default()
    };
    loop {
        line.clear();
        let byte_count = reader
            .read_line(&mut line)
            .map_err(|error| map_stream_read_error(error, state.provider_request_id.clone()))?;
        if byte_count == 0 {
            if !data_lines.is_empty() {
                let data = data_lines.join("\n");
                if process_openai_sse_data(&data, &mut state, sender)? {
                    return Ok(());
                }
            }
            return Err(ModelFailure {
                provider_request_id: state.provider_request_id,
                stable_code: "MODEL_STREAM_ENDED_EARLY".to_owned(),
                safe_summary: "model stream ended before the terminal event".to_owned(),
                retryable: true,
                usage: ModelUsage::default(),
            });
        }
        if byte_count > MAX_SSE_EVENT_BYTES {
            return Err(ModelFailure {
                provider_request_id: state.provider_request_id,
                stable_code: "MODEL_STREAM_EVENT_TOO_LARGE".to_owned(),
                safe_summary: "model stream event exceeded the size limit".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            });
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if data_lines.is_empty() {
                continue;
            }
            let data = data_lines.join("\n");
            data_lines.clear();
            if process_openai_sse_data(&data, &mut state, sender)? {
                return Ok(());
            }
            continue;
        }
        if let Some(data) = trimmed.strip_prefix("data:") {
            let data = if let Some(stripped) = data.strip_prefix(' ') {
                stripped
            } else {
                data
            };
            let accumulated_size = data_lines
                .iter()
                .map(String::len)
                .sum::<usize>()
                .saturating_add(data_lines.len())
                .saturating_add(data.len());
            if accumulated_size > MAX_SSE_EVENT_BYTES {
                return Err(ModelFailure {
                    provider_request_id: state.provider_request_id,
                    stable_code: "MODEL_STREAM_EVENT_TOO_LARGE".to_owned(),
                    safe_summary: "model stream event exceeded the size limit".to_owned(),
                    retryable: false,
                    usage: ModelUsage::default(),
                });
            }
            data_lines.push(data.to_owned());
        }
    }
}

#[derive(Default)]
struct OpenAiStreamState {
    provider_request_id: Option<String>,
    started: bool,
    content: String,
    tool_calls: BTreeMap<u64, OpenAiStreamToolCallState>,
    usage: ModelUsage,
    finish_seen: bool,
}

#[derive(Default)]
struct OpenAiStreamToolCallState {
    id: Option<String>,
    name: Option<String>,
    arguments: String,
}

fn process_openai_sse_data(
    data: &str,
    state: &mut OpenAiStreamState,
    sender: &mpsc::SyncSender<Result<ModelStreamEvent, ModelFailure>>,
) -> Result<bool, ModelFailure> {
    if data == "[DONE]" {
        if !state.started || !state.finish_seen {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_TERMINAL_INVALID",
                "model stream ended without a valid finish reason",
            ));
        }
        let provider_request_id = state.provider_request_id.clone().ok_or_else(|| {
            stream_protocol_failure(
                state,
                "MODEL_STREAM_REQUEST_ID_MISSING",
                "model stream has no request identifier",
            )
        })?;
        let directive = finish_stream_directive(state)?;
        send_stream_event(
            sender,
            state.provider_request_id.clone(),
            ModelStreamEvent::Completed {
                response: ModelResponse {
                    provider_request_id,
                    directive,
                    usage: state.usage,
                },
            },
        )?;
        return Ok(true);
    }

    let chunk: OpenAiStreamChunk = serde_json::from_str(data).map_err(|_| {
        stream_protocol_failure(
            state,
            "MODEL_STREAM_EVENT_INVALID_JSON",
            "model provider returned an invalid stream event",
        )
    })?;
    if let Some(chunk_request_id) = chunk.id.and_then(nonempty) {
        if state
            .provider_request_id
            .as_ref()
            .is_some_and(|request_id| request_id != &chunk_request_id)
        {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_REQUEST_ID_CHANGED",
                "model stream changed its request identifier",
            ));
        }
        state.provider_request_id = Some(chunk_request_id);
    }
    if !state.started {
        let provider_request_id = state.provider_request_id.clone().ok_or_else(|| {
            stream_protocol_failure(
                state,
                "MODEL_STREAM_REQUEST_ID_MISSING",
                "model stream has no request identifier",
            )
        })?;
        send_stream_event(
            sender,
            state.provider_request_id.clone(),
            ModelStreamEvent::Started {
                provider_request_id,
            },
        )?;
        state.started = true;
    }
    if let Some(usage) = chunk.usage {
        state.usage = ModelUsage::tokens_known(usage.prompt_tokens, usage.completion_tokens);
    }
    if chunk.choices.len() > 1 {
        return Err(stream_protocol_failure(
            state,
            "MODEL_STREAM_CHOICE_COUNT_INVALID",
            "model stream returned more than one choice",
        ));
    }
    let Some(choice) = chunk.choices.into_iter().next() else {
        return Ok(false);
    };
    if state.finish_seen && (choice.delta.content.is_some() || !choice.delta.tool_calls.is_empty())
    {
        return Err(stream_protocol_failure(
            state,
            "MODEL_STREAM_DELTA_AFTER_FINISH",
            "model stream returned a delta after its finish reason",
        ));
    }
    if let Some(content) = choice.delta.content {
        if !state.tool_calls.is_empty() {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_DIRECTIVE_MIXED",
                "model stream mixed final text with Tool calls",
            ));
        }
        if !content.is_empty() {
            state.content.push_str(&content);
            send_stream_event(
                sender,
                state.provider_request_id.clone(),
                ModelStreamEvent::TextDelta { content },
            )?;
        }
    }
    if !choice.delta.tool_calls.is_empty() {
        if !state.content.is_empty() {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_DIRECTIVE_MIXED",
                "model stream mixed final text with Tool calls",
            ));
        }
        for delta in choice.delta.tool_calls {
            if delta.kind.as_deref().is_some_and(|kind| kind != "function") {
                return Err(stream_protocol_failure(
                    state,
                    "MODEL_STREAM_TOOL_CALL_INVALID",
                    "model stream returned an invalid Tool call type",
                ));
            }
            let call = state.tool_calls.entry(delta.index).or_default();
            if let Some(id) = delta.id {
                if id.is_empty() || call.id.as_ref().is_some_and(|current| current != &id) {
                    return Err(stream_protocol_failure(
                        state,
                        "MODEL_STREAM_TOOL_CALL_CHANGED",
                        "model stream changed a Tool call identifier",
                    ));
                }
                call.id = Some(id);
            }
            if let Some(function) = delta.function {
                if let Some(name) = function.name {
                    if name.is_empty() || call.name.as_ref().is_some_and(|current| current != &name)
                    {
                        return Err(stream_protocol_failure(
                            state,
                            "MODEL_STREAM_TOOL_CALL_CHANGED",
                            "model stream changed a Tool call name",
                        ));
                    }
                    call.name = Some(name);
                }
                if let Some(arguments) = function.arguments {
                    call.arguments.push_str(&arguments);
                }
            }
        }
    }
    if let Some(finish_reason) = choice.finish_reason {
        let valid_reason = if state.tool_calls.is_empty() {
            finish_reason == "stop" && !state.content.is_empty()
        } else {
            finish_reason == "tool_calls" && state.content.is_empty()
        };
        if state.finish_seen || !valid_reason {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_FINISH_REASON_INVALID",
                "model stream returned an unsupported finish reason",
            ));
        }
        state.finish_seen = true;
    }
    Ok(false)
}

fn finish_stream_directive(state: &OpenAiStreamState) -> Result<ModelDirective, ModelFailure> {
    if state.tool_calls.is_empty() {
        if state.content.is_empty() {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_DIRECTIVE_MISSING",
                "model stream completed without final text or Tool calls",
            ));
        }
        return Ok(ModelDirective::FinalText {
            content: state.content.clone(),
        });
    }

    let mut provider_call_ids = BTreeSet::new();
    let mut calls = Vec::with_capacity(state.tool_calls.len());
    for (expected_index, (index, call)) in state.tool_calls.iter().enumerate() {
        if *index != expected_index as u64 {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_TOOL_CALL_SEQUENCE_INVALID",
                "model stream Tool call indexes are not contiguous",
            ));
        }
        let id = call.id.clone().filter(|id| !id.is_empty()).ok_or_else(|| {
            stream_protocol_failure(
                state,
                "MODEL_STREAM_TOOL_CALL_INVALID",
                "model stream Tool call has no identifier",
            )
        })?;
        let name = call
            .name
            .clone()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                stream_protocol_failure(
                    state,
                    "MODEL_STREAM_TOOL_CALL_INVALID",
                    "model stream Tool call has no name",
                )
            })?;
        if !provider_call_ids.insert(id.clone()) {
            return Err(stream_protocol_failure(
                state,
                "MODEL_STREAM_TOOL_CALL_DUPLICATED",
                "model stream repeated a Tool call identifier",
            ));
        }
        let arguments = serde_json::from_str(&call.arguments).map_err(|_| {
            stream_protocol_failure(
                state,
                "MODEL_STREAM_TOOL_ARGUMENTS_INVALID",
                "model stream returned invalid Tool arguments",
            )
        })?;
        calls.push(ModelToolCall {
            provider_call_id: id,
            tool_name: name,
            arguments,
        });
    }
    Ok(ModelDirective::ToolCalls { calls })
}

fn send_stream_event(
    sender: &mpsc::SyncSender<Result<ModelStreamEvent, ModelFailure>>,
    provider_request_id: Option<String>,
    event: ModelStreamEvent,
) -> Result<(), ModelFailure> {
    sender.send(Ok(event)).map_err(|_| ModelFailure {
        provider_request_id,
        stable_code: "MODEL_STREAM_CONSUMER_DISCONNECTED".to_owned(),
        safe_summary: "model stream consumer disconnected".to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
    })
}

fn stream_protocol_failure(
    state: &OpenAiStreamState,
    stable_code: &str,
    safe_summary: &str,
) -> ModelFailure {
    ModelFailure {
        provider_request_id: state.provider_request_id.clone(),
        stable_code: stable_code.to_owned(),
        safe_summary: safe_summary.to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
    }
}

fn map_stream_read_error(
    error: std::io::Error,
    provider_request_id: Option<String>,
) -> ModelFailure {
    let (stable_code, safe_summary, retryable) = if matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        ("MODEL_STREAM_TIMEOUT", "model stream timed out", true)
    } else {
        (
            "MODEL_STREAM_READ_FAILED",
            "model stream could not be read",
            true,
        )
    };
    ModelFailure {
        provider_request_id,
        stable_code: stable_code.to_owned(),
        safe_summary: safe_summary.to_owned(),
        retryable,
        usage: ModelUsage::default(),
    }
}

fn openai_messages(request: &ModelRequest) -> Result<Vec<OpenAiMessage>, ModelFailure> {
    let mut messages: Vec<_> = request
        .inputs
        .iter()
        .map(|input| OpenAiMessage {
            role: match input.role {
                ModelInputRole::System => "system",
                ModelInputRole::User => "user",
                ModelInputRole::Assistant => "assistant",
                ModelInputRole::Tool => "tool",
            },
            content: Some(input.content.clone()),
            tool_calls: None,
            tool_call_id: None,
        })
        .collect();
    if request.tool_rounds.is_empty() {
        return Ok(messages);
    }

    let mut model_call_refs = BTreeSet::new();
    for round in &request.tool_rounds {
        if round.results.is_empty() || !model_call_refs.insert(round.model_call_ref.clone()) {
            return Err(invalid_tool_history());
        }
        let mut provider_call_ids = BTreeSet::new();
        let mut calls = Vec::with_capacity(round.results.len());
        for result in &round.results {
            if result.provider_call_id.is_empty()
                || result.tool_name.is_empty()
                || !provider_call_ids.insert(result.provider_call_id.clone())
                || arcwise_contracts::Sha256Digest::hash_bytes(result.content.as_bytes())
                    != result.content_hash
            {
                return Err(invalid_tool_history());
            }
            let arguments = serde_json::to_string(&result.arguments).map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_TOOL_ARGUMENTS_INVALID".to_owned(),
                safe_summary: "model request contains Tool arguments that cannot be encoded"
                    .to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?;
            calls.push(OpenAiRequestToolCall {
                id: result.provider_call_id.clone(),
                kind: "function",
                function: OpenAiRequestFunctionCall {
                    name: result.tool_name.clone(),
                    arguments,
                },
            });
        }
        messages.push(OpenAiMessage {
            role: "assistant",
            content: None,
            tool_calls: Some(calls),
            tool_call_id: None,
        });
        messages.extend(round.results.iter().map(|result| OpenAiMessage {
            role: "tool",
            content: Some(result.content.clone()),
            tool_calls: None,
            tool_call_id: Some(result.provider_call_id.clone()),
        }));
    }
    Ok(messages)
}

fn invalid_tool_history() -> ModelFailure {
    ModelFailure {
        provider_request_id: None,
        stable_code: "MODEL_TOOL_RESULT_INVALID".to_owned(),
        safe_summary: "model request contains an invalid Tool result history".to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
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
            usage: ModelUsage::default(),
        });
    }
    let response: OpenAiResponse = response.json().map_err(|_| ModelFailure {
        provider_request_id: header_request_id.clone(),
        stable_code: "MODEL_RESPONSE_INVALID_JSON".to_owned(),
        safe_summary: "model provider returned invalid JSON".to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
    })?;
    if response.choices.len() != 1 {
        return Err(ModelFailure {
            provider_request_id: nonempty(response.id).or(header_request_id),
            stable_code: "MODEL_RESPONSE_CHOICE_COUNT_INVALID".to_owned(),
            safe_summary: "model provider returned an invalid choice count".to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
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
            usage: ModelUsage::default(),
        })?;
    let provider_request_id =
        nonempty(response.id)
            .or(header_request_id)
            .ok_or_else(|| ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_RESPONSE_REQUEST_ID_MISSING".to_owned(),
                safe_summary: "model provider response has no request identifier".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?;
    let directive = map_openai_response_message(choice.message, &provider_request_id)?;
    Ok(ModelResponse {
        provider_request_id,
        directive,
        usage: response.usage.map_or_else(ModelUsage::default, |usage| {
            ModelUsage::tokens_known(usage.prompt_tokens, usage.completion_tokens)
        }),
    })
}

fn map_openai_response_message(
    message: OpenAiResponseMessage,
    provider_request_id: &str,
) -> Result<ModelDirective, ModelFailure> {
    let content = message.content.filter(|content| !content.is_empty());
    if content.is_some() && !message.tool_calls.is_empty() {
        return Err(model_response_protocol_failure(
            provider_request_id,
            "MODEL_RESPONSE_DIRECTIVE_MIXED",
            "model provider mixed final text with Tool calls",
        ));
    }
    if let Some(content) = content {
        return Ok(ModelDirective::FinalText { content });
    }
    if message.tool_calls.is_empty() {
        return Err(model_response_protocol_failure(
            provider_request_id,
            "MODEL_RESPONSE_DIRECTIVE_MISSING",
            "model provider response has neither final text nor Tool calls",
        ));
    }
    let mut provider_call_ids = BTreeSet::new();
    let mut calls = Vec::with_capacity(message.tool_calls.len());
    for call in message.tool_calls {
        if call.kind != "function"
            || call.id.is_empty()
            || call.function.name.is_empty()
            || !provider_call_ids.insert(call.id.clone())
        {
            return Err(model_response_protocol_failure(
                provider_request_id,
                "MODEL_RESPONSE_TOOL_CALL_INVALID",
                "model provider returned an invalid Tool call",
            ));
        }
        let arguments = serde_json::from_str(&call.function.arguments).map_err(|_| {
            model_response_protocol_failure(
                provider_request_id,
                "MODEL_RESPONSE_TOOL_ARGUMENTS_INVALID",
                "model provider returned invalid Tool arguments",
            )
        })?;
        calls.push(ModelToolCall {
            provider_call_id: call.id,
            tool_name: call.function.name,
            arguments,
        });
    }
    Ok(ModelDirective::ToolCalls { calls })
}

fn model_response_protocol_failure(
    provider_request_id: &str,
    stable_code: &str,
    safe_summary: &str,
) -> ModelFailure {
    ModelFailure {
        provider_request_id: Some(provider_request_id.to_owned()),
        stable_code: stable_code.to_owned(),
        safe_summary: safe_summary.to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
    }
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
        usage: ModelUsage::default(),
    }
}

fn cancelled_before_dispatch() -> ModelFailure {
    ModelFailure {
        provider_request_id: None,
        stable_code: "MODEL_CANCELLED_BEFORE_DISPATCH".to_owned(),
        safe_summary: "model request was cancelled before dispatch".to_owned(),
        retryable: false,
        usage: ModelUsage::default(),
    }
}

fn nonempty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiRequest {
    model: String,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<OpenAiStreamOptions>,
    messages: Vec<OpenAiMessage>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct OpenAiStreamOptions {
    include_usage: bool,
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiMessage {
    role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OpenAiRequestToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiRequestToolCall {
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    function: OpenAiRequestFunctionCall,
}

#[derive(Clone, Debug, Serialize)]
struct OpenAiRequestFunctionCall {
    name: String,
    arguments: String,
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
    #[serde(default)]
    tool_calls: Vec<OpenAiResponseToolCall>,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponseToolCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: OpenAiResponseFunctionCall,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponseFunctionCall {
    name: String,
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamChunk {
    id: Option<String>,
    #[serde(default)]
    choices: Vec<OpenAiStreamChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamChoice {
    delta: OpenAiStreamDelta,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamDelta {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<OpenAiStreamToolCallDelta>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamToolCallDelta {
    index: u64,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Option<OpenAiStreamFunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamFunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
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
    invocations: Mutex<VecDeque<ScriptedInvocation>>,
    requests: Mutex<Vec<ModelRequest>>,
    request_count: AtomicUsize,
}

#[derive(Debug)]
enum ScriptedInvocation {
    Complete(Result<ModelResponse, ModelFailure>),
    Stream(Vec<Result<ModelStreamEvent, ModelFailure>>),
}

#[derive(Debug)]
struct ScriptedModelEventStream {
    events: VecDeque<Result<ModelStreamEvent, ModelFailure>>,
}

impl ModelEventStream for ScriptedModelEventStream {
    fn next_event(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<Option<ModelStreamEvent>, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(cancelled_before_dispatch());
        }
        self.events.pop_front().transpose()
    }
}

impl ScriptedProvider {
    #[must_use]
    pub fn new(responses: Vec<Result<ModelResponse, ModelFailure>>) -> Self {
        Self {
            invocations: Mutex::new(
                responses
                    .into_iter()
                    .map(ScriptedInvocation::Complete)
                    .collect(),
            ),
            requests: Mutex::new(Vec::new()),
            request_count: AtomicUsize::new(0),
        }
    }

    #[must_use]
    pub fn new_streams(streams: Vec<Vec<Result<ModelStreamEvent, ModelFailure>>>) -> Self {
        Self {
            invocations: Mutex::new(
                streams
                    .into_iter()
                    .map(ScriptedInvocation::Stream)
                    .collect(),
            ),
            requests: Mutex::new(Vec::new()),
            request_count: AtomicUsize::new(0),
        }
    }

    #[must_use]
    pub fn request_count(&self) -> usize {
        self.request_count.load(Ordering::Relaxed)
    }

    pub fn recorded_requests(&self) -> Result<Vec<ModelRequest>, ModelFailure> {
        self.requests
            .lock()
            .map(|requests| requests.clone())
            .map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "PROVIDER_STATE_CORRUPT".to_owned(),
                safe_summary: "scripted provider request history is unavailable".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })
    }
}

impl ModelProvider for ScriptedProvider {
    fn complete(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(ModelFailure {
                provider_request_id: None,
                stable_code: "MODEL_CANCELLED_BEFORE_DISPATCH".to_owned(),
                safe_summary: "model request was cancelled before dispatch".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            });
        }
        self.record_request(request)?;
        self.request_count.fetch_add(1, Ordering::Relaxed);
        let invocation = self.next_invocation()?;
        match invocation {
            ScriptedInvocation::Complete(response) => response,
            ScriptedInvocation::Stream(_) => Err(ModelFailure {
                provider_request_id: None,
                stable_code: "PROVIDER_STREAM_REQUIRES_STREAM_API".to_owned(),
                safe_summary: "scripted stream must be consumed through the stream API".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            }),
        }
    }

    fn stream(
        &self,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<Box<dyn ModelEventStream>, ModelFailure> {
        if cancellation.is_cancelled() {
            return Err(cancelled_before_dispatch());
        }
        self.record_request(request)?;
        self.request_count.fetch_add(1, Ordering::Relaxed);
        match self.next_invocation()? {
            ScriptedInvocation::Complete(response) => {
                response.map(|response| Box::new(CompletedModelEventStream::new(response)) as _)
            }
            ScriptedInvocation::Stream(events) => Ok(Box::new(ScriptedModelEventStream {
                events: events.into(),
            })),
        }
    }
}

impl ScriptedProvider {
    fn record_request(&self, request: &ModelRequest) -> Result<(), ModelFailure> {
        self.requests
            .lock()
            .map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "PROVIDER_STATE_CORRUPT".to_owned(),
                safe_summary: "scripted provider request history is unavailable".to_owned(),
                retryable: false,
                usage: ModelUsage::default(),
            })?
            .push(request.clone());
        Ok(())
    }

    fn next_invocation(&self) -> Result<ScriptedInvocation, ModelFailure> {
        let mut invocations = self.invocations.lock().map_err(|_| ModelFailure {
            provider_request_id: None,
            stable_code: "PROVIDER_STATE_CORRUPT".to_owned(),
            safe_summary: "provider state is unavailable".to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
        })?;
        invocations.pop_front().ok_or_else(|| ModelFailure {
            provider_request_id: None,
            stable_code: "PROVIDER_SCRIPT_EXHAUSTED".to_owned(),
            safe_summary: "provider has no configured response".to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
        })
    }
}
