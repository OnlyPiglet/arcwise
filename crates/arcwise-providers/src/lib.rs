#![forbid(unsafe_code)]

use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use arcwise_contracts::{ModelFailure, ModelRequest, ModelResponse};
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
