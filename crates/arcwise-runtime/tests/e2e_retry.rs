use std::sync::{Arc, Mutex};

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DomainEvent, EventScope, ExternalEffectState,
    IdempotencyKey, ModelDirective, ModelResponse, ModelUsage, RequestId, ResolvedRetryPolicy,
    RunStatus, RunTerminationKind, SessionId, SubmitTextCommand, ThreadId, ToolDescriptor,
    ToolEffectClass, ToolFailure, ToolOutcomeQueryFailure, ToolOutcomeQueryOutput,
    ToolOutcomeQueryRequest, ToolOutput, ToolRequest,
};
use arcwise_providers::{CancellationToken, ScriptedProvider};
use arcwise_runtime::{
    DiagnosticStore, Engine, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger, ToolExecutor,
    ToolRegistry,
};
use serde_json::json;

#[test]
fn retryable_read_only_failure_uses_bounded_distinct_attempts_for_one_logical_call() {
    let (engine, ledger, tool) = retry_engine(
        ToolEffectClass::ReadOnly,
        vec![
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
            Ok(ToolOutput {
                content: json!({"result": "recovered"}),
            }),
        ],
        retry_policy(3),
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    assert_eq!(outcome.termination.terminal_status, RunStatus::Completed);
    assert_eq!(tool.requests().len(), 3);
    let requests = tool.requests();
    assert!(requests.windows(2).all(|pair| {
        pair[0].call_ref == pair[1].call_ref
            && pair[0].argument_hash == pair[1].argument_hash
            && pair[0].idempotency_key_hash == pair[1].idempotency_key_hash
            && pair[0].attempt_id != pair[1].attempt_id
            && pair[1].attempt == pair[0].attempt + 1
    }));

    let events = ledger.replay(None, 500).into_valid();
    let call_refs = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ToolCallStarted { call_ref, .. } => Some(call_ref.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(call_refs.len(), 1);
    assert_eq!(attempt_started_count(&events), 3);
    assert_eq!(attempt_failed_count(&events, true), 2);
    assert_eq!(attempt_completed_count(&events), 1);
}

#[test]
fn retry_limit_closes_the_call_and_run_after_the_last_attempt() {
    let (engine, ledger, tool) = retry_engine(
        ToolEffectClass::ReadOnly,
        vec![
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
        ],
        retry_policy(3),
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(tool.requests().len(), 3);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(attempt_started_count(&events), 3);
    assert_eq!(attempt_failed_count(&events, true), 2);
    assert_eq!(attempt_failed_count(&events, false), 1);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, DomainEvent::ToolCallFailed { .. }))
            .count(),
        1
    );
}

#[test]
fn outcome_unknown_blocks_retry_even_when_the_tool_marks_the_failure_retryable() {
    let (engine, ledger, tool) = retry_engine(
        ToolEffectClass::IdempotentExternalMutation,
        vec![Err(retryable_failure(ExternalEffectState::OutcomeUnknown))],
        retry_policy(3),
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(tool.requests().len(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    assert!(
        outcome
            .termination
            .external_side_effect_status
            .outcome_unknown()
    );
    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(attempt_started_count(&events), 1);
    assert_eq!(attempt_failed_count(&events, true), 0);
    assert_eq!(attempt_failed_count(&events, false), 1);
}

#[test]
fn retryable_flag_does_not_bypass_the_snapshot_error_code_allowlist() {
    let policy =
        ResolvedRetryPolicy::new(3, vec!["A_DIFFERENT_ERROR".to_owned()], vec![0, 0]).into_valid();
    let (engine, ledger, tool) = retry_engine(
        ToolEffectClass::ReadOnly,
        vec![
            Err(retryable_failure(ExternalEffectState::NotApplicable)),
            Ok(ToolOutput {
                content: json!({"result": "must not be used"}),
            }),
        ],
        policy,
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(tool.requests().len(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ToolFailure);
    let events = ledger.replay(None, 500).into_valid();
    assert_eq!(attempt_started_count(&events), 1);
    assert_eq!(attempt_failed_count(&events, false), 1);
}

fn retry_engine(
    effect_class: ToolEffectClass,
    results: Vec<Result<ToolOutput, ToolFailure>>,
    retry_policy: ResolvedRetryPolicy,
) -> (
    Engine<ScriptedProvider, InMemoryKeyStore>,
    Arc<SqliteLedger>,
    Arc<RecordingRetryTool>,
) {
    let directory = tempfile::tempdir().into_valid();
    let payload_root = directory.keep();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(&payload_root, ledger.clone(), keys).into_valid());
    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-retry-tool-intent".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "retry.read".to_owned(),
                arguments: json!({"query": "arcwise"}),
            },
            usage: ModelUsage::default(),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-retry-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "retry completed".to_owned(),
            },
            usage: ModelUsage::default(),
        }),
    ]));
    let tool = Arc::new(RecordingRetryTool::new(effect_class, results));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider,
        b"policy".to_vec(),
        Arc::new(DiagnosticStore::open_in_memory().into_valid()),
    )
    .with_tools(Arc::new(registry))
    .with_retry_policy(retry_policy)
    .into_valid();
    (engine, ledger, tool)
}

fn retry_policy(max_tool_attempts: u32) -> ResolvedRetryPolicy {
    ResolvedRetryPolicy::new(
        max_tool_attempts,
        vec!["READ_TEMPORARY".to_owned()],
        vec![0; max_tool_attempts.saturating_sub(1) as usize],
    )
    .into_valid()
}

fn retryable_failure(state: ExternalEffectState) -> ToolFailure {
    ToolFailure {
        stable_code: "READ_TEMPORARY".to_owned(),
        safe_summary: "temporary read failure".to_owned(),
        external_effect_state: state,
        retryable: true,
    }
}

#[derive(Debug)]
struct RecordingRetryTool {
    effect_class: ToolEffectClass,
    results: Mutex<Vec<Result<ToolOutput, ToolFailure>>>,
    requests: Mutex<Vec<ToolRequest>>,
}

impl RecordingRetryTool {
    fn new(
        effect_class: ToolEffectClass,
        mut results: Vec<Result<ToolOutput, ToolFailure>>,
    ) -> Self {
        results.reverse();
        Self {
            effect_class,
            results: Mutex::new(results),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<ToolRequest> {
        self.requests.lock().map(|value| value.clone()).into_valid()
    }
}

impl ToolExecutor for RecordingRetryTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "retry.read".to_owned(),
            argument_schema: json!({
                "type": "object",
                "properties": {"query": {"type": "string"}},
                "required": ["query"],
                "additionalProperties": false
            }),
            effect_class: self.effect_class,
            outcome_query_support: arcwise_contracts::ToolOutcomeQuerySupport::Unsupported,
        }
    }

    fn execute(
        &self,
        request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        self.requests
            .lock()
            .map_err(|_| state_failure())?
            .push(request.clone());
        self.results
            .lock()
            .map_err(|_| state_failure())?
            .pop()
            .unwrap_or_else(|| Err(state_failure()))
    }

    fn query_outcome(
        &self,
        _request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        Err(ToolOutcomeQueryFailure {
            stable_code: "QUERY_UNSUPPORTED".to_owned(),
            safe_summary: "retry test query unsupported".to_owned(),
            retryable: false,
        })
    }
}

fn state_failure() -> ToolFailure {
    ToolFailure {
        stable_code: "TEST_STATE_FAILURE".to_owned(),
        safe_summary: "retry test state unavailable".to_owned(),
        external_effect_state: ExternalEffectState::NotApplicable,
        retryable: false,
    }
}

fn attempt_started_count(events: &[arcwise_contracts::EventEnvelope]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event.event, DomainEvent::ToolAttemptStarted { .. }))
        .count()
}

fn attempt_failed_count(
    events: &[arcwise_contracts::EventEnvelope],
    retry_scheduled: bool,
) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                event.event,
                DomainEvent::ToolAttemptFailed {
                    retry_scheduled: value,
                    ..
                } if value == retry_scheduled
            )
        })
        .count()
}

fn attempt_completed_count(events: &[arcwise_contracts::EventEnvelope]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event.event, DomainEvent::ToolAttemptCompleted { .. }))
        .count()
}

fn submit_command() -> CommandEnvelope<SubmitTextCommand> {
    CommandEnvelope {
        request_id: RequestId::generate(),
        command_id: CommandId::generate(),
        idempotency_key: IdempotencyKey::generate(),
        client_instance_id: ClientInstanceId::generate(),
        scope: EventScope::Thread(ThreadId::generate()),
        expected_scope_sequence: Some(0),
        session_control_lease: None,
        payload: SubmitTextCommand {
            session_id: SessionId::generate(),
            text: "retry the read".to_owned(),
        },
    }
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: core::fmt::Debug> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => {
                eprintln!("unexpected error: {error:?}");
                std::process::abort();
            }
        }
    }
}
