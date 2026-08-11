use std::sync::{Arc, Mutex};

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, DiagnosticQuery, DiagnosticStatus, DomainEvent,
    EventScope, ExternalEffectState, IdempotencyKey, ModelDirective, ModelFailure, ModelResponse,
    ModelStreamEvent, ModelUsage, OperationKind, RequestId, ResolvedRetryPolicy,
    ResolvedRunBudgets, RunStatus, RunTerminationKind, SessionId, SubmitTextCommand, ThreadId,
    ToolDescriptor, ToolEffectClass, ToolFailure, ToolOutcomeQueryFailure, ToolOutcomeQueryOutput,
    ToolOutcomeQueryRequest, ToolOutput, ToolRequest,
};
use arcwise_providers::{CancellationToken, ScriptedProvider};
use arcwise_runtime::{
    DiagnosticStore, Engine, InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger, ToolExecutor,
    ToolRegistry,
};
use serde_json::json;

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn retryable_model_failure_reuses_the_request_and_closes_every_attempt_with_usage() {
    let failed_usage = ModelUsage::known(12, 0, 40);
    let completed_usage = ModelUsage::known(12, 8, 90);
    let (engine, ledger, provider, diagnostics) = model_retry_engine(
        vec![
            Err(ModelFailure {
                provider_request_id: Some("provider-model-attempt-1".to_owned()),
                stable_code: "MODEL_TEMPORARY".to_owned(),
                safe_summary: "model provider is temporarily unavailable".to_owned(),
                retryable: true,
                usage: failed_usage,
            }),
            Ok(ModelResponse {
                provider_request_id: "provider-model-attempt-2".to_owned(),
                directive: ModelDirective::FinalText {
                    content: "recovered model response".to_owned(),
                },
                usage: completed_usage,
            }),
        ],
        model_retry_policy(2, 0),
        ResolvedRunBudgets::unlimited(),
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(provider.request_count(), 2);
    let requests = provider.recorded_requests().into_valid();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::NormalCompletion
    );
    let events = ledger.replay(None, 500).into_valid();
    let snapshot = events.iter().find_map(|event| match &event.event {
        DomainEvent::ModelContextAssembled { snapshot } => Some(snapshot),
        _ => None,
    });
    requests[0]
        .validate_for_snapshot(snapshot.into_present())
        .into_valid();
    let starts = events
        .iter()
        .filter_map(|event| match &event.event {
            DomainEvent::ModelAttemptStarted {
                call_ref,
                attempt_id,
                attempt,
                snapshot_hash,
                request_hash,
            } => Some((call_ref, attempt_id, *attempt, snapshot_hash, request_hash)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0].0, starts[1].0);
    assert_ne!(starts[0].1, starts[1].1);
    assert_eq!(starts[0].2, 1);
    assert_eq!(starts[1].2, 2);
    assert_eq!(starts[0].3, starts[1].3);
    assert_eq!(starts[0].4, starts[1].4);
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ModelAttemptFailed {
            attempt: 1,
            usage,
            retry_scheduled: true,
            ..
        } if usage == &failed_usage
    )));
    assert!(events.iter().any(|event| matches!(
        &event.event,
        DomainEvent::ModelAttemptCompleted {
            attempt: 2,
            usage,
            ..
        } if usage == &completed_usage
    )));
    let records = diagnostics
        .query(&DiagnosticQuery {
            run_id: Some(outcome.run_id.clone()),
            operation_kind: Some(OperationKind::ModelAttempt),
            ..DiagnosticQuery::default()
        })
        .into_valid();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].status, DiagnosticStatus::Failed);
    assert_eq!(records[0].outcome.usage, Some(failed_usage));
    assert_eq!(records[1].status, DiagnosticStatus::Succeeded);
    assert_eq!(records[1].outcome.usage, Some(completed_usage));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn durable_partial_model_output_blocks_retry() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new_streams(vec![
        vec![
            Ok(ModelStreamEvent::Started {
                provider_request_id: "provider-partial-attempt-1".to_owned(),
            }),
            Ok(ModelStreamEvent::TextDelta {
                content: "partial adopted output".to_owned(),
            }),
            Err(ModelFailure {
                provider_request_id: Some("provider-partial-attempt-1".to_owned()),
                stable_code: "MODEL_TEMPORARY".to_owned(),
                safe_summary: "model stream disconnected".to_owned(),
                retryable: true,
                usage: ModelUsage::known(8, 3, 20),
            }),
        ],
        vec![Ok(ModelStreamEvent::Completed {
            response: ModelResponse {
                provider_request_id: "provider-partial-attempt-2".to_owned(),
                directive: ModelDirective::FinalText {
                    content: "must not be used".to_owned(),
                },
                usage: ModelUsage::default(),
            },
        })],
    ]));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_retry_policy(model_retry_policy(2, 0))
    .into_valid();

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::ModelFailure);
    let events = ledger.replay(None, 500).into_valid();
    assert!(events.iter().any(|event| matches!(
        event.event,
        DomainEvent::ModelAttemptFailed {
            retry_scheduled: false,
            ..
        }
    )));
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn token_or_cost_budget_blocks_a_model_retry_before_dispatch() {
    for budgets in [
        ResolvedRunBudgets::new(Some(30), None, None, ModelUsage::known(10, 10, 0)).into_valid(),
        ResolvedRunBudgets::new(None, Some(50), None, ModelUsage::known(0, 0, 30)).into_valid(),
    ] {
        let (engine, ledger, provider, diagnostics) = model_retry_engine(
            vec![Err(ModelFailure {
                provider_request_id: Some("provider-budget-attempt-1".to_owned()),
                stable_code: "MODEL_TEMPORARY".to_owned(),
                safe_summary: "model provider is temporarily unavailable".to_owned(),
                retryable: true,
                usage: ModelUsage::known(8, 3, 25),
            })],
            model_retry_policy(2, 0),
            budgets,
        );

        let outcome = engine.submit_text(&submit_command()).into_valid();

        assert_eq!(provider.request_count(), 1);
        assert_eq!(outcome.termination.kind, RunTerminationKind::BudgetExceeded);
        assert_eq!(
            outcome.termination.terminal_status,
            RunStatus::BudgetExhausted
        );
        evidence_support::write_runtime_domain_evidence(
            &["E2E-RETRY-001"],
            &ledger.replay(None, 500).into_valid(),
            diagnostics.as_ref(),
            &[outcome.run_id],
        )
        .into_valid();
    }
}

#[test]
fn unknown_failed_attempt_cost_blocks_retry_under_a_finite_cost_budget() {
    let budgets =
        ResolvedRunBudgets::new(None, Some(100), None, ModelUsage::known(0, 0, 10)).into_valid();
    let (engine, ledger, provider, diagnostics) = model_retry_engine(
        vec![
            Err(ModelFailure {
                provider_request_id: Some("provider-unknown-cost-attempt-1".to_owned()),
                stable_code: "MODEL_TEMPORARY".to_owned(),
                safe_summary: "model provider did not report usage before failing".to_owned(),
                retryable: true,
                usage: ModelUsage::default(),
            }),
            Ok(ModelResponse {
                provider_request_id: "provider-must-not-run".to_owned(),
                directive: ModelDirective::FinalText {
                    content: "must not be used".to_owned(),
                },
                usage: ModelUsage::default(),
            }),
        ],
        model_retry_policy(2, 0),
        budgets,
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::BudgetExceeded);
    assert_eq!(
        outcome.termination.terminal_status,
        RunStatus::BudgetExhausted
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &ledger.replay(None, 500).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn overflowed_model_usage_blocks_retry_with_a_budget_termination() {
    let budgets = ResolvedRunBudgets::new(Some(u64::MAX), None, None, ModelUsage::known(1, 0, 0))
        .into_valid();
    let (engine, ledger, provider, diagnostics) = model_retry_engine(
        vec![
            Err(ModelFailure {
                provider_request_id: Some("provider-overflow-attempt-1".to_owned()),
                stable_code: "MODEL_TEMPORARY".to_owned(),
                safe_summary: "model provider returned an invalid usage total".to_owned(),
                retryable: true,
                usage: ModelUsage::known(u64::MAX, 0, 0),
            }),
            Ok(ModelResponse {
                provider_request_id: "provider-must-not-run-after-overflow".to_owned(),
                directive: ModelDirective::FinalText {
                    content: "must not be used".to_owned(),
                },
                usage: ModelUsage::default(),
            }),
        ],
        model_retry_policy(2, 0),
        budgets,
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(outcome.termination.kind, RunTerminationKind::BudgetExceeded);
    assert_eq!(
        outcome.termination.terminal_status,
        RunStatus::BudgetExhausted
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &ledger.replay(None, 500).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn deadline_budget_blocks_a_model_retry_before_backoff() {
    let budgets = ResolvedRunBudgets::new(None, None, Some(1), ModelUsage::default()).into_valid();
    let (engine, ledger, provider, diagnostics) = model_retry_engine(
        vec![Err(ModelFailure {
            provider_request_id: Some("provider-deadline-attempt-1".to_owned()),
            stable_code: "MODEL_TEMPORARY".to_owned(),
            safe_summary: "model provider is temporarily unavailable".to_owned(),
            retryable: true,
            usage: ModelUsage::default(),
        })],
        model_retry_policy(2, 10),
        budgets,
    );

    let outcome = engine.submit_text(&submit_command()).into_valid();

    assert_eq!(provider.request_count(), 1);
    assert_eq!(
        outcome.termination.kind,
        RunTerminationKind::DeadlineExceeded
    );
    assert_eq!(
        outcome.termination.terminal_status,
        RunStatus::DeadlineExhausted
    );
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &ledger.replay(None, 500).into_valid(),
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn retryable_read_only_failure_uses_bounded_distinct_attempts_for_one_logical_call() {
    let (engine, ledger, tool, diagnostics) = retry_engine(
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn retry_limit_closes_the_call_and_run_after_the_last_attempt() {
    let (engine, ledger, tool, diagnostics) = retry_engine(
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn outcome_unknown_blocks_retry_even_when_the_tool_marks_the_failure_retryable() {
    let (engine, ledger, tool, diagnostics) = retry_engine(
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-002"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

#[test]
fn retryable_flag_does_not_bypass_the_snapshot_error_code_allowlist() {
    let policy =
        ResolvedRetryPolicy::new(3, vec!["A_DIFFERENT_ERROR".to_owned()], vec![0, 0]).into_valid();
    let (engine, ledger, tool, diagnostics) = retry_engine(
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
    evidence_support::write_runtime_domain_evidence(
        &["E2E-RETRY-001"],
        &events,
        diagnostics.as_ref(),
        &[outcome.run_id],
    )
    .into_valid();
}

fn model_retry_engine(
    responses: Vec<Result<ModelResponse, ModelFailure>>,
    retry_policy: ResolvedRetryPolicy,
    budgets: ResolvedRunBudgets,
) -> (
    Engine<ScriptedProvider, InMemoryKeyStore>,
    Arc<SqliteLedger>,
    Arc<ScriptedProvider>,
    Arc<DiagnosticStore>,
) {
    let directory = tempfile::tempdir().into_valid();
    let payload_root = directory.keep();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            &payload_root,
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let provider = Arc::new(ScriptedProvider::new(responses));
    let engine = Engine::new(
        ledger.clone(),
        payloads,
        provider.clone(),
        b"policy".to_vec(),
        diagnostics.clone(),
    )
    .with_retry_policy(retry_policy)
    .into_valid()
    .with_run_budgets(budgets)
    .into_valid();
    (engine, ledger, provider, diagnostics)
}

fn model_retry_policy(max_model_attempts: u32, backoff_millis: u64) -> ResolvedRetryPolicy {
    ResolvedRetryPolicy::no_retries()
        .with_model_retries(
            max_model_attempts,
            vec!["MODEL_TEMPORARY".to_owned()],
            vec![backoff_millis; max_model_attempts.saturating_sub(1) as usize],
        )
        .into_valid()
}

fn retry_engine(
    effect_class: ToolEffectClass,
    results: Vec<Result<ToolOutput, ToolFailure>>,
    retry_policy: ResolvedRetryPolicy,
) -> (
    Engine<ScriptedProvider, InMemoryKeyStore>,
    Arc<SqliteLedger>,
    Arc<RecordingRetryTool>,
    Arc<DiagnosticStore>,
) {
    let directory = tempfile::tempdir().into_valid();
    let payload_root = directory.keep();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let diagnostics = Arc::new(DiagnosticStore::open_in_memory().into_valid());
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
        diagnostics.clone(),
    )
    .with_tools(Arc::new(registry))
    .with_tool_permission_policy(Arc::new(arcwise_runtime::StaticToolPermissionPolicy::new(
        arcwise_contracts::PermissionDecision::Allow,
    )))
    .with_retry_policy(retry_policy)
    .into_valid();
    (engine, ledger, tool, diagnostics)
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
            permission_requirements: Vec::new(),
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

trait IntoPresent<T> {
    fn into_present(self) -> T;
}

impl<T> IntoPresent<T> for Option<T> {
    fn into_present(self) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("expected value to be present");
                std::process::abort();
            }
        }
    }
}
