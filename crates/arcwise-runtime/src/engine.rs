use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use arcwise_contracts::{
    AbandonExternalOutcomeCommand, ActorRef, ArtifactAudience, ArtifactRef, ArtifactRole, CallRef,
    CheckpointRef, ClientInstanceId, CommandEnvelope, CommandId, ContinuationReason,
    ContinuationRef, ContinueRunCommand, DerivationEdge, DerivationEdgeId, DerivationRelation,
    DiagnosticContext, DiagnosticFailure, DiagnosticId, DiagnosticOutcome, DiagnosticQuery,
    DiagnosticStatus, DomainEvent, ErrorCode, ErrorRef, EventEnvelope, EventId, EventScope,
    ExternalEffectState, ExternalOperationRef, ExternalOutcomeDisposition,
    ExternalOutcomeResolution, ExternalOutcomeView, ExternalSideEffectStatus, FailureClass,
    IdempotencyKey, InteractionId, InteractionKind, InteractionResponse, InteractionState,
    InteractionView, LineageMapping, LineageNode, LineageNodeId, LineageNodeKind, LineageSelector,
    MessageContentType, MessageEndReason, MessageId, ModelAttemptId, ModelContextSnapshot,
    ModelContextSnapshotId, ModelDirective, ModelFailure, ModelInput, ModelInputRole, ModelRequest,
    ModelRequestValidationError, ModelResponse, ModelStreamEvent, ModelToolCall, ModelToolResult,
    ModelToolRound, ModelUsage, OperationKind, OperationStage, PayloadPurpose, PayloadRef,
    PendingInteraction, PermissionDecision, ProviderCheckpointRef, QueryExternalOutcomeCommand,
    RequestId, ResolveExternalOutcomeCommand, ResolvedRetryPolicy, ResolvedRunBudgets, ResourceRef,
    RespondInteractionCommand, RunId, RunSnapshot, RunStatus, RunTermination, RunTerminationKind,
    SerializedError, SessionId, Sha256Digest, SourceRevisionRef, StopRunCommand, SubmitTextCommand,
    Timestamp, ToolAttemptId, ToolDescriptor, ToolEffectClass, ToolFailure,
    ToolOutcomeQueryRequest, ToolOutcomeQuerySupport, ToolPermissionScope, ToolRequest,
    TraceEventId, TraceId, TraceRef, TurnId, UserActionId, UserActionKind,
};
use arcwise_providers::{CancellationToken, ModelProvider};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    CommitReceipt, DefaultToolPermissionPolicy, DiagnosticStore, DiagnosticStoreError,
    EventProposal, KeyStore, LedgerError, LineageGraph, NewOperationDiagnostic, PayloadStoreError,
    ProtectedPayloadStore, SqliteLedger, TerminalDiagnostic, ToolDispatchError,
    ToolOutcomeQueryDispatchError, ToolPermissionPolicy, ToolPermissionRequest, ToolRegistry,
};

const USER_METHOD: &str = "run.submit_text";
const CONTINUE_METHOD: &str = "run.continue";
const STOP_METHOD: &str = "run.request_stop";
const RESOLVE_EXTERNAL_OUTCOME_METHOD: &str = "tool.outcome.resolve";
const ABANDON_EXTERNAL_OUTCOME_METHOD: &str = "tool.outcome.abandon";
const QUERY_EXTERNAL_OUTCOME_METHOD: &str = "tool.outcome.query";
const RESPOND_INTERACTION_METHOD: &str = "interaction.respond";
const USER_PRINCIPAL: &str = "local-user";
const RUNTIME_PRINCIPAL: &str = "runtime";
const STREAM_POLICY_VERSION: u64 = 1;
const STREAM_GENERATION: u64 = 1;
const MAX_DURABLE_DELTA_BYTES: usize = 64;
const TOOL_OUTCOME_QUERY_TIMEOUT_MILLIS: u64 = 5_000;
const MODEL_CONTEXT_ASSEMBLY_POLICY_REF: &str = "runtime-model-context-assembly-v1";
const MODEL_CONTEXT_TOKEN_ESTIMATOR_REF: &str = "runtime-model-context-token-estimator-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutcome {
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub artifact_ref: Option<ArtifactRef>,
    pub published_text: Option<String>,
    pub tool_results: Vec<RunToolResult>,
    pub origin_blocks: Vec<RunOriginBlock>,
    pub termination: RunTermination,
    pub termination_count: usize,
    pub error: Option<SerializedError>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunToolResult {
    pub call_ref: CallRef,
    pub tool_name: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOriginBlock {
    pub node_id: LineageNodeId,
    pub kind: LineageNodeKind,
    pub output_selector: LineageSelector,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryRecord {
    pub run_id: RunId,
    pub termination: RunTermination,
}

#[derive(Clone, Debug)]
struct StreamedMessageState {
    message_id: MessageId,
    stream_generation: u64,
    delta_count: u64,
    last_delta_hash: Option<Sha256Digest>,
    last_checkpoint_ref: Option<CheckpointRef>,
}

struct ModelInvocationResult {
    result: Result<ModelResponse, ModelFailure>,
    failure_code: ErrorCode,
    streamed_message: Option<StreamedMessageState>,
}

struct ModelAttemptResult {
    invocation: ModelInvocationResult,
    attempt_id: ModelAttemptId,
    attempt: u32,
    diagnostic_id: DiagnosticId,
}

enum ModelExecutionResult {
    Attempt(Box<ModelAttemptResult>),
    Terminated,
}

struct PreparedTextRun {
    scope: EventScope,
    session_id: SessionId,
    run_id: RunId,
    turn_id: TurnId,
    model_call_ref: CallRef,
    model_attempt_id: ModelAttemptId,
    lineage_nodes: Vec<LineageNode>,
    lineage_edges: Vec<DerivationEdge>,
    input_context_node: LineageNode,
    model_request: ModelRequest,
    model_context: DiagnosticContext,
    model_diagnostic_id: DiagnosticId,
}

#[derive(Clone)]
struct InteractionResume {
    command: CommandEnvelope<RespondInteractionCommand>,
    interaction: PendingInteraction,
}

#[derive(Clone)]
struct PersistedToolStart {
    model_call_ref: Option<CallRef>,
    provider_call_id: String,
    tool_name: String,
    argument_payload_ref: Option<PayloadRef>,
    argument_hash: Sha256Digest,
    effect_class: ToolEffectClass,
    operation_ref: Option<ExternalOperationRef>,
    idempotency_key_hash: Sha256Digest,
    outcome_query_support: ToolOutcomeQuerySupport,
}

struct PlannedToolCall {
    call_ref: CallRef,
    provider_call_id: String,
    tool_name: String,
    arguments: serde_json::Value,
    persisted: bool,
}

struct ToolBatchState {
    pending: VecDeque<PlannedToolCall>,
    results: Vec<ModelToolResult>,
    observation_nodes: Vec<LineageNode>,
    model_call_completed: bool,
    side_effect_statuses: Vec<ExternalSideEffectStatus>,
    preapproved: bool,
}

#[derive(Default)]
struct ModelLoopState {
    tool_rounds: Vec<ModelToolRound>,
    side_effect_statuses: Vec<ExternalSideEffectStatus>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersistedToolBatchPayload {
    calls: Vec<PersistedToolCallPayload>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersistedToolCallPayload {
    call_ref: CallRef,
    provider_call_id: String,
    tool_name: String,
    arguments: serde_json::Value,
}

fn decode_legacy_tool_intent_payload(
    payload_bytes: &[u8],
    call_ref: CallRef,
    provider_call_id: String,
    tool_name: String,
) -> Result<PersistedToolBatchPayload, EngineError> {
    let arguments = serde_json::from_slice(payload_bytes).map_err(EngineError::serialization)?;
    Ok(PersistedToolBatchPayload {
        calls: vec![PersistedToolCallPayload {
            call_ref,
            provider_call_id,
            tool_name,
            arguments,
        }],
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InteractionRequestHashInput<'a> {
    interaction_id: &'a InteractionId,
    run_id: &'a RunId,
    turn_id: &'a TurnId,
    checkpoint_ref: &'a CheckpointRef,
    checkpoint_sequence: u64,
    tool_call_refs: &'a [CallRef],
    permission_scopes: &'a [ToolPermissionScope],
    request_payload_hash: &'a Sha256Digest,
    snapshot_hash: &'a Sha256Digest,
}

struct VerifiedRecoveryCheckpoint {
    checkpoint_ref: CheckpointRef,
    content: String,
    content_hash: Sha256Digest,
    lineage_node: LineageNode,
    lineage_edge: DerivationEdge,
}

struct ModelStreamAccumulator {
    provider_request_id: Option<String>,
    message: Option<StreamedMessageState>,
    full_content: String,
    durable_content: String,
    transient_buffer: String,
}

impl ModelStreamAccumulator {
    fn new() -> Self {
        Self {
            provider_request_id: None,
            message: None,
            full_content: String::new(),
            durable_content: String::new(),
            transient_buffer: String::new(),
        }
    }
}

pub trait PublicationValidator: std::fmt::Debug + Send + Sync {
    fn validate(
        &self,
        nodes: &[LineageNode],
        edges: &[DerivationEdge],
        deliverable_node_id: &LineageNodeId,
    ) -> Result<(), crate::LineageError>;
}

#[derive(Debug)]
struct StrictPublicationValidator;

impl PublicationValidator for StrictPublicationValidator {
    fn validate(
        &self,
        nodes: &[LineageNode],
        edges: &[DerivationEdge],
        deliverable_node_id: &LineageNodeId,
    ) -> Result<(), crate::LineageError> {
        let mut graph = LineageGraph::default();
        graph.apply_batch(nodes.to_vec(), edges.to_vec())?;
        graph.validate_publication(deliverable_node_id)
    }
}

pub struct Engine<P: ModelProvider, K: KeyStore> {
    ledger: Arc<SqliteLedger>,
    payloads: Arc<ProtectedPayloadStore<K>>,
    provider: Arc<P>,
    tools: Arc<ToolRegistry>,
    diagnostics: Arc<DiagnosticStore>,
    publication_validator: Arc<dyn PublicationValidator>,
    base_policy_hash: Sha256Digest,
    run_budgets: ResolvedRunBudgets,
    retry_policy: ResolvedRetryPolicy,
    permission_policy: Arc<dyn ToolPermissionPolicy>,
    owner_lock: Mutex<()>,
    active_cancellations: Mutex<BTreeMap<RunId, CancellationToken>>,
    logical_clock: AtomicI64,
}

impl<P: ModelProvider, K: KeyStore> Engine<P, K> {
    #[must_use]
    pub fn new(
        ledger: Arc<SqliteLedger>,
        payloads: Arc<ProtectedPayloadStore<K>>,
        provider: Arc<P>,
        base_policy: Vec<u8>,
        diagnostics: Arc<DiagnosticStore>,
    ) -> Self {
        Self {
            ledger,
            payloads,
            provider,
            tools: Arc::new(ToolRegistry::new()),
            diagnostics,
            publication_validator: Arc::new(StrictPublicationValidator),
            base_policy_hash: Sha256Digest::hash_bytes(&base_policy),
            run_budgets: ResolvedRunBudgets::unlimited(),
            retry_policy: ResolvedRetryPolicy::no_retries(),
            permission_policy: Arc::new(DefaultToolPermissionPolicy),
            owner_lock: Mutex::new(()),
            active_cancellations: Mutex::new(BTreeMap::new()),
            logical_clock: AtomicI64::new(1),
        }
    }

    #[must_use]
    pub fn with_tools(mut self, tools: Arc<ToolRegistry>) -> Self {
        self.tools = tools;
        self
    }

    #[must_use]
    pub fn with_tool_permission_policy(
        mut self,
        permission_policy: Arc<dyn ToolPermissionPolicy>,
    ) -> Self {
        self.permission_policy = permission_policy;
        self
    }

    #[must_use]
    pub fn with_publication_validator(
        mut self,
        publication_validator: Arc<dyn PublicationValidator>,
    ) -> Self {
        self.publication_validator = publication_validator;
        self
    }

    pub fn with_retry_policy(
        mut self,
        retry_policy: ResolvedRetryPolicy,
    ) -> Result<Self, EngineError> {
        retry_policy
            .validate()
            .map_err(|error| EngineError::RetryPolicyInvalid(error.to_string()))?;
        self.retry_policy = retry_policy;
        Ok(self)
    }

    pub fn with_run_budgets(
        mut self,
        run_budgets: ResolvedRunBudgets,
    ) -> Result<Self, EngineError> {
        run_budgets
            .validate()
            .map_err(|error| EngineError::RunBudgetInvalid(error.to_string()))?;
        self.run_budgets = run_budgets;
        Ok(self)
    }

    pub fn submit_text(
        &self,
        command: &CommandEnvelope<SubmitTextCommand>,
    ) -> Result<RunOutcome, EngineError> {
        let context = DiagnosticContext {
            trace_id: Some(TraceId::generate()),
            thread_id: match &command.scope {
                EventScope::Thread(thread_id) => Some(thread_id.clone()),
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => None,
            },
            command_id: Some(command.command_id.clone()),
            ..DiagnosticContext::default()
        };
        self.submit_text_with_context(command, context)
    }

    pub fn continue_run(
        &self,
        command: &CommandEnvelope<ContinueRunCommand>,
    ) -> Result<RunOutcome, EngineError> {
        let context = DiagnosticContext {
            trace_id: Some(TraceId::generate()),
            thread_id: match &command.scope {
                EventScope::Thread(thread_id) => Some(thread_id.clone()),
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => None,
            },
            command_id: Some(command.command_id.clone()),
            ..DiagnosticContext::default()
        };
        self.continue_run_with_context(command, context)
    }

    pub fn pending_interactions(&self) -> Result<Vec<InteractionView>, EngineError> {
        let projection = crate::build_projection(&self.ledger.replay(None, 10_000)?)?;
        Ok(projection
            .interactions
            .into_iter()
            .filter(|interaction| matches!(interaction.state, InteractionState::Pending))
            .collect())
    }

    pub fn respond_interaction(
        &self,
        command: &CommandEnvelope<RespondInteractionCommand>,
    ) -> Result<RunOutcome, EngineError> {
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if !matches!(command.scope, EventScope::Thread(_)) {
            return Err(EngineError::InteractionRequiresThreadScope);
        }
        if command.payload.responder != local_user_actor() {
            return Err(EngineError::InteractionResponderUnauthorized);
        }
        if let Some(receipt) = self.ledger.existing_command_receipt(
            RESPOND_INTERACTION_METHOD,
            USER_PRINCIPAL,
            command,
        )? {
            let run_id = self.run_id_from_receipt(&receipt)?;
            return self.load_outcome(&run_id, &command.payload.session_id);
        }

        let projection = crate::build_projection(&self.ledger.replay(None, 10_000)?)?;
        let view = projection
            .interactions
            .into_iter()
            .find(|view| view.interaction.interaction_id == command.payload.interaction_id)
            .ok_or_else(|| {
                EngineError::UnknownInteraction(command.payload.interaction_id.clone())
            })?;
        if !matches!(view.state, InteractionState::Pending) {
            return Err(EngineError::InteractionAlreadyConsumed(
                command.payload.interaction_id.clone(),
            ));
        }
        self.validate_pending_interaction_response(command, &view.interaction)?;
        let run_id = view.interaction.run_id.clone();
        let turn_id = view.interaction.turn_id.clone();
        let run_events = self.run_events(&run_id)?;
        self.validate_external_outcome_session(&run_events, &command.payload.session_id)?;

        if command.payload.response != InteractionResponse::Allow {
            self.commit_non_allow_interaction_response(command, &view.interaction, &run_events)?;
            return self.load_outcome(&run_id, &command.payload.session_id);
        }

        let (request_payload_ref, request_payload_hash) = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::InteractionRequested {
                    interaction,
                    request_payload_ref,
                    request_payload_hash,
                } if interaction.interaction_id == command.payload.interaction_id => {
                    Some((request_payload_ref.clone(), request_payload_hash.clone()))
                }
                _ => None,
            })
            .ok_or_else(|| {
                EngineError::UnknownInteraction(command.payload.interaction_id.clone())
            })?;
        let payload_bytes = self.payloads.open(
            &request_payload_ref,
            &command.payload.session_id,
            PayloadPurpose::ToolIntent,
        )?;
        if Sha256Digest::hash_bytes(&payload_bytes) != request_payload_hash {
            return Err(EngineError::InteractionRequestPayloadMismatch);
        }
        let persisted_batch: PersistedToolBatchPayload =
            match serde_json::from_slice(&payload_bytes) {
                Ok(batch) => batch,
                Err(_)
                    if view.interaction.tool_call_refs.len() == 1
                        && view.interaction.permission_scopes.len() == 1 =>
                {
                    let call_ref = view.interaction.tool_call_refs[0].clone();
                    let persisted =
                        self.persisted_tool_start(&run_id, &call_ref)?
                            .ok_or_else(|| {
                                EngineError::InteractionToolStateMismatch(
                                    view.interaction.interaction_id.clone(),
                                )
                            })?;
                    decode_legacy_tool_intent_payload(
                        &payload_bytes,
                        call_ref,
                        persisted.provider_call_id,
                        view.interaction.permission_scopes[0].tool_name.clone(),
                    )?
                }
                Err(error) => return Err(EngineError::serialization(error)),
            };
        if persisted_batch.calls.is_empty()
            || persisted_batch.calls.len() != view.interaction.tool_call_refs.len()
            || persisted_batch.calls.len() != view.interaction.permission_scopes.len()
        {
            return Err(EngineError::InteractionRequestPayloadMismatch);
        }
        let mut planned_calls = VecDeque::with_capacity(persisted_batch.calls.len());
        let mut interaction_validation_failure = None;
        for ((call, expected_call_ref), permission_scope) in persisted_batch
            .calls
            .into_iter()
            .zip(&view.interaction.tool_call_refs)
            .zip(&view.interaction.permission_scopes)
        {
            let argument_bytes =
                serde_json::to_vec(&call.arguments).map_err(EngineError::serialization)?;
            if &call.call_ref != expected_call_ref
                || call.tool_name != permission_scope.tool_name
                || Sha256Digest::hash_bytes(&argument_bytes) != permission_scope.argument_hash
            {
                return Err(EngineError::InteractionRequestPayloadMismatch);
            }
            let persisted = self
                .persisted_tool_start(&run_id, &call.call_ref)?
                .ok_or_else(|| {
                    EngineError::InteractionToolStateMismatch(
                        view.interaction.interaction_id.clone(),
                    )
                })?;
            match self
                .tools
                .resolve_permission_scope(&call.tool_name, &call.arguments)
            {
                Ok((descriptor, resolved_scope))
                    if persisted.provider_call_id == call.provider_call_id
                        && persisted.tool_name == descriptor.name
                        && persisted.argument_hash == permission_scope.argument_hash
                        && persisted.effect_class == descriptor.effect_class
                        && persisted.outcome_query_support == descriptor.outcome_query_support
                        && &resolved_scope == permission_scope => {}
                Ok(_) => {
                    interaction_validation_failure.get_or_insert((
                        call.call_ref.clone(),
                        ErrorCode::PermissionScopeChanged,
                        "TOOL_PERMISSION_SCOPE_CHANGED",
                        "tool permission scope changed after approval was requested",
                    ));
                }
                Err(ToolDispatchError::UnknownTool(_)) => {
                    interaction_validation_failure.get_or_insert((
                        call.call_ref.clone(),
                        ErrorCode::ToolNotFound,
                        "TOOL_NOT_FOUND",
                        "requested tool is not registered",
                    ));
                }
                Err(
                    ToolDispatchError::ArgumentsInvalid | ToolDispatchError::ArgumentHashMismatch,
                ) => {
                    interaction_validation_failure.get_or_insert((
                        call.call_ref.clone(),
                        ErrorCode::ToolArgumentInvalid,
                        "TOOL_ARGUMENT_INVALID",
                        "tool arguments do not match the registered schema",
                    ));
                }
                Err(ToolDispatchError::PermissionTargetInvalid) => {
                    interaction_validation_failure.get_or_insert((
                        call.call_ref.clone(),
                        ErrorCode::PermissionScopeChanged,
                        "TOOL_PERMISSION_SCOPE_CHANGED",
                        "tool permission scope changed after approval was requested",
                    ));
                }
                Err(ToolDispatchError::Execution(_)) => {
                    return Err(EngineError::ControlStateCorrupt);
                }
            }
            planned_calls.push_back(PlannedToolCall {
                call_ref: call.call_ref,
                provider_call_id: call.provider_call_id,
                tool_name: call.tool_name,
                arguments: call.arguments,
                persisted: true,
            });
        }
        let (first_model_call_ref, provider_request_id) =
            interaction_model_call(&run_events, &view.interaction)?;
        if let Some((call_ref, code, stable_code, safe_summary)) = interaction_validation_failure {
            let diagnostic_context = DiagnosticContext {
                trace_id: Some(TraceId::generate()),
                thread_id: Some(view.interaction.thread_id.clone()),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                call_ref: Some(call_ref.clone()),
                command_id: Some(command.command_id.clone()),
                ..DiagnosticContext::default()
            };
            let diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
                context: diagnostic_context,
                parent_diagnostic_id: None,
                operation_kind: OperationKind::PolicyDecision,
                stage: OperationStage::Admission,
                resource_refs: vec![view.interaction.interaction_id.to_string()],
                started_at: self.now(),
                attempt: 1,
                payload: None,
            })?;
            self.commit_interaction_validation_failure(
                command,
                &view.interaction,
                &first_model_call_ref,
                &call_ref,
                code,
                stable_code,
                safe_summary,
            )?;
            self.finish_interaction_response_diagnostic(&diagnostic_id, &run_id)?;
            return self.load_outcome(&run_id, &command.payload.session_id);
        }
        let input_nodes: Vec<_> = run_events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::LineageNodeCreated(node) => Some(node.clone()),
                _ => None,
            })
            .collect();
        let input_edges: Vec<_> = run_events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::DerivationEdgeCreated(edge) => Some(edge.clone()),
                _ => None,
            })
            .collect();
        let input_context_node =
            interaction_input_context_node(&input_nodes, &input_edges, &view.interaction)?;
        let (input_payload_ref, input_hash) = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::UserMessageRecorded {
                    payload_ref,
                    content_hash,
                    ..
                } => Some((payload_ref.clone(), content_hash.clone())),
                _ => None,
            })
            .ok_or(EngineError::InteractionInputMissing)?;
        let input_bytes = self.payloads.open(
            &input_payload_ref,
            &command.payload.session_id,
            PayloadPurpose::UserInput,
        )?;
        if Sha256Digest::hash_bytes(&input_bytes) != input_hash {
            return Err(EngineError::InteractionInputHashMismatch);
        }
        let input_text =
            String::from_utf8(input_bytes).map_err(|_| EngineError::InteractionInputInvalidUtf8)?;
        let model_inputs = vec![ModelInput {
            role: ModelInputRole::User,
            content: input_text,
            content_hash: input_hash,
        }];
        let diagnostic_context = DiagnosticContext {
            trace_id: Some(TraceId::generate()),
            thread_id: Some(view.interaction.thread_id.clone()),
            run_id: Some(run_id.clone()),
            turn_id: Some(turn_id.clone()),
            call_ref: view.interaction.tool_call_refs.first().cloned(),
            command_id: Some(command.command_id.clone()),
            ..DiagnosticContext::default()
        };
        let interaction_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: diagnostic_context.clone(),
            parent_diagnostic_id: None,
            operation_kind: OperationKind::PolicyDecision,
            stage: OperationStage::Admission,
            resource_refs: vec![view.interaction.interaction_id.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        let resume = InteractionResume {
            command: command.clone(),
            interaction: view.interaction,
        };
        let loop_state =
            self.reconstruct_model_loop_state(&run_events, &command.payload.session_id)?;
        let batch = ToolBatchState {
            pending: planned_calls,
            results: Vec::new(),
            observation_nodes: Vec::new(),
            model_call_completed: true,
            side_effect_statuses: Vec::new(),
            preapproved: true,
        };
        drop(owner);
        let execution = self.execute_tool_turn(
            &command.scope,
            &command.payload.session_id,
            &run_id,
            &turn_id,
            &first_model_call_ref,
            input_nodes,
            input_edges,
            input_context_node,
            model_inputs,
            provider_request_id,
            batch,
            loop_state,
            &diagnostic_context,
            &interaction_diagnostic_id,
            Some(resume),
        );
        if let Err(error) = execution {
            self.finish_attempt_without_ledger(
                &interaction_diagnostic_id,
                ErrorCode::InternalInvariantViolation,
                FailureClass::Policy,
                "interaction response could not resume the persisted Tool call",
            )?;
            return Err(error);
        }
        self.finish_interaction_response_diagnostic(&interaction_diagnostic_id, &run_id)?;
        self.load_outcome(&run_id, &command.payload.session_id)
    }

    pub fn expire_interaction(
        &self,
        interaction_id: &InteractionId,
    ) -> Result<RunTermination, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        let projection = crate::build_projection(&self.ledger.replay(None, 10_000)?)?;
        let view = projection
            .interactions
            .into_iter()
            .find(|view| &view.interaction.interaction_id == interaction_id)
            .ok_or_else(|| EngineError::UnknownInteraction(interaction_id.clone()))?;
        match view.state {
            InteractionState::Expired { .. } => {
                return self
                    .run_termination(&view.interaction.run_id)?
                    .ok_or_else(|| {
                        EngineError::InteractionContractInvalid(interaction_id.clone())
                    });
            }
            InteractionState::Responded { .. } | InteractionState::Cancelled { .. } => {
                return Err(EngineError::InteractionAlreadyConsumed(
                    interaction_id.clone(),
                ));
            }
            InteractionState::Pending => {}
        }
        self.commit_expired_interaction(&view.interaction)
    }

    pub fn external_outcomes(
        &self,
        run_id: &RunId,
    ) -> Result<Vec<ExternalOutcomeView>, EngineError> {
        let events = self.run_events(run_id)?;
        let mut outcomes = BTreeMap::<CallRef, ExternalOutcomeView>::new();
        let mut captured_sources = BTreeMap::new();
        let mut source_lineage = BTreeMap::new();
        let mut active_queries = BTreeMap::new();
        for event in events {
            match event.event {
                DomainEvent::SourceCaptured {
                    source_revision_ref,
                    payload_ref,
                    content_hash,
                    content_code_point_length,
                    ..
                } => {
                    if content_code_point_length == 0
                        || captured_sources
                            .insert(
                                source_revision_ref,
                                (payload_ref, content_hash, content_code_point_length),
                            )
                            .is_some()
                    {
                        return Err(EngineError::ExternalOutcomeSourceReferenceInvalid);
                    }
                }
                DomainEvent::LineageNodeCreated(node)
                    if node.kind == LineageNodeKind::CapturedSource =>
                {
                    if source_lineage
                        .insert(
                            node.subject_ref,
                            (node.content_hash, node.content_code_point_length),
                        )
                        .is_some()
                    {
                        return Err(EngineError::ExternalOutcomeSourceReferenceInvalid);
                    }
                }
                DomainEvent::ToolCallCompleted {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolCallFailed {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolCallAborted {
                    call_ref,
                    side_effect_status,
                    ..
                } if side_effect_status.outcome_unknown() => {
                    if outcomes
                        .insert(
                            call_ref.clone(),
                            ExternalOutcomeView {
                                run_id: run_id.clone(),
                                call_ref,
                                original_status: side_effect_status,
                                disposition: ExternalOutcomeDisposition::Unresolved,
                            },
                        )
                        .is_some()
                    {
                        return Err(EngineError::DuplicateUnknownExternalOutcome);
                    }
                }
                DomainEvent::ExternalOutcomeAbandoned {
                    call_ref,
                    reason_code,
                    ..
                } => {
                    let outcome = outcomes
                        .get_mut(&call_ref)
                        .ok_or(EngineError::ExternalOutcomeEventWithoutUnknownCall)?;
                    if matches!(
                        outcome.disposition,
                        ExternalOutcomeDisposition::Resolved { .. }
                            | ExternalOutcomeDisposition::Abandoned { .. }
                    ) {
                        return Err(EngineError::ExternalOutcomeAlreadyHandled(call_ref));
                    }
                    outcome.disposition = ExternalOutcomeDisposition::Abandoned { reason_code };
                }
                DomainEvent::ExternalOutcomeQueryStarted {
                    query_call_ref,
                    call_ref,
                    operation_ref,
                    ..
                } => {
                    let outcome = outcomes
                        .get(&call_ref)
                        .ok_or(EngineError::ExternalOutcomeEventWithoutUnknownCall)?;
                    if outcome.original_status.operation_ref.as_ref() != Some(&operation_ref)
                        || active_queries
                            .insert(query_call_ref, (call_ref, operation_ref))
                            .is_some()
                    {
                        return Err(EngineError::ExternalOutcomeQueryLedgerInvalid);
                    }
                }
                DomainEvent::ExternalOutcomeQueryCompleted {
                    query_call_ref,
                    call_ref,
                    operation_ref,
                    source_revision_ref,
                    source_content_hash,
                    ..
                } => {
                    let active = active_queries
                        .remove(&query_call_ref)
                        .ok_or(EngineError::ExternalOutcomeQueryLedgerInvalid)?;
                    let source = captured_sources
                        .get(&source_revision_ref)
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    let descriptor = self
                        .ledger
                        .payload_descriptor(&source.0)?
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    let source_subject = TraceRef::parse(source_revision_ref.as_str())
                        .map_err(EngineError::identifier)?;
                    let lineage = source_lineage
                        .get(&source_subject)
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    if active != (call_ref, operation_ref)
                        || source.1 != source_content_hash
                        || descriptor.purpose != PayloadPurpose::Source
                        || descriptor.content_hash != source_content_hash
                        || lineage.0 != source_content_hash
                        || lineage.1 != Some(source.2)
                    {
                        return Err(EngineError::ExternalOutcomeQueryLedgerInvalid);
                    }
                }
                DomainEvent::ExternalOutcomeQueryFailed {
                    query_call_ref,
                    call_ref,
                    operation_ref,
                    ..
                }
                | DomainEvent::ExternalOutcomeQueryAborted {
                    query_call_ref,
                    call_ref,
                    operation_ref,
                    ..
                } => {
                    if active_queries.remove(&query_call_ref) != Some((call_ref, operation_ref)) {
                        return Err(EngineError::ExternalOutcomeQueryLedgerInvalid);
                    }
                }
                DomainEvent::ExternalOutcomeResolved {
                    call_ref,
                    resolution,
                    source_revision_ref,
                    source_content_hash,
                    ..
                } => {
                    let outcome = outcomes
                        .get_mut(&call_ref)
                        .ok_or(EngineError::ExternalOutcomeEventWithoutUnknownCall)?;
                    if matches!(
                        outcome.disposition,
                        ExternalOutcomeDisposition::Resolved { .. }
                    ) {
                        return Err(EngineError::ExternalOutcomeAlreadyHandled(call_ref));
                    }
                    let source = captured_sources
                        .get(&source_revision_ref)
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    let descriptor = self
                        .ledger
                        .payload_descriptor(&source.0)?
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    let source_subject = TraceRef::parse(source_revision_ref.as_str())
                        .map_err(EngineError::identifier)?;
                    let lineage = source_lineage
                        .get(&source_subject)
                        .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
                    if source.1 != source_content_hash
                        || descriptor.purpose != PayloadPurpose::Source
                        || descriptor.content_hash != source_content_hash
                        || lineage.0 != source_content_hash
                        || lineage.1 != Some(source.2)
                    {
                        return Err(EngineError::ExternalOutcomeSourceReferenceInvalid);
                    }
                    outcome.disposition = ExternalOutcomeDisposition::Resolved {
                        resolution,
                        source_revision_ref,
                        source_content_hash,
                    };
                }
                _ => {}
            }
        }
        Ok(outcomes.into_values().collect())
    }

    pub fn query_external_outcome(
        &self,
        command: &CommandEnvelope<QueryExternalOutcomeCommand>,
    ) -> Result<ExternalOutcomeView, EngineError> {
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if !matches!(command.scope, EventScope::Thread(_)) {
            return Err(EngineError::ExternalOutcomeRequiresThreadScope);
        }
        if self
            .ledger
            .existing_command_receipt(QUERY_EXTERNAL_OUTCOME_METHOD, USER_PRINCIPAL, command)?
            .is_some()
        {
            return self.external_outcome_query_command_result(command);
        }

        let run_events = self.run_events(&command.payload.run_id)?;
        self.validate_external_outcome_scope(&run_events, &command.scope, &command.payload.run_id)?;
        self.validate_closed_unknown_run(&run_events, &command.payload.run_id)?;
        self.validate_external_outcome_session(&run_events, &command.payload.session_id)?;
        let outcome = self.external_outcome(&command.payload.run_id, &command.payload.call_ref)?;
        if !matches!(outcome.disposition, ExternalOutcomeDisposition::Unresolved) {
            return Err(EngineError::ExternalOutcomeAlreadyHandled(
                command.payload.call_ref.clone(),
            ));
        }
        let (tool_name, operation_ref, query_support) = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ToolCallStarted {
                    call_ref,
                    tool_name,
                    operation_ref,
                    outcome_query_support,
                    ..
                } if call_ref == &command.payload.call_ref => Some((
                    tool_name.clone(),
                    operation_ref.clone(),
                    *outcome_query_support,
                )),
                _ => None,
            })
            .ok_or_else(|| {
                EngineError::UnknownExternalOutcomeCall(command.payload.call_ref.clone())
            })?;
        if query_support != ToolOutcomeQuerySupport::OperationStatus {
            return Err(EngineError::ExternalOutcomeQueryUnsupported(
                command.payload.call_ref.clone(),
            ));
        }
        let operation_ref = operation_ref.ok_or_else(|| {
            EngineError::ExternalOutcomeOperationRefMissing(command.payload.call_ref.clone())
        })?;
        if outcome.original_status.operation_ref.as_ref() != Some(&operation_ref) {
            return Err(EngineError::ExternalOutcomeOperationRefMismatch(
                command.payload.call_ref.clone(),
            ));
        }
        let attempt = u32::try_from(
            run_events
                .iter()
                .filter(|event| {
                    matches!(
                        &event.event,
                        DomainEvent::ExternalOutcomeQueryStarted { call_ref, .. }
                            if call_ref == &command.payload.call_ref
                    )
                })
                .count()
                .saturating_add(1),
        )
        .map_err(|_| EngineError::ExternalOutcomeQueryAttemptOverflow)?;
        if self.cancellation_is_active(&command.payload.run_id)? {
            return Err(EngineError::ExternalOutcomeQueryAlreadyActive(
                command.payload.run_id.clone(),
            ));
        }
        let turn_id = run_turn_id(&run_events)?;
        let query_call_ref = CallRef::generate();
        let diagnostic_id = self.start_external_outcome_query_diagnostic(
            &command.scope,
            &command.payload.run_id,
            &turn_id,
            &query_call_ref,
            &command.payload.call_ref,
            &operation_ref,
            &command.command_id,
            attempt,
        )?;
        let actor = local_user_actor();
        let started_events = vec![
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::QueryExternalOutcome,
                    actor,
                },
            ),
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::ExternalOutcomeQueryStarted {
                    query_call_ref: query_call_ref.clone(),
                    call_ref: command.payload.call_ref.clone(),
                    operation_ref: operation_ref.clone(),
                    tool_name: tool_name.clone(),
                    attempt,
                    timeout_millis: TOOL_OUTCOME_QUERY_TIMEOUT_MILLIS,
                },
            ),
        ];
        if let Err(error) = self.ledger.commit_command(
            QUERY_EXTERNAL_OUTCOME_METHOD,
            USER_PRINCIPAL,
            command,
            started_events,
        ) {
            self.finish_attempt_without_ledger(
                &diagnostic_id,
                ErrorCode::StorageCommitFailed,
                FailureClass::Storage,
                "external outcome query start could not be committed",
            )?;
            return Err(error.into());
        }
        let request = ToolOutcomeQueryRequest {
            query_call_ref: query_call_ref.clone(),
            original_call_ref: command.payload.call_ref.clone(),
            run_id: command.payload.run_id.clone(),
            snapshot_hash: self.run_snapshot_hash(&command.payload.run_id)?,
            tool_name,
            operation_ref: operation_ref.clone(),
            timeout_millis: TOOL_OUTCOME_QUERY_TIMEOUT_MILLIS,
        };
        let query_cancellation = CancellationToken::new();
        self.register_cancellation(&command.payload.run_id, query_cancellation.clone())?;
        drop(owner);

        let query_result = self.tools.query_outcome(
            &request,
            Duration::from_millis(TOOL_OUTCOME_QUERY_TIMEOUT_MILLIS),
            &query_cancellation,
        );
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        self.remove_cancellation(&command.payload.run_id)?;
        if self
            .run_events(&command.payload.run_id)?
            .iter()
            .any(|event| {
                matches!(
                    &event.event,
                    DomainEvent::ExternalOutcomeQueryCompleted {
                        query_call_ref: terminal,
                        ..
                    } | DomainEvent::ExternalOutcomeQueryFailed {
                        query_call_ref: terminal,
                        ..
                    } | DomainEvent::ExternalOutcomeQueryAborted {
                        query_call_ref: terminal,
                        ..
                    } if terminal == &query_call_ref
                )
            })
        {
            return Err(EngineError::ExternalOutcomeQueryAttemptInterrupted(
                command.payload.call_ref.clone(),
            ));
        }
        match query_result {
            Ok(output) => {
                let output_text =
                    serde_json::to_string(&output.content).map_err(EngineError::serialization)?;
                let source_payload = self.payloads.seal(
                    &command.payload.session_id,
                    PayloadPurpose::Source,
                    "application/json",
                    output_text.as_bytes(),
                )?;
                let source_revision_ref = SourceRevisionRef::generate();
                let source_event_id = EventId::generate();
                let source_lineage_event_id = EventId::generate();
                let source_node = LineageNode {
                    node_id: LineageNodeId::generate(),
                    kind: LineageNodeKind::CapturedSource,
                    subject_ref: TraceRef::parse(source_revision_ref.as_str())
                        .map_err(EngineError::identifier)?,
                    content_hash: source_payload.content_hash.clone(),
                    content_code_point_length: Some(output_text.chars().count() as u64),
                    schema_ref: None,
                    producer_trace_event_id: None,
                    created_by_event_id: source_lineage_event_id.clone(),
                    created_at: self.now(),
                };
                let mut terminal_events = vec![
                    self.proposal_with_id(
                        source_event_id,
                        &command.scope,
                        &command.payload.run_id,
                        &turn_id,
                        vec![source_payload.payload_ref.clone()],
                        DomainEvent::SourceCaptured {
                            source_revision_ref: source_revision_ref.clone(),
                            payload_ref: source_payload.payload_ref.clone(),
                            media_type: "application/json".to_owned(),
                            content_hash: source_payload.content_hash.clone(),
                            content_code_point_length: output_text.chars().count() as u64,
                            captured_by: ActorRef::Tool {
                                resource_ref: request.tool_name.clone(),
                            },
                        },
                    ),
                    self.proposal_with_id(
                        source_lineage_event_id,
                        &command.scope,
                        &command.payload.run_id,
                        &turn_id,
                        Vec::new(),
                        DomainEvent::LineageNodeCreated(source_node),
                    ),
                    self.proposal(
                        &command.scope,
                        &command.payload.run_id,
                        &turn_id,
                        DomainEvent::ExternalOutcomeQueryCompleted {
                            query_call_ref: query_call_ref.clone(),
                            call_ref: command.payload.call_ref.clone(),
                            operation_ref,
                            status: output.status,
                            source_revision_ref: source_revision_ref.clone(),
                            source_content_hash: source_payload.content_hash.clone(),
                        },
                    ),
                ];
                if let Some(resolution) = output.status.resolution() {
                    terminal_events.push(self.proposal(
                        &command.scope,
                        &command.payload.run_id,
                        &turn_id,
                        DomainEvent::ExternalOutcomeResolved {
                            call_ref: command.payload.call_ref.clone(),
                            resolution,
                            source_revision_ref,
                            source_content_hash: source_payload.content_hash.clone(),
                            resolved_by: ActorRef::Tool {
                                resource_ref: request.tool_name,
                            },
                        },
                    ));
                }
                let terminal_command = self.worker_command(
                    &command.scope,
                    &command.payload.run_id,
                    "external_outcome_query_completed",
                );
                let receipt = self.ledger.commit_command(
                    "worker.external_outcome_query_completed",
                    RUNTIME_PRINCIPAL,
                    &terminal_command,
                    terminal_events,
                )?;
                self.finish_external_outcome_query_success(
                    &diagnostic_id,
                    &receipt,
                    source_payload.payload_ref,
                    source_payload.content_hash,
                )?;
                self.external_outcome(&command.payload.run_id, &command.payload.call_ref)
            }
            Err(error) => {
                let (error_code, stable_code, safe_summary, returned_error) =
                    map_outcome_query_error(error, &command.payload.call_ref);
                let serialized = SerializedError {
                    code: error_code.clone(),
                    safe_summary: safe_summary.clone(),
                    context: DiagnosticContext {
                        thread_id: match &command.scope {
                            EventScope::Thread(thread_id) => Some(thread_id.clone()),
                            EventScope::Profile(_)
                            | EventScope::Workspace(_)
                            | EventScope::Session(_) => None,
                        },
                        run_id: Some(command.payload.run_id.clone()),
                        turn_id: Some(turn_id.clone()),
                        call_ref: Some(query_call_ref.clone()),
                        command_id: Some(command.command_id.clone()),
                        resource_refs: vec![operation_ref.to_string()],
                        ..DiagnosticContext::default()
                    },
                };
                let terminal_command =
                    self.worker_command(&command.scope, &command.payload.run_id, &stable_code);
                let receipt = self.ledger.commit_command(
                    "worker.external_outcome_query_failed",
                    RUNTIME_PRINCIPAL,
                    &terminal_command,
                    vec![self.proposal(
                        &command.scope,
                        &command.payload.run_id,
                        &turn_id,
                        DomainEvent::ExternalOutcomeQueryFailed {
                            query_call_ref,
                            call_ref: command.payload.call_ref.clone(),
                            operation_ref,
                            tool_error_code: stable_code,
                            error: serialized,
                        },
                    )],
                )?;
                self.finish_external_outcome_query_failure(
                    &diagnostic_id,
                    &receipt,
                    error_code,
                    &safe_summary,
                    outcome.original_status,
                )?;
                Err(returned_error)
            }
        }
    }

    pub fn abandon_external_outcome(
        &self,
        command: &CommandEnvelope<AbandonExternalOutcomeCommand>,
    ) -> Result<ExternalOutcomeView, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if !matches!(command.scope, EventScope::Thread(_)) {
            return Err(EngineError::ExternalOutcomeRequiresThreadScope);
        }
        if !valid_reason_code(&command.payload.reason_code) {
            return Err(EngineError::ExternalOutcomeReasonCodeInvalid);
        }
        if self
            .ledger
            .existing_command_receipt(ABANDON_EXTERNAL_OUTCOME_METHOD, USER_PRINCIPAL, command)?
            .is_some()
        {
            return self.external_outcome(&command.payload.run_id, &command.payload.call_ref);
        }
        let run_events = self.run_events(&command.payload.run_id)?;
        self.validate_external_outcome_scope(&run_events, &command.scope, &command.payload.run_id)?;
        self.validate_closed_unknown_run(&run_events, &command.payload.run_id)?;
        let existing = self.external_outcome(&command.payload.run_id, &command.payload.call_ref)?;
        if !matches!(existing.disposition, ExternalOutcomeDisposition::Unresolved) {
            return Err(EngineError::ExternalOutcomeAlreadyHandled(
                command.payload.call_ref.clone(),
            ));
        }
        let turn_id = run_turn_id(&run_events)?;
        let actor = local_user_actor();
        let events = vec![
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::AbandonExternalOutcome,
                    actor: actor.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::ExternalOutcomeAbandoned {
                    call_ref: command.payload.call_ref.clone(),
                    reason_code: command.payload.reason_code.clone(),
                    abandoned_by: actor,
                },
            ),
        ];
        let diagnostic_id = self.start_external_outcome_diagnostic(
            &command.scope,
            &command.payload.run_id,
            &turn_id,
            &command.payload.call_ref,
            &command.command_id,
        )?;
        let receipt = match self.ledger.commit_command(
            ABANDON_EXTERNAL_OUTCOME_METHOD,
            USER_PRINCIPAL,
            command,
            events,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                self.finish_attempt_without_ledger(
                    &diagnostic_id,
                    ErrorCode::StorageCommitFailed,
                    FailureClass::Storage,
                    "external outcome abandonment could not be committed",
                )?;
                return Err(error.into());
            }
        };
        self.finish_external_outcome_diagnostic(&diagnostic_id, &receipt)?;
        self.external_outcome(&command.payload.run_id, &command.payload.call_ref)
    }

    pub fn resolve_external_outcome(
        &self,
        command: &CommandEnvelope<ResolveExternalOutcomeCommand>,
    ) -> Result<ExternalOutcomeView, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if !matches!(command.scope, EventScope::Thread(_)) {
            return Err(EngineError::ExternalOutcomeRequiresThreadScope);
        }
        if let Some(_receipt) = self.ledger.existing_command_receipt(
            RESOLVE_EXTERNAL_OUTCOME_METHOD,
            USER_PRINCIPAL,
            command,
        )? {
            return self.external_outcome(&command.payload.run_id, &command.payload.call_ref);
        }
        if command.payload.source.content.is_empty() {
            return Err(EngineError::ExternalOutcomeSourceEmpty);
        }
        if Sha256Digest::hash_bytes(command.payload.source.content.as_bytes())
            != command.payload.source.content_hash
        {
            return Err(EngineError::ExternalOutcomeSourceHashMismatch);
        }
        let run_events = self.run_events(&command.payload.run_id)?;
        self.validate_external_outcome_scope(&run_events, &command.scope, &command.payload.run_id)?;
        self.validate_closed_unknown_run(&run_events, &command.payload.run_id)?;
        self.validate_external_outcome_session(&run_events, &command.payload.session_id)?;
        let existing = self.external_outcome(&command.payload.run_id, &command.payload.call_ref)?;
        if matches!(
            existing.disposition,
            ExternalOutcomeDisposition::Resolved { .. }
        ) {
            return Err(EngineError::ExternalOutcomeAlreadyHandled(
                command.payload.call_ref.clone(),
            ));
        }
        let turn_id = run_turn_id(&run_events)?;
        let source_payload = self.payloads.seal(
            &command.payload.session_id,
            PayloadPurpose::Source,
            &command.payload.source.media_type,
            command.payload.source.content.as_bytes(),
        )?;
        if source_payload.content_hash != command.payload.source.content_hash {
            return Err(EngineError::ExternalOutcomeSourceHashMismatch);
        }
        let source_revision_ref = SourceRevisionRef::generate();
        let source_subject =
            TraceRef::parse(source_revision_ref.as_str()).map_err(EngineError::identifier)?;
        let source_event_id = EventId::generate();
        let source_lineage_event_id = EventId::generate();
        let source_node = LineageNode {
            node_id: LineageNodeId::generate(),
            kind: LineageNodeKind::CapturedSource,
            subject_ref: source_subject,
            content_hash: source_payload.content_hash.clone(),
            content_code_point_length: Some(
                u64::try_from(command.payload.source.content.chars().count())
                    .map_err(|_| EngineError::ExternalOutcomeSourceTooLarge)?,
            ),
            schema_ref: None,
            producer_trace_event_id: None,
            created_by_event_id: source_lineage_event_id.clone(),
            created_at: self.now(),
        };
        let actor = local_user_actor();
        let events = vec![
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::ResolveExternalOutcome,
                    actor: actor.clone(),
                },
            ),
            self.proposal_with_id(
                source_event_id,
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                vec![source_payload.payload_ref.clone()],
                DomainEvent::SourceCaptured {
                    source_revision_ref: source_revision_ref.clone(),
                    payload_ref: source_payload.payload_ref,
                    media_type: command.payload.source.media_type.clone(),
                    content_hash: source_payload.content_hash.clone(),
                    content_code_point_length: source_node
                        .content_code_point_length
                        .ok_or(EngineError::ExternalOutcomeSourceTooLarge)?,
                    captured_by: actor.clone(),
                },
            ),
            self.proposal_with_id(
                source_lineage_event_id,
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(source_node),
            ),
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::ExternalOutcomeResolved {
                    call_ref: command.payload.call_ref.clone(),
                    resolution: command.payload.resolution,
                    source_revision_ref,
                    source_content_hash: source_payload.content_hash,
                    resolved_by: actor,
                },
            ),
        ];
        let diagnostic_id = self.start_external_outcome_diagnostic(
            &command.scope,
            &command.payload.run_id,
            &turn_id,
            &command.payload.call_ref,
            &command.command_id,
        )?;
        let receipt = match self.ledger.commit_command(
            RESOLVE_EXTERNAL_OUTCOME_METHOD,
            USER_PRINCIPAL,
            command,
            events,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                self.finish_attempt_without_ledger(
                    &diagnostic_id,
                    ErrorCode::StorageCommitFailed,
                    FailureClass::Storage,
                    "external outcome resolution could not be committed",
                )?;
                return Err(error.into());
            }
        };
        self.finish_external_outcome_diagnostic(&diagnostic_id, &receipt)?;
        self.external_outcome(&command.payload.run_id, &command.payload.call_ref)
    }

    pub fn continue_run_with_context(
        &self,
        command: &CommandEnvelope<ContinueRunCommand>,
        diagnostic_context: DiagnosticContext,
    ) -> Result<RunOutcome, EngineError> {
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if !matches!(command.scope, EventScope::Thread(_)) {
            return Err(EngineError::ContinueRequiresThreadScope);
        }
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt(CONTINUE_METHOD, USER_PRINCIPAL, command)?
        {
            let run_id = self.run_id_from_receipt(&receipt)?;
            return self.load_outcome(&run_id, &command.payload.session_id);
        }

        let predecessor_events = self.run_events(&command.payload.predecessor_run_id)?;
        if predecessor_events.first().map(|event| &event.scope) != Some(&command.scope) {
            return Err(EngineError::RunScopeMismatch(
                command.payload.predecessor_run_id.clone(),
            ));
        }
        let predecessor_termination = predecessor_events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::RunTerminated(termination) => Some(termination),
                _ => None,
            })
            .collect::<Vec<_>>();
        if predecessor_termination.len() != 1 {
            return Err(EngineError::ContinuationRequiresClosedPredecessor(
                command.payload.predecessor_run_id.clone(),
            ));
        }
        let predecessor_termination = predecessor_termination[0];
        let mut resolved_outcomes = Vec::new();
        if predecessor_termination
            .external_side_effect_status
            .outcome_unknown()
        {
            let outcomes = self.external_outcomes(&command.payload.predecessor_run_id)?;
            if outcomes.is_empty() {
                return Err(EngineError::ContinuationBlockedByUnknownExternalEffect(
                    command.payload.predecessor_run_id.clone(),
                ));
            }
            for outcome in outcomes {
                match outcome.disposition {
                    ExternalOutcomeDisposition::Unresolved => {
                        return Err(EngineError::ContinuationBlockedByUnknownExternalEffect(
                            command.payload.predecessor_run_id.clone(),
                        ));
                    }
                    ExternalOutcomeDisposition::Abandoned { .. } => {
                        return Err(EngineError::ContinuationRequiresFreshRunAfterAbandon(
                            command.payload.predecessor_run_id.clone(),
                        ));
                    }
                    ExternalOutcomeDisposition::Resolved {
                        resolution,
                        source_revision_ref,
                        source_content_hash,
                    } => resolved_outcomes.push((
                        outcome.call_ref,
                        resolution,
                        source_revision_ref,
                        source_content_hash,
                    )),
                }
            }
        }
        if predecessor_termination.kind != RunTerminationKind::RuntimeFailure
            || !predecessor_events
                .iter()
                .any(|event| matches!(event.event, DomainEvent::RunRecoveryAborted { .. }))
        {
            return Err(EngineError::PredecessorIsNotRecoveryEligible(
                command.payload.predecessor_run_id.clone(),
            ));
        }

        let (input_message_id, input_payload_ref, input_content_hash, input_length) =
            predecessor_events
                .iter()
                .find_map(|event| match &event.event {
                    DomainEvent::UserMessageRecorded {
                        message_id,
                        payload_ref,
                        content_hash,
                        content_code_point_length,
                    } => Some((
                        message_id.clone(),
                        payload_ref.clone(),
                        content_hash.clone(),
                        *content_code_point_length,
                    )),
                    _ => None,
                })
                .ok_or_else(|| {
                    EngineError::ContinuationInputMissing(
                        command.payload.predecessor_run_id.clone(),
                    )
                })?;
        let input_bytes = self.payloads.open(
            &input_payload_ref,
            &command.payload.session_id,
            PayloadPurpose::UserInput,
        )?;
        let input_text = String::from_utf8(input_bytes).map_err(|_| {
            EngineError::ContinuationInputInvalidUtf8(command.payload.predecessor_run_id.clone())
        })?;
        if Sha256Digest::hash_bytes(input_text.as_bytes()) != input_content_hash
            || input_text.chars().count() as u64 != input_length
        {
            return Err(EngineError::ContinuationInputHashMismatch(
                command.payload.predecessor_run_id.clone(),
            ));
        }
        let root_subject =
            TraceRef::parse(input_message_id.as_str()).map_err(EngineError::identifier)?;
        let root_node = predecessor_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::LineageNodeCreated(node)
                    if node.kind == LineageNodeKind::CapturedSource
                        && node.subject_ref == root_subject
                        && node.content_hash == input_content_hash =>
                {
                    Some(node.clone())
                }
                _ => None,
            })
            .ok_or_else(|| {
                EngineError::ContinuationInputLineageMissing(
                    command.payload.predecessor_run_id.clone(),
                )
            })?;

        let run_id = RunId::generate();
        let turn_id = TurnId::generate();
        let model_call_ref = CallRef::generate();
        let model_attempt_id = ModelAttemptId::generate();
        let mut model_inputs = vec![ModelInput {
            role: ModelInputRole::User,
            content: input_text,
            content_hash: input_content_hash.clone(),
        }];
        let mut lineage_nodes = vec![root_node.clone()];
        let mut lineage_edges = Vec::new();
        let mut continuation_lineage_events = Vec::new();
        let verified_checkpoint = self.verified_recovery_checkpoint(
            &predecessor_events,
            &command.payload.session_id,
            &command.payload.predecessor_run_id,
            &root_node,
        )?;
        let adopted_checkpoint_ref = verified_checkpoint
            .as_ref()
            .map(|checkpoint| checkpoint.checkpoint_ref.clone());
        let mut adopted_context_nodes = Vec::new();
        if let Some(checkpoint) = verified_checkpoint {
            model_inputs.push(ModelInput {
                role: ModelInputRole::Assistant,
                content: checkpoint.content,
                content_hash: checkpoint.content_hash,
            });
            lineage_edges.push(checkpoint.lineage_edge);
            lineage_nodes.push(checkpoint.lineage_node.clone());
            adopted_context_nodes.push(checkpoint.lineage_node);
        }
        for (_call_ref, resolution, source_revision_ref, source_content_hash) in &resolved_outcomes
        {
            if *resolution != ExternalOutcomeResolution::Applied {
                continue;
            }
            let (payload_ref, content_length) = predecessor_events
                .iter()
                .find_map(|event| match &event.event {
                    DomainEvent::SourceCaptured {
                        source_revision_ref: captured_ref,
                        payload_ref,
                        content_hash,
                        content_code_point_length,
                        ..
                    } if captured_ref == source_revision_ref
                        && content_hash == source_content_hash =>
                    {
                        Some((payload_ref.clone(), *content_code_point_length))
                    }
                    _ => None,
                })
                .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
            let source_bytes = self.payloads.open(
                &payload_ref,
                &command.payload.session_id,
                PayloadPurpose::Source,
            )?;
            let source_text = String::from_utf8(source_bytes)
                .map_err(|_| EngineError::ExternalOutcomeSourceInvalidUtf8)?;
            if Sha256Digest::hash_bytes(source_text.as_bytes()) != *source_content_hash
                || source_text.chars().count() as u64 != content_length
            {
                return Err(EngineError::ExternalOutcomeSourceReferenceInvalid);
            }
            let source_subject =
                TraceRef::parse(source_revision_ref.as_str()).map_err(EngineError::identifier)?;
            let source_node = predecessor_events
                .iter()
                .find_map(|event| match &event.event {
                    DomainEvent::LineageNodeCreated(node)
                        if node.kind == LineageNodeKind::CapturedSource
                            && node.subject_ref == source_subject
                            && node.content_hash == *source_content_hash
                            && node.content_code_point_length == Some(content_length) =>
                    {
                        Some(node.clone())
                    }
                    _ => None,
                })
                .ok_or(EngineError::ExternalOutcomeSourceReferenceInvalid)?;
            model_inputs.push(ModelInput {
                role: ModelInputRole::Tool,
                content: source_text,
                content_hash: source_content_hash.clone(),
            });
            lineage_nodes.push(source_node.clone());
            adopted_context_nodes.push(source_node);
        }

        let input_context_node = if adopted_context_nodes.is_empty() {
            root_node
        } else {
            let combined_value = serde_json::json!({
                "inputs": model_inputs.iter().map(|input| serde_json::json!({
                    "role": input.role,
                    "contentHash": input.content_hash,
                })).collect::<Vec<_>>()
            });
            let combined_text =
                serde_json::to_string(&combined_value).map_err(EngineError::serialization)?;
            let combined_event_id = EventId::generate();
            let combined_trace_id = TraceEventId::generate();
            let combined_node = LineageNode {
                node_id: LineageNodeId::generate(),
                kind: LineageNodeKind::InputContribution,
                subject_ref: TraceRef::parse(model_call_ref.as_str())
                    .map_err(EngineError::identifier)?,
                content_hash: Sha256Digest::hash_bytes(combined_text.as_bytes()),
                content_code_point_length: Some(combined_text.chars().count() as u64),
                schema_ref: None,
                producer_trace_event_id: Some(combined_trace_id.clone()),
                created_by_event_id: combined_event_id.clone(),
                created_at: self.now(),
            };
            continuation_lineage_events.push(self.proposal_with_id(
                combined_event_id,
                &command.scope,
                &run_id,
                &turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(combined_node.clone()),
            ));
            for parent_node in std::iter::once(&root_node).chain(adopted_context_nodes.iter()) {
                let edge_event_id = EventId::generate();
                let edge = DerivationEdge {
                    edge_id: DerivationEdgeId::generate(),
                    child_node_id: combined_node.node_id.clone(),
                    parent_node_id: parent_node.node_id.clone(),
                    relation: DerivationRelation::CombinedFrom,
                    mappings: vec![LineageMapping {
                        child_selector: LineageSelector::Whole,
                        parent_selector: LineageSelector::Whole,
                    }],
                    producer_trace_event_id: combined_trace_id.clone(),
                    created_by_event_id: edge_event_id.clone(),
                };
                continuation_lineage_events.push(self.proposal_with_id(
                    edge_event_id,
                    &command.scope,
                    &run_id,
                    &turn_id,
                    Vec::new(),
                    DomainEvent::DerivationEdgeCreated(edge.clone()),
                ));
                lineage_edges.push(edge);
            }
            lineage_nodes.push(combined_node.clone());
            combined_node
        };

        let continuation = ContinuationRef {
            reason: ContinuationReason::RuntimeRecovery,
            predecessor_run_id: command.payload.predecessor_run_id.clone(),
            adopted_checkpoint_ref,
            adopted_message_ids: vec![input_message_id.clone()],
            adopted_source_revision_refs: resolved_outcomes
                .iter()
                .map(|(_, _, source_revision_ref, _)| source_revision_ref.clone())
                .collect(),
            adopted_call_refs: resolved_outcomes
                .iter()
                .map(|(call_ref, _, _, _)| call_ref.clone())
                .collect(),
            created_by: ActorRef::User {
                subject_id: USER_PRINCIPAL.to_owned(),
            },
        };
        let snapshot = RunSnapshot {
            snapshot_version: 1,
            base_agent_policy_hash: self.base_policy_hash.clone(),
            input_message_id,
            input_content_hash: input_content_hash.clone(),
            budgets: self.run_budgets.clone(),
            retry_policy: self.retry_policy.clone(),
            continuation: Some(continuation),
        };
        let snapshot_hash = snapshot.digest().map_err(EngineError::serialization)?;
        let model_context_event_id = EventId::generate();
        let (model_context_snapshot, model_request) = prepare_model_request(
            &run_id,
            &turn_id,
            &model_call_ref,
            &snapshot_hash,
            model_inputs,
            Vec::new(),
            model_context_event_id.clone(),
        )?;
        let request_hash = model_request_hash(&model_request)?;
        let model_context = normalize_model_context(
            diagnostic_context,
            &command.scope,
            &run_id,
            &turn_id,
            &model_call_ref,
            &command.command_id,
        )?;
        let model_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: model_context.clone(),
            parent_diagnostic_id: None,
            operation_kind: OperationKind::ModelAttempt,
            stage: OperationStage::ExternalCall,
            resource_refs: vec![model_call_ref.to_string(), model_attempt_id.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        let mut initial_events = vec![
            self.proposal(
                &command.scope,
                &run_id,
                &turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::ContinueRun,
                    actor: ActorRef::User {
                        subject_id: USER_PRINCIPAL.to_owned(),
                    },
                },
            ),
            self.proposal(
                &command.scope,
                &run_id,
                &turn_id,
                DomainEvent::RunSnapshotResolved {
                    snapshot,
                    snapshot_hash: snapshot_hash.clone(),
                },
            ),
        ];
        initial_events.append(&mut continuation_lineage_events);
        initial_events.extend([
            self.proposal(
                &command.scope,
                &run_id,
                &turn_id,
                DomainEvent::RunStarted {
                    snapshot_hash: snapshot_hash.clone(),
                },
            ),
            self.proposal_with_id(
                model_context_event_id,
                &command.scope,
                &run_id,
                &turn_id,
                Vec::new(),
                DomainEvent::ModelContextAssembled {
                    snapshot: model_context_snapshot.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &run_id,
                &turn_id,
                DomainEvent::ModelCallStarted {
                    call_ref: model_call_ref.clone(),
                    model_context_snapshot_id: model_context_snapshot.snapshot_id.clone(),
                    model_context_snapshot_hash: model_context_snapshot.snapshot_hash.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &run_id,
                &turn_id,
                DomainEvent::ModelAttemptStarted {
                    call_ref: model_call_ref.clone(),
                    attempt_id: model_attempt_id.clone(),
                    attempt: 1,
                    snapshot_hash: snapshot_hash.clone(),
                    request_hash,
                },
            ),
        ]);
        if let Err(error) =
            self.ledger
                .commit_command(CONTINUE_METHOD, USER_PRINCIPAL, command, initial_events)
        {
            self.finish_attempt_without_ledger(
                &model_diagnostic_id,
                ErrorCode::StorageCommitFailed,
                FailureClass::Storage,
                "recovery continuation events could not be committed",
            )?;
            return Err(error.into());
        }
        let cancellation = CancellationToken::new();
        self.register_cancellation(&run_id, cancellation.clone())?;
        let prepared = PreparedTextRun {
            scope: command.scope.clone(),
            session_id: command.payload.session_id.clone(),
            run_id,
            turn_id,
            model_call_ref,
            model_attempt_id,
            lineage_nodes,
            lineage_edges,
            input_context_node,
            model_request,
            model_context,
            model_diagnostic_id,
        };
        drop(owner);
        self.execute_prepared_text_run(prepared, cancellation)
    }

    pub fn submit_text_with_context(
        &self,
        command: &CommandEnvelope<SubmitTextCommand>,
        diagnostic_context: DiagnosticContext,
    ) -> Result<RunOutcome, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        match &command.scope {
            EventScope::Thread(_) => {}
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::SubmitRequiresThreadScope);
            }
        }
        if command.payload.text.is_empty() {
            return Err(EngineError::EmptyUserInput);
        }

        if let Some(receipt) =
            self.ledger
                .existing_command_receipt(USER_METHOD, USER_PRINCIPAL, command)?
        {
            let run_id = self.run_id_from_receipt(&receipt)?;
            return self.load_outcome(&run_id, &command.payload.session_id);
        }

        let run_id = RunId::generate();
        let turn_id = TurnId::generate();
        let user_message_id = MessageId::generate();
        let model_call_ref = CallRef::generate();
        let model_attempt_id = ModelAttemptId::generate();
        let model_context = normalize_model_context(
            diagnostic_context,
            &command.scope,
            &run_id,
            &turn_id,
            &model_call_ref,
            &command.command_id,
        )?;
        let model_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: model_context.clone(),
            parent_diagnostic_id: None,
            operation_kind: OperationKind::ModelAttempt,
            stage: OperationStage::ExternalCall,
            resource_refs: vec![model_call_ref.to_string(), model_attempt_id.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        let root_node_id = LineageNodeId::generate();
        let user_payload = match self.payloads.seal(
            &command.payload.session_id,
            PayloadPurpose::UserInput,
            "text/plain; charset=utf-8",
            command.payload.text.as_bytes(),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                self.finish_attempt_without_ledger(
                    &model_diagnostic_id,
                    ErrorCode::StorageCommitFailed,
                    FailureClass::Storage,
                    "user input payload could not be sealed",
                )?;
                return Err(error.into());
            }
        };
        let root_event_id = EventId::generate();
        let root_node = LineageNode {
            node_id: root_node_id.clone(),
            kind: LineageNodeKind::CapturedSource,
            subject_ref: TraceRef::parse(user_message_id.as_str())
                .map_err(EngineError::identifier)?,
            content_hash: user_payload.content_hash.clone(),
            content_code_point_length: Some(command.payload.text.chars().count() as u64),
            schema_ref: None,
            producer_trace_event_id: None,
            created_by_event_id: root_event_id.clone(),
            created_at: self.now(),
        };
        let input_content_hash = user_payload.content_hash.clone();
        let snapshot = RunSnapshot {
            snapshot_version: 1,
            base_agent_policy_hash: self.base_policy_hash.clone(),
            input_message_id: user_message_id.clone(),
            input_content_hash: input_content_hash.clone(),
            budgets: self.run_budgets.clone(),
            retry_policy: self.retry_policy.clone(),
            continuation: None,
        };
        let snapshot_hash = snapshot.digest().map_err(EngineError::serialization)?;
        let model_inputs = vec![ModelInput {
            role: ModelInputRole::User,
            content: command.payload.text.clone(),
            content_hash: input_content_hash.clone(),
        }];
        let model_context_event_id = EventId::generate();
        let (model_context_snapshot, model_request) = prepare_model_request(
            &run_id,
            &turn_id,
            &model_call_ref,
            &snapshot_hash,
            model_inputs,
            Vec::new(),
            model_context_event_id.clone(),
        )?;
        let request_hash = model_request_hash(&model_request)?;
        let initial_events = vec![
            EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: vec![user_payload.payload_ref.clone()],
                event: DomainEvent::UserMessageRecorded {
                    message_id: user_message_id,
                    payload_ref: user_payload.payload_ref,
                    content_hash: user_payload.content_hash.clone(),
                    content_code_point_length: command.payload.text.chars().count() as u64,
                },
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::RunSnapshotResolved {
                    snapshot,
                    snapshot_hash: snapshot_hash.clone(),
                },
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: root_event_id,
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::LineageNodeCreated(root_node.clone()),
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::RunStarted {
                    snapshot_hash: snapshot_hash.clone(),
                },
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: model_context_event_id,
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::ModelContextAssembled {
                    snapshot: model_context_snapshot.clone(),
                },
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::ModelCallStarted {
                    call_ref: model_call_ref.clone(),
                    model_context_snapshot_id: model_context_snapshot.snapshot_id.clone(),
                    model_context_snapshot_hash: model_context_snapshot.snapshot_hash.clone(),
                },
                occurred_at: self.now(),
            },
            EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::ModelAttemptStarted {
                    call_ref: model_call_ref.clone(),
                    attempt_id: model_attempt_id.clone(),
                    attempt: 1,
                    snapshot_hash: snapshot_hash.clone(),
                    request_hash,
                },
                occurred_at: self.now(),
            },
        ];
        if let Err(error) =
            self.ledger
                .commit_command(USER_METHOD, USER_PRINCIPAL, command, initial_events)
        {
            self.finish_attempt_without_ledger(
                &model_diagnostic_id,
                ErrorCode::StorageCommitFailed,
                FailureClass::Storage,
                "initial run events could not be committed",
            )?;
            return Err(error.into());
        }
        let cancellation = CancellationToken::new();
        self.register_cancellation(&run_id, cancellation.clone())?;
        let prepared = PreparedTextRun {
            scope: command.scope.clone(),
            session_id: command.payload.session_id.clone(),
            run_id,
            turn_id,
            model_call_ref,
            model_attempt_id,
            lineage_nodes: vec![root_node.clone()],
            lineage_edges: Vec::new(),
            input_context_node: root_node,
            model_request,
            model_context,
            model_diagnostic_id,
        };
        drop(_owner);
        self.execute_prepared_text_run(prepared, cancellation)
    }

    fn execute_prepared_text_run(
        &self,
        prepared: PreparedTextRun,
        cancellation: CancellationToken,
    ) -> Result<RunOutcome, EngineError> {
        let PreparedTextRun {
            scope,
            session_id,
            run_id,
            turn_id,
            model_call_ref,
            model_attempt_id,
            lineage_nodes,
            lineage_edges,
            input_context_node,
            model_request,
            model_context,
            model_diagnostic_id,
        } = prepared;
        let model_inputs = model_request.inputs.clone();
        let execution = self.invoke_model_with_retries(
            &scope,
            &session_id,
            &run_id,
            &turn_id,
            &model_call_ref,
            &input_context_node,
            &model_request,
            &cancellation,
            model_attempt_id,
            1,
            model_diagnostic_id,
            &model_context,
            None,
        )?;
        let ModelExecutionResult::Attempt(attempt_result) = execution else {
            let _owner = self
                .owner_lock
                .lock()
                .map_err(|_| EngineError::OwnerStateCorrupt)?;
            self.remove_cancellation(&run_id)?;
            return self.load_outcome(&run_id, &session_id);
        };
        let attempt_result = *attempt_result;
        let model_attempt_id = attempt_result.attempt_id;
        let model_attempt = attempt_result.attempt;
        let model_diagnostic_id = attempt_result.diagnostic_id;
        let provider_result = attempt_result.invocation.result;
        let failure_code = attempt_result.invocation.failure_code;
        let streamed_message = attempt_result.invocation.streamed_message;
        let cancellation_provider_request_id = match &provider_result {
            Ok(response) => Some(response.provider_request_id.clone()),
            Err(failure) => failure.provider_request_id.clone(),
        };
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        self.remove_cancellation(&run_id)?;
        if self.run_termination(&run_id)?.is_some() {
            self.finish_model_attempt_diagnostic_from_ledger(
                &model_diagnostic_id,
                &run_id,
                &model_call_ref,
                &model_attempt_id,
            )?;
            drop(owner);
            return self.load_outcome(&run_id, &session_id);
        }
        if let Some(stop_request) = self.stop_request(&run_id)? {
            self.commit_model_cancelled(
                &scope,
                &run_id,
                &turn_id,
                &stop_request,
                CancelledModelAttempt {
                    call_ref: &model_call_ref,
                    attempt_id: &model_attempt_id,
                    attempt: model_attempt,
                    provider_request_id: cancellation_provider_request_id,
                    usage: model_result_usage(&provider_result),
                    streamed_message: streamed_message.as_ref(),
                },
            )?;
            self.finish_model_attempt_diagnostic_from_ledger(
                &model_diagnostic_id,
                &run_id,
                &model_call_ref,
                &model_attempt_id,
            )?;
            drop(owner);
            return self.load_outcome(&run_id, &session_id);
        }

        if let Ok(response) = &provider_result {
            self.commit_model_attempt_completed(
                &scope,
                &run_id,
                &turn_id,
                &model_call_ref,
                &model_attempt_id,
                model_attempt,
                response,
            )?;
        }

        let tool_turn = match provider_result {
            Ok(response) => match response.directive {
                ModelDirective::FinalText { content } if !content.is_empty() => {
                    self.commit_final_text_or_reject(
                        &scope,
                        &session_id,
                        &run_id,
                        &turn_id,
                        &model_call_ref,
                        lineage_nodes.clone(),
                        lineage_edges.clone(),
                        input_context_node.node_id.clone(),
                        ExternalSideEffectStatus::none(self.now()),
                        &response.provider_request_id,
                        content,
                        &model_context,
                        &model_diagnostic_id,
                        streamed_message.as_ref(),
                    )?;
                    None
                }
                ModelDirective::FinalText { .. } => {
                    self.commit_model_failure(
                        &scope,
                        &run_id,
                        &turn_id,
                        &model_call_ref,
                        None,
                        "MODEL_EMPTY_FINAL",
                        "model returned an empty final response",
                        ErrorCode::ModelProtocolFailure,
                        streamed_message.as_ref(),
                        None,
                    )?;
                    None
                }
                ModelDirective::ToolCall {
                    tool_name,
                    arguments,
                } => Some((
                    response.provider_request_id,
                    vec![ModelToolCall {
                        provider_call_id: String::new(),
                        tool_name,
                        arguments,
                    }],
                )),
                ModelDirective::ToolCalls { calls } => Some((response.provider_request_id, calls)),
            },
            Err(failure) => {
                self.commit_model_failure(
                    &scope,
                    &run_id,
                    &turn_id,
                    &model_call_ref,
                    failure.provider_request_id,
                    &failure.stable_code,
                    &failure.safe_summary,
                    failure_code,
                    streamed_message.as_ref(),
                    Some(FailedModelAttempt {
                        attempt_id: &model_attempt_id,
                        attempt: model_attempt,
                        usage: failure.usage,
                    }),
                )?;
                None
            }
        };
        drop(owner);
        if let Some((provider_request_id, tool_calls)) = tool_turn {
            let tool_result = self.execute_tool_batch(
                &scope,
                &session_id,
                &run_id,
                &turn_id,
                &model_call_ref,
                lineage_nodes,
                lineage_edges,
                input_context_node,
                model_inputs,
                provider_request_id,
                tool_calls,
                ModelLoopState::default(),
                &model_context,
                &model_diagnostic_id,
            );
            self.finish_model_attempt_diagnostic_from_ledger(
                &model_diagnostic_id,
                &run_id,
                &model_call_ref,
                &model_attempt_id,
            )?;
            tool_result?;
            return self.load_outcome(&run_id, &session_id);
        }
        self.finish_model_attempt_diagnostic_from_ledger(
            &model_diagnostic_id,
            &run_id,
            &model_call_ref,
            &model_attempt_id,
        )?;
        self.load_outcome(&run_id, &session_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_model_with_retries(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        input_context_node: &LineageNode,
        request: &ModelRequest,
        cancellation: &CancellationToken,
        mut attempt_id: ModelAttemptId,
        mut attempt: u32,
        mut diagnostic_id: DiagnosticId,
        diagnostic_context: &DiagnosticContext,
        parent_diagnostic_id: Option<&DiagnosticId>,
    ) -> Result<ModelExecutionResult, EngineError> {
        let retry_policy = self.run_retry_policy(run_id)?;
        let budgets = self.run_budgets(run_id)?;
        let request_hash = model_request_hash(request)?;
        loop {
            let invocation = self.invoke_model_stream(
                scope,
                session_id,
                run_id,
                turn_id,
                model_call_ref,
                input_context_node,
                request,
                cancellation,
            )?;
            let decision = match &invocation.result {
                Ok(_) => ModelRetryDecision::Finish,
                Err(failure) => self.model_retry_decision(
                    run_id,
                    &retry_policy,
                    &budgets,
                    failure,
                    invocation.failure_code.clone(),
                    invocation.streamed_message.is_some(),
                    attempt,
                )?,
            };
            match decision {
                ModelRetryDecision::Finish => {
                    return Ok(ModelExecutionResult::Attempt(Box::new(
                        ModelAttemptResult {
                            invocation,
                            attempt_id,
                            attempt,
                            diagnostic_id,
                        },
                    )));
                }
                ModelRetryDecision::Retry { backoff_millis }
                | ModelRetryDecision::BudgetExhausted { backoff_millis }
                | ModelRetryDecision::DeadlineExhausted { backoff_millis } => {
                    let failure = match &invocation.result {
                        Err(failure) => failure,
                        Ok(_) => return Err(EngineError::ModelRetryStateInvalid),
                    };
                    let owner = self
                        .owner_lock
                        .lock()
                        .map_err(|_| EngineError::OwnerStateCorrupt)?;
                    if self.run_termination(run_id)?.is_some() {
                        self.finish_model_attempt_diagnostic_from_ledger(
                            &diagnostic_id,
                            run_id,
                            model_call_ref,
                            &attempt_id,
                        )?;
                        return Ok(ModelExecutionResult::Terminated);
                    }
                    if self.stop_request(run_id)?.is_some() {
                        drop(owner);
                        return Ok(ModelExecutionResult::Attempt(Box::new(
                            ModelAttemptResult {
                                invocation,
                                attempt_id,
                                attempt,
                                diagnostic_id,
                            },
                        )));
                    }
                    let retry_scheduled = matches!(decision, ModelRetryDecision::Retry { .. });
                    let attempt_failure = self.model_attempt_failed_proposal(
                        scope,
                        run_id,
                        turn_id,
                        model_call_ref,
                        &attempt_id,
                        attempt,
                        invocation.failure_code.clone(),
                        failure,
                        retry_scheduled,
                    );
                    if !retry_scheduled {
                        let exhaustion =
                            if matches!(decision, ModelRetryDecision::BudgetExhausted { .. }) {
                                ModelRetryExhaustion::Budget
                            } else {
                                ModelRetryExhaustion::Deadline
                            };
                        self.commit_model_retry_exhausted(
                            scope,
                            run_id,
                            turn_id,
                            model_call_ref,
                            failure.provider_request_id.clone(),
                            attempt_failure,
                            exhaustion,
                        )?;
                        self.finish_model_attempt_diagnostic_from_ledger(
                            &diagnostic_id,
                            run_id,
                            model_call_ref,
                            &attempt_id,
                        )?;
                        return Ok(ModelExecutionResult::Terminated);
                    }
                    let command = self.worker_command(
                        scope,
                        run_id,
                        &format!("model_attempt_{attempt}_failed_retrying"),
                    );
                    self.ledger.commit_command(
                        "worker.model_attempt_failed",
                        RUNTIME_PRINCIPAL,
                        &command,
                        vec![attempt_failure],
                    )?;
                    self.finish_model_attempt_diagnostic_from_ledger(
                        &diagnostic_id,
                        run_id,
                        model_call_ref,
                        &attempt_id,
                    )?;
                    drop(owner);
                    wait_for_retry_backoff(backoff_millis, cancellation);
                    let next_owner = self
                        .owner_lock
                        .lock()
                        .map_err(|_| EngineError::OwnerStateCorrupt)?;
                    if self.run_termination(run_id)?.is_some() {
                        return Ok(ModelExecutionResult::Terminated);
                    }
                    if let Some(stop_request) = self.stop_request(run_id)? {
                        self.commit_model_retry_wait_cancelled(
                            scope,
                            run_id,
                            turn_id,
                            model_call_ref,
                            &stop_request,
                        )?;
                        return Ok(ModelExecutionResult::Terminated);
                    }
                    if cancellation.is_cancelled() {
                        return Err(EngineError::ControlStateCorrupt);
                    }
                    attempt = attempt
                        .checked_add(1)
                        .ok_or(EngineError::ModelRetryStateInvalid)?;
                    attempt_id = ModelAttemptId::generate();
                    diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
                        context: diagnostic_context.clone(),
                        parent_diagnostic_id: parent_diagnostic_id.cloned(),
                        operation_kind: OperationKind::ModelAttempt,
                        stage: OperationStage::ExternalCall,
                        resource_refs: vec![model_call_ref.to_string(), attempt_id.to_string()],
                        started_at: self.now(),
                        attempt,
                        payload: None,
                    })?;
                    let started = self.proposal(
                        scope,
                        run_id,
                        turn_id,
                        DomainEvent::ModelAttemptStarted {
                            call_ref: model_call_ref.clone(),
                            attempt_id: attempt_id.clone(),
                            attempt,
                            snapshot_hash: request.run_snapshot_hash.clone(),
                            request_hash: request_hash.clone(),
                        },
                    );
                    let command = self.worker_command(
                        scope,
                        run_id,
                        &format!("model_attempt_{attempt}_started"),
                    );
                    self.ledger.commit_command(
                        "worker.model_attempt_started",
                        RUNTIME_PRINCIPAL,
                        &command,
                        vec![started],
                    )?;
                    drop(next_owner);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_model_stream(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        input_context_node: &LineageNode,
        request: &ModelRequest,
        cancellation: &CancellationToken,
    ) -> Result<ModelInvocationResult, EngineError> {
        self.validate_committed_model_request(request)?;
        let mut stream = match self.provider.stream(request, cancellation) {
            Ok(stream) => stream,
            Err(failure) => {
                return Ok(ModelInvocationResult {
                    result: Err(failure),
                    failure_code: ErrorCode::ModelProviderFailure,
                    streamed_message: None,
                });
            }
        };
        let mut accumulator = ModelStreamAccumulator::new();
        loop {
            let event = match stream.next_event(cancellation) {
                Ok(Some(event)) => event,
                Ok(None) => {
                    return Ok(stream_failure(
                        &accumulator,
                        "MODEL_STREAM_ENDED_EARLY",
                        "model stream ended without a completion event",
                        ErrorCode::ModelProtocolFailure,
                    ));
                }
                Err(failure) => {
                    if let (Some(started), Some(failed)) = (
                        accumulator.provider_request_id.as_ref(),
                        failure.provider_request_id.as_ref(),
                    ) && started != failed
                    {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_STREAM_REQUEST_ID_CHANGED",
                            "model stream changed its request identifier",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    return Ok(ModelInvocationResult {
                        result: Err(failure),
                        failure_code: ErrorCode::ModelProviderFailure,
                        streamed_message: accumulator.message,
                    });
                }
            };
            match event {
                ModelStreamEvent::Started {
                    provider_request_id,
                } => {
                    if provider_request_id.is_empty()
                        || accumulator.provider_request_id.is_some()
                        || !accumulator.full_content.is_empty()
                    {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_STREAM_START_INVALID",
                            "model stream start sequence is invalid",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    accumulator.provider_request_id = Some(provider_request_id);
                }
                ModelStreamEvent::TextDelta { content } => {
                    if accumulator.provider_request_id.is_none() || content.is_empty() {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_STREAM_DELTA_INVALID",
                            "model stream delta sequence is invalid",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    if accumulator.message.is_none() {
                        let message_id = MessageId::generate();
                        if !self.commit_stream_message_started(
                            scope,
                            run_id,
                            turn_id,
                            model_call_ref,
                            &message_id,
                        )? {
                            return Ok(cancelled_stream_result(&accumulator));
                        }
                        accumulator.message = Some(StreamedMessageState {
                            message_id,
                            stream_generation: STREAM_GENERATION,
                            delta_count: 0,
                            last_delta_hash: None,
                            last_checkpoint_ref: None,
                        });
                    }
                    accumulator.full_content.push_str(&content);
                    accumulator.transient_buffer.push_str(&content);
                    while let Some(prefix_length) =
                        durable_prefix_length(&accumulator.transient_buffer)
                    {
                        let segment = take_prefix(&mut accumulator.transient_buffer, prefix_length);
                        if !self.commit_stream_message_delta(
                            scope,
                            session_id,
                            run_id,
                            turn_id,
                            &mut accumulator,
                            &segment,
                        )? {
                            return Ok(cancelled_stream_result(&accumulator));
                        }
                    }
                }
                ModelStreamEvent::RecoveryCheckpoint {
                    provider_checkpoint_ref,
                    cumulative_content_hash,
                    content_code_point_length,
                } => {
                    if accumulator.provider_request_id.is_none()
                        || accumulator.message.is_none()
                        || accumulator.full_content.is_empty()
                    {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_RECOVERY_CHECKPOINT_SEQUENCE_INVALID",
                            "model recovery checkpoint sequence is invalid",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    if !accumulator.transient_buffer.is_empty() {
                        let remaining = accumulator.transient_buffer.len();
                        let segment = take_prefix(&mut accumulator.transient_buffer, remaining);
                        if !self.commit_stream_message_delta(
                            scope,
                            session_id,
                            run_id,
                            turn_id,
                            &mut accumulator,
                            &segment,
                        )? {
                            return Ok(cancelled_stream_result(&accumulator));
                        }
                    }
                    if Sha256Digest::hash_bytes(accumulator.durable_content.as_bytes())
                        != cumulative_content_hash
                        || accumulator.durable_content.chars().count() as u64
                            != content_code_point_length
                    {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_RECOVERY_CHECKPOINT_CONTENT_MISMATCH",
                            "model recovery checkpoint does not match durable stream content",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    if !self.commit_stream_recovery_checkpoint(
                        scope,
                        run_id,
                        turn_id,
                        model_call_ref,
                        input_context_node,
                        &accumulator,
                        provider_checkpoint_ref,
                        cumulative_content_hash,
                        content_code_point_length,
                    )? {
                        return Ok(cancelled_stream_result(&accumulator));
                    }
                }
                ModelStreamEvent::Completed { response } => {
                    if accumulator.provider_request_id.as_deref()
                        != Some(response.provider_request_id.as_str())
                    {
                        return Ok(stream_failure(
                            &accumulator,
                            "MODEL_STREAM_REQUEST_ID_CHANGED",
                            "model stream changed its request identifier",
                            ErrorCode::ModelProtocolFailure,
                        ));
                    }
                    match &response.directive {
                        ModelDirective::FinalText { content }
                            if accumulator.message.is_some()
                                && content != &accumulator.full_content =>
                        {
                            return Ok(stream_failure(
                                &accumulator,
                                "MODEL_STREAM_CONTENT_MISMATCH",
                                "model stream completion does not match its text deltas",
                                ErrorCode::ModelProtocolFailure,
                            ));
                        }
                        ModelDirective::ToolCall { .. } | ModelDirective::ToolCalls { .. }
                            if accumulator.message.is_some() =>
                        {
                            return Ok(stream_failure(
                                &accumulator,
                                "MODEL_STREAM_DIRECTIVE_MISMATCH",
                                "model stream mixed text with a Tool call",
                                ErrorCode::ModelProtocolFailure,
                            ));
                        }
                        ModelDirective::FinalText { .. }
                        | ModelDirective::ToolCall { .. }
                        | ModelDirective::ToolCalls { .. } => {}
                    }
                    if !accumulator.transient_buffer.is_empty() {
                        let remaining = accumulator.transient_buffer.len();
                        let segment = take_prefix(&mut accumulator.transient_buffer, remaining);
                        if !self.commit_stream_message_delta(
                            scope,
                            session_id,
                            run_id,
                            turn_id,
                            &mut accumulator,
                            &segment,
                        )? {
                            return Ok(cancelled_stream_result(&accumulator));
                        }
                    }
                    return Ok(ModelInvocationResult {
                        result: Ok(response),
                        failure_code: ErrorCode::ModelProviderFailure,
                        streamed_message: accumulator.message,
                    });
                }
            }
        }
    }

    fn validate_committed_model_request(&self, request: &ModelRequest) -> Result<(), EngineError> {
        let events = self.run_events(&request.run_id)?;
        let snapshots = events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::ModelContextAssembled { snapshot }
                    if snapshot.snapshot_id == request.model_context_snapshot_id =>
                {
                    Some(snapshot)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let snapshot = match snapshots.as_slice() {
            [snapshot] => *snapshot,
            [] => {
                return Err(EngineError::ModelContextSnapshotMissing(
                    request.model_context_snapshot_id.clone(),
                ));
            }
            _ => {
                return Err(EngineError::ModelContextSnapshotDuplicated(
                    request.model_context_snapshot_id.clone(),
                ));
            }
        };
        request
            .validate_for_snapshot(snapshot)
            .map_err(EngineError::model_request)?;
        let matching_starts = events
            .iter()
            .filter(|event| {
                matches!(
                    &event.event,
                    DomainEvent::ModelCallStarted {
                        call_ref,
                        model_context_snapshot_id,
                        model_context_snapshot_hash,
                    } if call_ref == &request.call_ref
                        && model_context_snapshot_id == &request.model_context_snapshot_id
                        && model_context_snapshot_hash == &request.model_context_snapshot_hash
                )
            })
            .count();
        if matching_starts != 1 {
            return Err(EngineError::ModelCallSnapshotBindingInvalid(
                request.call_ref.clone(),
            ));
        }
        Ok(())
    }

    fn commit_stream_message_started(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        message_id: &MessageId,
    ) -> Result<bool, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if self.run_termination(run_id)?.is_some() || self.stop_request(run_id)?.is_some() {
            return Ok(false);
        }
        let snapshot_hash = self.run_snapshot_hash(run_id)?;
        let event = self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::MessageStarted {
                message_id: message_id.clone(),
                model_call_ref: model_call_ref.clone(),
                snapshot_hash,
                stream_generation: STREAM_GENERATION,
                stream_policy_version: STREAM_POLICY_VERSION,
                content_type: MessageContentType::Text,
            },
        );
        let command = self.worker_command(scope, run_id, "message_started");
        self.ledger.commit_command(
            "worker.message_started",
            RUNTIME_PRINCIPAL,
            &command,
            vec![event],
        )?;
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_stream_message_delta(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        accumulator: &mut ModelStreamAccumulator,
        content: &str,
    ) -> Result<bool, EngineError> {
        if content.is_empty() {
            return Err(EngineError::EmptyStreamDelta);
        }
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if self.run_termination(run_id)?.is_some() || self.stop_request(run_id)?.is_some() {
            return Ok(false);
        }
        let message = accumulator
            .message
            .as_ref()
            .ok_or(EngineError::StreamMessageMissing)?;
        let payload = self.payloads.seal(
            session_id,
            PayloadPurpose::Message,
            "text/plain; charset=utf-8",
            content.as_bytes(),
        )?;
        let mut cumulative = accumulator.durable_content.clone();
        let code_point_start = cumulative.chars().count() as u64;
        cumulative.push_str(content);
        let code_point_end = cumulative.chars().count() as u64;
        let checkpoint_ref = CheckpointRef::generate();
        let event = self.proposal_with_id(
            EventId::generate(),
            scope,
            run_id,
            turn_id,
            vec![payload.payload_ref.clone()],
            DomainEvent::MessageDelta {
                message_id: message.message_id.clone(),
                stream_generation: message.stream_generation,
                delta_index: message.delta_count,
                payload_ref: payload.payload_ref,
                delta_content_hash: payload.content_hash.clone(),
                cumulative_content_hash: Sha256Digest::hash_bytes(cumulative.as_bytes()),
                code_point_start,
                code_point_end,
                previous_delta_hash: message.last_delta_hash.clone(),
                checkpoint_ref: checkpoint_ref.clone(),
            },
        );
        let command = self.worker_command(
            scope,
            run_id,
            &format!("message_delta_{}", message.delta_count),
        );
        self.ledger.commit_command(
            "worker.message_delta",
            RUNTIME_PRINCIPAL,
            &command,
            vec![event],
        )?;
        accumulator.durable_content = cumulative;
        let message = accumulator
            .message
            .as_mut()
            .ok_or(EngineError::StreamMessageMissing)?;
        message.delta_count += 1;
        message.last_delta_hash = Some(payload.content_hash);
        message.last_checkpoint_ref = Some(checkpoint_ref);
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_stream_recovery_checkpoint(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        input_context_node: &LineageNode,
        accumulator: &ModelStreamAccumulator,
        provider_checkpoint_ref: ProviderCheckpointRef,
        cumulative_content_hash: Sha256Digest,
        content_code_point_length: u64,
    ) -> Result<bool, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if self.run_termination(run_id)?.is_some() || self.stop_request(run_id)?.is_some() {
            return Ok(false);
        }
        let provider_request_id = accumulator
            .provider_request_id
            .clone()
            .ok_or(EngineError::StreamRecoveryCheckpointStateInvalid)?;
        let message = accumulator
            .message
            .as_ref()
            .ok_or(EngineError::StreamRecoveryCheckpointStateInvalid)?;
        let checkpoint_ref = message
            .last_checkpoint_ref
            .clone()
            .ok_or(EngineError::StreamRecoveryCheckpointStateInvalid)?;
        if message.delta_count == 0 || content_code_point_length == 0 {
            return Err(EngineError::StreamRecoveryCheckpointStateInvalid);
        }

        let checkpoint_event_id = EventId::generate();
        let node_event_id = EventId::generate();
        let edge_event_id = EventId::generate();
        let trace_event_id = TraceEventId::generate();
        let lineage_node = LineageNode {
            node_id: LineageNodeId::generate(),
            kind: LineageNodeKind::ModelGeneration,
            subject_ref: TraceRef::parse(checkpoint_ref.as_str())
                .map_err(EngineError::identifier)?,
            content_hash: cumulative_content_hash.clone(),
            content_code_point_length: Some(content_code_point_length),
            schema_ref: None,
            producer_trace_event_id: Some(trace_event_id.clone()),
            created_by_event_id: node_event_id.clone(),
            created_at: self.now(),
        };
        let lineage_edge = DerivationEdge {
            edge_id: DerivationEdgeId::generate(),
            child_node_id: lineage_node.node_id.clone(),
            parent_node_id: input_context_node.node_id.clone(),
            relation: DerivationRelation::DerivedFrom,
            mappings: vec![LineageMapping {
                child_selector: LineageSelector::Whole,
                parent_selector: LineageSelector::Whole,
            }],
            producer_trace_event_id: trace_event_id,
            created_by_event_id: edge_event_id.clone(),
        };
        let events = vec![
            self.proposal_with_id(
                checkpoint_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelRecoveryCheckpointVerified {
                    call_ref: model_call_ref.clone(),
                    message_id: message.message_id.clone(),
                    checkpoint_ref,
                    provider_request_id,
                    provider_checkpoint_ref,
                    cumulative_content_hash,
                    content_code_point_length,
                    delta_count: message.delta_count,
                    lineage_node_id: lineage_node.node_id.clone(),
                },
            ),
            self.proposal_with_id(
                node_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(lineage_node),
            ),
            self.proposal_with_id(
                edge_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(lineage_edge),
            ),
        ];
        let command = self.worker_command(
            scope,
            run_id,
            &format!("model_recovery_checkpoint_{}", message.delta_count),
        );
        self.ledger.commit_command(
            "worker.model_recovery_checkpoint",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(true)
    }

    pub fn request_stop(
        &self,
        command: &CommandEnvelope<StopRunCommand>,
    ) -> Result<CommitReceipt, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        match &command.scope {
            EventScope::Thread(_) => {}
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::StopRequiresThreadScope);
            }
        }
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt(STOP_METHOD, USER_PRINCIPAL, command)?
        {
            return Ok(receipt);
        }

        let run_events = self.run_events(&command.payload.run_id)?;
        if run_events.iter().any(|event| event.scope != command.scope) {
            return Err(EngineError::RunScopeMismatch(
                command.payload.run_id.clone(),
            ));
        }
        if run_events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::RunTerminated(_)))
        {
            return Err(EngineError::RunAlreadyTerminal(
                command.payload.run_id.clone(),
            ));
        }
        if run_events
            .iter()
            .any(|event| matches!(event.event, DomainEvent::RunStopRequested { .. }))
        {
            return Err(EngineError::StopAlreadyRequested(
                command.payload.run_id.clone(),
            ));
        }
        if let Some(interaction) = self
            .pending_interactions()?
            .into_iter()
            .find(|view| view.interaction.run_id == command.payload.run_id)
        {
            return self.commit_stop_waiting_interaction(
                command,
                &interaction.interaction,
                &run_events,
            );
        }
        let turn_id = run_events
            .iter()
            .find_map(|event| event.turn_id.clone())
            .ok_or(EngineError::CommittedRunMissing)?;
        let affected_call_refs = Self::active_call_refs(&run_events);
        if affected_call_refs.is_empty() {
            return Err(EngineError::RunHasNoCancellableCall(
                command.payload.run_id.clone(),
            ));
        }
        let cancellation = self
            .active_cancellations
            .lock()
            .map_err(|_| EngineError::ControlStateCorrupt)?
            .get(&command.payload.run_id)
            .cloned();
        let action_id = UserActionId::generate();
        let requested_at = self.now();
        let external_side_effect_status = self.run_external_effect_status(&run_events);
        let actor = ActorRef::User {
            subject_id: USER_PRINCIPAL.to_owned(),
        };
        let events = vec![
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: action_id.clone(),
                    action: UserActionKind::StopRun,
                    actor,
                },
            ),
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::RunStopRequested {
                    action_id,
                    requested_at,
                    affected_call_refs,
                    external_side_effect_status,
                },
            ),
            self.proposal(
                &command.scope,
                &command.payload.run_id,
                &turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::Cancelling,
                },
            ),
        ];
        let receipt = self
            .ledger
            .commit_command(STOP_METHOD, USER_PRINCIPAL, command, events)?;
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
        Ok(receipt)
    }

    pub fn recover_incomplete_runs(&self) -> Result<Vec<RecoveryRecord>, EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        let active = self
            .active_cancellations
            .lock()
            .map_err(|_| EngineError::ControlStateCorrupt)?;
        if !active.is_empty() {
            return Err(EngineError::RecoveryWhileWorkersActive);
        }
        drop(active);

        let waiting_runs: BTreeSet<_> = self
            .pending_interactions()?
            .into_iter()
            .map(|view| view.interaction.run_id)
            .collect();

        let mut events_by_run: BTreeMap<RunId, Vec<EventEnvelope>> = BTreeMap::new();
        for event in self.ledger.replay(None, 10_000)? {
            if let Some(run_id) = event.run_id.clone() {
                events_by_run.entry(run_id).or_default().push(event);
            }
        }

        let mut recovered = Vec::new();
        for (run_id, run_events) in events_by_run {
            let open_outcome_queries = Self::active_outcome_queries(&run_events)?;
            if !open_outcome_queries.is_empty() {
                let scope = run_events
                    .first()
                    .map(|event| event.scope.clone())
                    .ok_or(EngineError::CommittedRunMissing)?;
                let turn_id = run_turn_id(&run_events)?;
                let mut aborted_queries = Vec::new();
                let mut proposals = Vec::new();
                for (query_call_ref, (call_ref, operation_ref)) in open_outcome_queries {
                    let event_id = EventId::generate();
                    proposals.push(self.proposal_with_id(
                        event_id.clone(),
                        &scope,
                        &run_id,
                        &turn_id,
                        Vec::new(),
                        DomainEvent::ExternalOutcomeQueryAborted {
                            query_call_ref: query_call_ref.clone(),
                            call_ref: call_ref.clone(),
                            operation_ref,
                            reason_code: "RUNTIME_RESTART".to_owned(),
                        },
                    ));
                    aborted_queries.push((query_call_ref, call_ref, event_id));
                }
                let command = self.worker_command(&scope, &run_id, "outcome_query_restart");
                self.ledger.commit_command(
                    "recovery.abort_outcome_queries",
                    RUNTIME_PRINCIPAL,
                    &command,
                    proposals,
                )?;
                self.finish_recovered_outcome_query_diagnostics(&run_id, &aborted_queries)?;
            }
            let started = run_events
                .iter()
                .any(|event| matches!(event.event, DomainEvent::RunStarted { .. }));
            let terminal = run_events
                .iter()
                .any(|event| matches!(event.event, DomainEvent::RunTerminated(_)));
            if !started || terminal {
                continue;
            }
            if waiting_runs.contains(&run_id) {
                continue;
            }
            let scope = run_events
                .first()
                .map(|event| event.scope.clone())
                .ok_or(EngineError::CommittedRunMissing)?;
            let turn_id = run_events
                .iter()
                .find_map(|event| event.turn_id.clone())
                .ok_or(EngineError::CommittedRunMissing)?;
            let active_calls = Self::active_calls(&run_events);
            let active_model_attempts = Self::active_model_attempts(&run_events)?;
            let active_tool_attempts = Self::active_tool_attempts(&run_events)?;
            let affected_call_refs: Vec<_> = active_calls.keys().cloned().collect();
            let side_effect_status = self.run_external_effect_status(&run_events);
            let active_message = Self::active_streamed_message(&run_events)?;
            let mut proposals = Vec::new();
            for (call_ref, (attempt_id, attempt)) in active_model_attempts {
                proposals.push(self.proposal(
                    &scope,
                    &run_id,
                    &turn_id,
                    DomainEvent::ModelAttemptAborted {
                        call_ref,
                        attempt_id,
                        attempt,
                        provider_request_id: None,
                        reason_code: "RUNTIME_RESTART".to_owned(),
                        usage: ModelUsage::default(),
                    },
                ));
            }
            for (
                call_ref,
                (attempt_id, attempt, effect_class, operation_ref, idempotency_key_hash),
            ) in active_tool_attempts
            {
                let attempt_status = match effect_class {
                    ToolEffectClass::ReadOnly => self.side_effect_status_with_operation(
                        ExternalEffectState::NotApplicable,
                        Some(idempotency_key_hash),
                        operation_ref,
                    ),
                    ToolEffectClass::LocalMutation
                    | ToolEffectClass::IdempotentExternalMutation
                    | ToolEffectClass::NonIdempotentExternalMutation => self
                        .side_effect_status_with_operation(
                            ExternalEffectState::OutcomeUnknown,
                            Some(idempotency_key_hash),
                            operation_ref,
                        ),
                };
                proposals.push(self.proposal(
                    &scope,
                    &run_id,
                    &turn_id,
                    DomainEvent::ToolAttemptAborted {
                        call_ref,
                        attempt_id,
                        attempt,
                        reason_code: "RUNTIME_RESTART".to_owned(),
                        side_effect_status: attempt_status,
                    },
                ));
            }
            for (call_ref, call_kind) in active_calls {
                let event = match call_kind {
                    ActiveCallKind::Model => DomainEvent::ModelCallAborted {
                        call_ref,
                        provider_request_id: None,
                        reason_code: "RUNTIME_RESTART".to_owned(),
                        error: None,
                    },
                    ActiveCallKind::Tool => DomainEvent::ToolCallAborted {
                        call_ref,
                        tool_error_code: match side_effect_status.state {
                            ExternalEffectState::OutcomeUnknown => {
                                "RUNTIME_RESTART_OUTCOME_UNKNOWN".to_owned()
                            }
                            ExternalEffectState::NotApplicable
                            | ExternalEffectState::NotDispatched
                            | ExternalEffectState::KnownNotApplied
                            | ExternalEffectState::Applied => "RUNTIME_RESTART_ABORTED".to_owned(),
                        },
                        side_effect_status: side_effect_status.clone(),
                    },
                };
                proposals.push(self.proposal(&scope, &run_id, &turn_id, event));
            }
            if let Some(message) = active_message.as_ref() {
                proposals.push(self.message_aborted_proposal(
                    &scope,
                    &run_id,
                    &turn_id,
                    message,
                    SerializedError {
                        code: ErrorCode::RuntimeRestartInterrupted,
                        safe_summary: "runtime restart interrupted the model stream".to_owned(),
                        context: DiagnosticContext {
                            thread_id: match &scope {
                                EventScope::Thread(id) => Some(id.clone()),
                                EventScope::Profile(_)
                                | EventScope::Workspace(_)
                                | EventScope::Session(_) => None,
                            },
                            run_id: Some(run_id.clone()),
                            turn_id: Some(turn_id.clone()),
                            call_ref: affected_call_refs.first().cloned(),
                            ..DiagnosticContext::default()
                        },
                    },
                ));
            }
            let recovery_event_id = EventId::generate();
            let termination = RunTermination {
                kind: RunTerminationKind::RuntimeFailure,
                terminal_status: RunStatus::Aborted,
                initiator: ActorRef::Runtime,
                requested_at: None,
                effective_at: self.now(),
                last_committed_event_id: recovery_event_id.clone(),
                last_checkpoint_ref: active_message.and_then(|message| message.last_checkpoint_ref),
                error_ref: Some(ErrorRef::generate()),
                affected_call_refs: affected_call_refs.clone(),
                partial_artifact_refs: Vec::new(),
                external_side_effect_status: side_effect_status,
            };
            proposals.push(self.proposal_with_id(
                recovery_event_id,
                &scope,
                &run_id,
                &turn_id,
                Vec::new(),
                DomainEvent::RunRecoveryAborted {
                    reason_code: "RUNTIME_RESTART".to_owned(),
                    interrupted_call_refs: affected_call_refs,
                },
            ));
            proposals.push(self.proposal(
                &scope,
                &run_id,
                &turn_id,
                DomainEvent::RunTerminated(termination.clone()),
            ));
            let command = self.worker_command(&scope, &run_id, "RUNTIME_RESTART");
            self.ledger.commit_command(
                "recovery.abort_incomplete",
                RUNTIME_PRINCIPAL,
                &command,
                proposals,
            )?;
            self.finish_recovered_diagnostics(&run_id)?;
            recovered.push(RecoveryRecord {
                run_id,
                termination,
            });
        }
        Ok(recovered)
    }

    fn active_outcome_queries(
        events: &[EventEnvelope],
    ) -> Result<BTreeMap<CallRef, (CallRef, ExternalOperationRef)>, EngineError> {
        let mut active = BTreeMap::new();
        for event in events {
            match &event.event {
                DomainEvent::ExternalOutcomeQueryStarted {
                    query_call_ref,
                    call_ref,
                    operation_ref,
                    ..
                } => {
                    if active
                        .insert(
                            query_call_ref.clone(),
                            (call_ref.clone(), operation_ref.clone()),
                        )
                        .is_some()
                    {
                        return Err(EngineError::RecoveryOutcomeQueryStateInvalid);
                    }
                }
                DomainEvent::ExternalOutcomeQueryCompleted { query_call_ref, .. }
                | DomainEvent::ExternalOutcomeQueryFailed { query_call_ref, .. }
                | DomainEvent::ExternalOutcomeQueryAborted { query_call_ref, .. } => {
                    match active.remove(query_call_ref) {
                        Some(_) => {}
                        None => return Err(EngineError::RecoveryOutcomeQueryStateInvalid),
                    }
                }
                _ => {}
            }
        }
        Ok(active)
    }

    fn finish_recovered_outcome_query_diagnostics(
        &self,
        run_id: &RunId,
        aborted_queries: &[(CallRef, CallRef, EventId)],
    ) -> Result<(), EngineError> {
        let started = self.diagnostics.query(&DiagnosticQuery {
            run_id: Some(run_id.clone()),
            operation_kind: Some(OperationKind::ExternalOutcomeQuery),
            status: Some(DiagnosticStatus::Started),
            ..DiagnosticQuery::default()
        })?;
        for diagnostic in started {
            let query_call_ref = diagnostic
                .call_ref
                .as_ref()
                .ok_or(EngineError::DiagnosticRecordMissingCallRef)?;
            let (_, original_call_ref, event_id) = aborted_queries
                .iter()
                .find(|(query_ref, _, _)| query_ref == query_call_ref)
                .ok_or(EngineError::RecoveryOutcomeQueryStateInvalid)?;
            let original_status = self
                .external_outcome(run_id, original_call_ref)?
                .original_status;
            self.diagnostics.finish(
                &diagnostic.diagnostic_id,
                TerminalDiagnostic {
                    status: DiagnosticStatus::Abandoned,
                    ended_at: self.now().max(diagnostic.started_at),
                    ledger_event_refs: vec![event_id.clone()],
                    outcome: DiagnosticOutcome::default(),
                    failure: Some(DiagnosticFailure {
                        error_code: ErrorCode::RuntimeRestartInterrupted,
                        failure_class: FailureClass::Runtime,
                        safe_summary: "runtime restart interrupted the outcome query".to_owned(),
                        cause_diagnostic_id: None,
                        provider_error_ref: None,
                        external_side_effect_status: original_status,
                    }),
                },
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_tool_batch(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        first_model_call_ref: &CallRef,
        input_nodes: Vec<LineageNode>,
        input_edges: Vec<DerivationEdge>,
        input_context_node: LineageNode,
        model_inputs: Vec<ModelInput>,
        provider_request_id: String,
        tool_calls: Vec<ModelToolCall>,
        loop_state: ModelLoopState,
        diagnostic_context: &DiagnosticContext,
        parent_diagnostic_id: &DiagnosticId,
    ) -> Result<(), EngineError> {
        if tool_calls.is_empty() {
            self.commit_model_failure(
                scope,
                run_id,
                turn_id,
                first_model_call_ref,
                Some(provider_request_id),
                "MODEL_TOOL_CALLS_EMPTY",
                "model returned an empty Tool call list",
                ErrorCode::ModelProtocolFailure,
                None,
                None,
            )?;
            return Ok(());
        }

        let multiple = tool_calls.len() > 1;
        let mut provider_call_ids = BTreeSet::new();
        let mut planned = VecDeque::with_capacity(tool_calls.len());
        for call in tool_calls {
            let call_ref = CallRef::generate();
            let provider_call_id = if !multiple && call.provider_call_id.is_empty() {
                legacy_provider_call_id(&call_ref)
            } else {
                call.provider_call_id
            };
            if provider_call_id.is_empty() || !provider_call_ids.insert(provider_call_id.clone()) {
                self.commit_model_failure(
                    scope,
                    run_id,
                    turn_id,
                    first_model_call_ref,
                    Some(provider_request_id),
                    "MODEL_TOOL_CALL_ID_INVALID",
                    "model returned an empty or repeated Tool call identifier",
                    ErrorCode::ModelProtocolFailure,
                    None,
                    None,
                )?;
                return Ok(());
            }
            planned.push_back(PlannedToolCall {
                call_ref,
                provider_call_id,
                tool_name: call.tool_name,
                arguments: call.arguments,
                persisted: false,
            });
        }

        let mut batch_preapproved = false;
        let invalid_index = planned.iter().position(|call| {
            self.tools
                .resolve_permission_scope(&call.tool_name, &call.arguments)
                .is_err()
        });
        if let Some(invalid_index) = invalid_index {
            let invalid = planned
                .remove(invalid_index)
                .ok_or(EngineError::ControlStateCorrupt)?;
            planned.clear();
            planned.push_back(invalid);
        } else {
            let mut decisions = Vec::with_capacity(planned.len());
            let mut non_allow_index = None;
            for (index, call) in planned.iter().enumerate() {
                let (descriptor, permission_scope) = self
                    .tools
                    .resolve_permission_scope(&call.tool_name, &call.arguments)
                    .map_err(|_| EngineError::ControlStateCorrupt)?;
                let decision = self.permission_policy.decide(&ToolPermissionRequest {
                    run_id: run_id.clone(),
                    turn_id: turn_id.clone(),
                    call_ref: call.call_ref.clone(),
                    descriptor: descriptor.clone(),
                    permission_scope,
                });
                match decision {
                    Ok(decision) => {
                        if decision != PermissionDecision::Allow && non_allow_index.is_none() {
                            non_allow_index = Some(index);
                        }
                        decisions.push((decision, descriptor.effect_class));
                    }
                    Err(_) => {
                        non_allow_index = Some(index);
                        break;
                    }
                }
            }
            if decisions.len() != planned.len() {
                let index = non_allow_index.ok_or(EngineError::ControlStateCorrupt)?;
                let failed = planned
                    .remove(index)
                    .ok_or(EngineError::ControlStateCorrupt)?;
                planned.clear();
                planned.push_back(failed);
            } else if decisions
                .iter()
                .all(|(decision, _)| *decision == PermissionDecision::Ask)
            {
                let effect_class = decisions
                    .first()
                    .map(|(_, effect_class)| *effect_class)
                    .ok_or(EngineError::ControlStateCorrupt)?;
                if decisions
                    .iter()
                    .any(|(_, candidate)| *candidate != effect_class)
                {
                    self.commit_model_failure(
                        scope,
                        run_id,
                        turn_id,
                        first_model_call_ref,
                        Some(provider_request_id),
                        "TOOL_PERMISSION_BATCH_RISK_MISMATCH",
                        "Tool calls with different effect classes cannot share one approval",
                        ErrorCode::InvalidStateTransition,
                        None,
                        None,
                    )?;
                    return Ok(());
                }
                return self.request_tool_batch_interaction(
                    scope,
                    session_id,
                    run_id,
                    turn_id,
                    first_model_call_ref,
                    &input_context_node,
                    provider_request_id,
                    planned,
                    diagnostic_context,
                    parent_diagnostic_id,
                );
            } else if let Some(index) = non_allow_index {
                if planned.len() > 1 {
                    self.commit_model_failure(
                        scope,
                        run_id,
                        turn_id,
                        first_model_call_ref,
                        Some(provider_request_id),
                        "TOOL_PERMISSION_BATCH_MIXED",
                        "Tool calls with different permission decisions cannot share one approval",
                        ErrorCode::InvalidStateTransition,
                        None,
                        None,
                    )?;
                    return Ok(());
                }
                let _ = index;
            } else {
                batch_preapproved = true;
            }
        }

        let batch = ToolBatchState {
            pending: planned,
            results: Vec::new(),
            observation_nodes: Vec::new(),
            model_call_completed: false,
            side_effect_statuses: Vec::new(),
            preapproved: batch_preapproved,
        };
        self.execute_tool_turn(
            scope,
            session_id,
            run_id,
            turn_id,
            first_model_call_ref,
            input_nodes,
            input_edges,
            input_context_node,
            model_inputs,
            provider_request_id,
            batch,
            loop_state,
            diagnostic_context,
            parent_diagnostic_id,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn request_tool_batch_interaction(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        input_context_node: &LineageNode,
        provider_request_id: String,
        planned: VecDeque<PlannedToolCall>,
        diagnostic_context: &DiagnosticContext,
        parent_diagnostic_id: &DiagnosticId,
    ) -> Result<(), EngineError> {
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if self.run_termination(run_id)?.is_some() {
            return Ok(());
        }
        if let Some(stop_request) = self.stop_request(run_id)? {
            self.commit_model_retry_wait_cancelled(
                scope,
                run_id,
                turn_id,
                model_call_ref,
                &stop_request,
            )?;
            return Ok(());
        }

        let interaction_id = InteractionId::generate();
        let checkpoint_ref = CheckpointRef::generate();
        let snapshot_hash = self.run_snapshot_hash(run_id)?;
        let mut permission_scopes = Vec::with_capacity(planned.len());
        let mut tool_call_refs = Vec::with_capacity(planned.len());
        let mut persisted_calls = Vec::with_capacity(planned.len());
        let mut lineage_events = Vec::with_capacity(planned.len() * 2);
        let mut started_events = Vec::with_capacity(planned.len());
        let mut validation_diagnostics = Vec::with_capacity(planned.len());

        for call in planned {
            let (descriptor, permission_scope) = self
                .tools
                .resolve_permission_scope(&call.tool_name, &call.arguments)
                .map_err(|_| EngineError::ControlStateCorrupt)?;
            let argument_bytes =
                serde_json::to_vec(&call.arguments).map_err(EngineError::serialization)?;
            let argument_hash = Sha256Digest::hash_bytes(&argument_bytes);
            let argument_payload = self.payloads.seal(
                session_id,
                PayloadPurpose::ToolIntent,
                "application/json",
                &argument_bytes,
            )?;
            if argument_payload.content_hash != argument_hash {
                return Err(EngineError::InteractionRequestPayloadMismatch);
            }
            let idempotency_key_hash = Sha256Digest::hash_bytes(
                format!("{}\0{}", call.call_ref.as_str(), argument_hash.as_str()).as_bytes(),
            );
            let operation_ref = matches!(
                descriptor.effect_class,
                ToolEffectClass::IdempotentExternalMutation
                    | ToolEffectClass::NonIdempotentExternalMutation
            )
            .then(ExternalOperationRef::generate);
            let intent_value = serde_json::json!({
                "tool": call.tool_name,
                "arguments": call.arguments,
            });
            let intent_bytes =
                serde_json::to_vec(&intent_value).map_err(EngineError::serialization)?;
            let intent_text =
                serde_json::to_string(&intent_value).map_err(EngineError::serialization)?;
            let intent_event_id = EventId::generate();
            let intent_edge_event_id = EventId::generate();
            let intent_trace_id = TraceEventId::generate();
            let intent_node = LineageNode {
                node_id: LineageNodeId::generate(),
                kind: LineageNodeKind::ModelGeneration,
                subject_ref: TraceRef::parse(call.call_ref.as_str())
                    .map_err(EngineError::identifier)?,
                content_hash: Sha256Digest::hash_bytes(&intent_bytes),
                content_code_point_length: Some(intent_text.chars().count() as u64),
                schema_ref: None,
                producer_trace_event_id: Some(intent_trace_id.clone()),
                created_by_event_id: intent_event_id.clone(),
                created_at: self.now(),
            };
            let intent_edge = DerivationEdge {
                edge_id: DerivationEdgeId::generate(),
                child_node_id: intent_node.node_id.clone(),
                parent_node_id: input_context_node.node_id.clone(),
                relation: DerivationRelation::DerivedFrom,
                mappings: vec![LineageMapping {
                    child_selector: LineageSelector::Whole,
                    parent_selector: LineageSelector::Whole,
                }],
                producer_trace_event_id: intent_trace_id,
                created_by_event_id: intent_edge_event_id.clone(),
            };
            lineage_events.extend([
                self.proposal_with_id(
                    intent_event_id,
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    DomainEvent::LineageNodeCreated(intent_node),
                ),
                self.proposal_with_id(
                    intent_edge_event_id,
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    DomainEvent::DerivationEdgeCreated(intent_edge),
                ),
            ]);
            started_events.push(self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                vec![argument_payload.payload_ref.clone()],
                DomainEvent::ToolCallStarted {
                    call_ref: call.call_ref.clone(),
                    model_call_ref: Some(model_call_ref.clone()),
                    provider_call_id: call.provider_call_id.clone(),
                    tool_name: descriptor.name.clone(),
                    argument_payload_ref: Some(argument_payload.payload_ref),
                    argument_hash: argument_hash.clone(),
                    effect_class: descriptor.effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    outcome_query_support: descriptor.outcome_query_support,
                },
            ));
            validation_diagnostics.push((
                call.call_ref.clone(),
                self.diagnostics.start(NewOperationDiagnostic {
                    context: child_diagnostic_context(
                        diagnostic_context,
                        &call.call_ref,
                        parent_diagnostic_id,
                    ),
                    parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
                    operation_kind: OperationKind::ToolValidation,
                    stage: OperationStage::Preflight,
                    resource_refs: vec![call.call_ref.to_string()],
                    started_at: self.now(),
                    attempt: 1,
                    payload: None,
                })?,
            ));
            if permission_scope.argument_hash != argument_hash {
                return Err(EngineError::ControlStateCorrupt);
            }
            permission_scopes.push(permission_scope);
            tool_call_refs.push(call.call_ref.clone());
            persisted_calls.push(PersistedToolCallPayload {
                call_ref: call.call_ref,
                provider_call_id: call.provider_call_id,
                tool_name: call.tool_name,
                arguments: intent_value["arguments"].clone(),
            });
        }

        let payload_bytes = serde_json::to_vec(&PersistedToolBatchPayload {
            calls: persisted_calls,
        })
        .map_err(EngineError::serialization)?;
        let request_payload = self.payloads.seal(
            session_id,
            PayloadPurpose::ToolIntent,
            "application/json",
            &payload_bytes,
        )?;
        let mut waiting_events = vec![self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ModelCallCompleted {
                call_ref: model_call_ref.clone(),
                provider_request_id,
            },
        )];
        waiting_events.extend(lineage_events);
        waiting_events.push(self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::RunStageChanged {
                status: RunStatus::WaitingForUserApproval,
            },
        ));
        waiting_events.extend(started_events);
        let pending_event_count = u64::try_from(waiting_events.len())
            .map_err(|_| EngineError::InteractionCheckpointSequenceOverflow)?
            .checked_add(1)
            .ok_or(EngineError::InteractionCheckpointSequenceOverflow)?;
        let checkpoint_sequence = self
            .ledger
            .current_scope_sequence(scope)?
            .checked_add(pending_event_count)
            .ok_or(EngineError::InteractionCheckpointSequenceOverflow)?;
        let request_hash = interaction_request_hash(&InteractionRequestHashInput {
            interaction_id: &interaction_id,
            run_id,
            turn_id,
            checkpoint_ref: &checkpoint_ref,
            checkpoint_sequence,
            tool_call_refs: &tool_call_refs,
            permission_scopes: &permission_scopes,
            request_payload_hash: &request_payload.content_hash,
            snapshot_hash: &snapshot_hash,
        })?;
        let thread_id = match scope {
            EventScope::Thread(thread_id) => thread_id.clone(),
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::SubmitRequiresThreadScope);
            }
        };
        let interaction = PendingInteraction {
            interaction_id: interaction_id.clone(),
            thread_id,
            run_id: run_id.clone(),
            turn_id: turn_id.clone(),
            checkpoint_ref,
            checkpoint_sequence,
            kind: InteractionKind::ToolPermission,
            tool_call_refs,
            permission_scopes,
            requested_from: local_user_actor(),
            expires_at: None,
            request_hash,
        };
        waiting_events.push(self.proposal_with_id(
            EventId::generate(),
            scope,
            run_id,
            turn_id,
            vec![request_payload.payload_ref.clone()],
            DomainEvent::InteractionRequested {
                interaction,
                request_payload_ref: request_payload.payload_ref,
                request_payload_hash: request_payload.content_hash,
            },
        ));
        let waiting_command = self.worker_command(scope, run_id, "interaction_requested");
        self.ledger.commit_command(
            "worker.interaction_requested",
            RUNTIME_PRINCIPAL,
            &waiting_command,
            waiting_events,
        )?;
        for (call_ref, diagnostic_id) in validation_diagnostics {
            self.finish_tool_validation_from_ledger(&diagnostic_id, run_id, &call_ref)?;
        }
        Err(EngineError::InteractionPending {
            run_id: run_id.clone(),
            interaction_id,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_tool_turn(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        first_model_call_ref: &CallRef,
        mut input_nodes: Vec<LineageNode>,
        mut input_edges: Vec<DerivationEdge>,
        input_context_node: LineageNode,
        model_inputs: Vec<ModelInput>,
        provider_request_id: String,
        mut tool_batch: ToolBatchState,
        mut loop_state: ModelLoopState,
        diagnostic_context: &DiagnosticContext,
        parent_diagnostic_id: &DiagnosticId,
        interaction_resume: Option<InteractionResume>,
    ) -> Result<(), EngineError> {
        let planned_call = tool_batch
            .pending
            .pop_front()
            .ok_or(EngineError::ControlStateCorrupt)?;
        let tool_name = planned_call.tool_name;
        let arguments = planned_call.arguments;
        let planned_tool_call_ref = planned_call.call_ref;
        let provider_call_id = planned_call.provider_call_id;
        let planned_call_persisted = planned_call.persisted;
        let _owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        if self.run_termination(run_id)?.is_some() {
            return Ok(());
        }
        if let Some(stop_request) = self.stop_request(run_id)? {
            self.commit_model_retry_wait_cancelled(
                scope,
                run_id,
                turn_id,
                first_model_call_ref,
                &stop_request,
            )?;
            return Ok(());
        }
        if let Some(resume) = &interaction_resume {
            self.validate_pending_interaction_response(&resume.command, &resume.interaction)?;
        }
        let tool_call_ref = interaction_resume
            .as_ref()
            .and_then(|resume| resume.interaction.tool_call_refs.first().cloned())
            .unwrap_or(planned_tool_call_ref);
        let argument_bytes = serde_json::to_vec(&arguments).map_err(EngineError::serialization)?;
        let argument_hash = Sha256Digest::hash_bytes(&argument_bytes);
        let idempotency_key_hash = Sha256Digest::hash_bytes(
            format!("{}\0{}", tool_call_ref.as_str(), argument_hash.as_str()).as_bytes(),
        );
        let validation_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: child_diagnostic_context(
                diagnostic_context,
                &tool_call_ref,
                parent_diagnostic_id,
            ),
            parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
            operation_kind: OperationKind::ToolValidation,
            stage: OperationStage::Preflight,
            resource_refs: vec![tool_call_ref.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        let (descriptor, permission_scope) =
            match self.tools.resolve_permission_scope(&tool_name, &arguments) {
                Ok(resolved) => resolved,
                Err(error) => {
                    let (code, stable_code, summary) = match error {
                        ToolDispatchError::UnknownTool(_) => (
                            ErrorCode::ToolNotFound,
                            "TOOL_NOT_FOUND",
                            "requested tool is not registered",
                        ),
                        ToolDispatchError::ArgumentsInvalid
                        | ToolDispatchError::ArgumentHashMismatch => (
                            ErrorCode::ToolArgumentInvalid,
                            "TOOL_ARGUMENT_INVALID",
                            "tool arguments do not match the registered schema",
                        ),
                        ToolDispatchError::PermissionTargetInvalid => (
                            ErrorCode::ToolArgumentInvalid,
                            "TOOL_PERMISSION_TARGET_INVALID",
                            "tool permission target is missing, empty, duplicated, or not text",
                        ),
                        ToolDispatchError::Execution(_) => (
                            ErrorCode::InternalInvariantViolation,
                            "TOOL_DISPATCH_INVALID_STATE",
                            "tool execution was reached before dispatch",
                        ),
                    };
                    if let Some(resume) = &interaction_resume {
                        self.commit_interaction_validation_failure(
                            &resume.command,
                            &resume.interaction,
                            first_model_call_ref,
                            &tool_call_ref,
                            code,
                            stable_code,
                            summary,
                        )?;
                        self.finish_tool_validation_from_ledger(
                            &validation_diagnostic_id,
                            run_id,
                            &tool_call_ref,
                        )?;
                        return Ok(());
                    }
                    let prefix = vec![self.proposal(
                        scope,
                        run_id,
                        turn_id,
                        DomainEvent::ModelCallCompleted {
                            call_ref: first_model_call_ref.clone(),
                            provider_request_id: provider_request_id.clone(),
                        },
                    )];
                    self.commit_tool_failure(
                        scope,
                        run_id,
                        turn_id,
                        first_model_call_ref,
                        &tool_call_ref,
                        code,
                        stable_code,
                        summary,
                        self.side_effect_status(
                            ExternalEffectState::NotDispatched,
                            Some(idempotency_key_hash),
                        ),
                        &tool_batch.results,
                        &tool_batch.side_effect_statuses,
                        &tool_batch.pending,
                        prefix,
                    )?;
                    self.finish_tool_validation_from_ledger(
                        &validation_diagnostic_id,
                        run_id,
                        &tool_call_ref,
                    )?;
                    return Ok(());
                }
            };
        if permission_scope.argument_hash != argument_hash {
            return Err(EngineError::ControlStateCorrupt);
        }
        let persisted_start = if planned_call_persisted || interaction_resume.is_some() {
            self.persisted_tool_start(run_id, &tool_call_ref)?
        } else {
            None
        };
        if (planned_call_persisted || interaction_resume.is_some()) && persisted_start.is_none() {
            self.finish_attempt_without_ledger(
                &validation_diagnostic_id,
                ErrorCode::InternalInvariantViolation,
                FailureClass::Policy,
                "pending interaction does not reference a persisted Tool call",
            )?;
            return Err(EngineError::InteractionToolStateMismatch(
                interaction_resume
                    .as_ref()
                    .map(|resume| resume.interaction.interaction_id.clone())
                    .ok_or(EngineError::ControlStateCorrupt)?,
            ));
        }
        if let Some(persisted) = &persisted_start
            && (persisted.model_call_ref.as_ref() != Some(first_model_call_ref)
                || persisted.provider_call_id != provider_call_id
                || persisted.tool_name != descriptor.name
                || persisted.argument_hash != argument_hash
                || persisted.effect_class != descriptor.effect_class
                || persisted.outcome_query_support != descriptor.outcome_query_support)
        {
            let resume = interaction_resume
                .as_ref()
                .ok_or(EngineError::ControlStateCorrupt)?;
            self.commit_interaction_validation_failure(
                &resume.command,
                &resume.interaction,
                first_model_call_ref,
                &tool_call_ref,
                ErrorCode::PermissionScopeChanged,
                "TOOL_PERMISSION_SCOPE_CHANGED",
                "tool permission scope changed after approval was requested",
            )?;
            self.finish_tool_validation_from_ledger(
                &validation_diagnostic_id,
                run_id,
                &tool_call_ref,
            )?;
            return Ok(());
        }
        let argument_payload_ref = if let Some(persisted) = &persisted_start {
            let payload_ref = persisted.argument_payload_ref.clone().ok_or_else(|| {
                interaction_resume
                    .as_ref()
                    .map_or(EngineError::ControlStateCorrupt, |resume| {
                        EngineError::InteractionToolStateMismatch(
                            resume.interaction.interaction_id.clone(),
                        )
                    })
            })?;
            let persisted_arguments =
                self.payloads
                    .open(&payload_ref, session_id, PayloadPurpose::ToolIntent)?;
            if persisted_arguments != argument_bytes {
                return Err(EngineError::InteractionRequestPayloadMismatch);
            }
            payload_ref
        } else {
            let payload = self.payloads.seal(
                session_id,
                PayloadPurpose::ToolIntent,
                "application/json",
                &argument_bytes,
            )?;
            if payload.content_hash != argument_hash {
                return Err(EngineError::InteractionRequestPayloadMismatch);
            }
            payload.payload_ref
        };
        let operation_ref = persisted_start
            .as_ref()
            .and_then(|persisted| persisted.operation_ref.clone())
            .or_else(|| {
                matches!(
                    descriptor.effect_class,
                    ToolEffectClass::IdempotentExternalMutation
                        | ToolEffectClass::NonIdempotentExternalMutation
                )
                .then(ExternalOperationRef::generate)
            });
        let idempotency_key_hash = persisted_start
            .as_ref()
            .map(|persisted| persisted.idempotency_key_hash.clone())
            .unwrap_or(idempotency_key_hash);

        let intent_value = serde_json::json!({
            "tool": tool_name,
            "arguments": arguments,
        });
        let intent_bytes = serde_json::to_vec(&intent_value).map_err(EngineError::serialization)?;
        let intent_text =
            serde_json::to_string(&intent_value).map_err(EngineError::serialization)?;
        let existing_intent = (planned_call_persisted || interaction_resume.is_some())
            .then(|| {
                let subject_ref =
                    TraceRef::parse(tool_call_ref.as_str()).map_err(EngineError::identifier)?;
                let node = input_nodes
                    .iter()
                    .find(|node| {
                        node.kind == LineageNodeKind::ModelGeneration
                            && node.subject_ref == subject_ref
                            && node.content_hash == Sha256Digest::hash_bytes(&intent_bytes)
                    })
                    .cloned()
                    .ok_or_else(|| {
                        EngineError::InteractionIntentLineageMissing(tool_call_ref.clone())
                    })?;
                let edge = input_edges
                    .iter()
                    .find(|edge| {
                        edge.child_node_id == node.node_id
                            && edge.parent_node_id == input_context_node.node_id
                    })
                    .cloned()
                    .ok_or_else(|| {
                        EngineError::InteractionIntentLineageMissing(tool_call_ref.clone())
                    })?;
                Ok::<_, EngineError>((node, edge))
            })
            .transpose();
        let existing_intent = match existing_intent {
            Ok(intent) => intent,
            Err(error) => {
                self.finish_attempt_without_ledger(
                    &validation_diagnostic_id,
                    ErrorCode::InternalInvariantViolation,
                    FailureClass::Policy,
                    "pending interaction intent lineage could not be validated",
                )?;
                return Err(error);
            }
        };
        let intent_event_id = EventId::generate();
        let intent_edge_event_id = EventId::generate();
        let (intent_node, intent_edge) = if let Some(existing) = existing_intent {
            existing
        } else {
            let intent_trace_id = TraceEventId::generate();
            let node = LineageNode {
                node_id: LineageNodeId::generate(),
                kind: LineageNodeKind::ModelGeneration,
                subject_ref: TraceRef::parse(tool_call_ref.as_str())
                    .map_err(EngineError::identifier)?,
                content_hash: Sha256Digest::hash_bytes(&intent_bytes),
                content_code_point_length: Some(intent_text.chars().count() as u64),
                schema_ref: None,
                producer_trace_event_id: Some(intent_trace_id.clone()),
                created_by_event_id: intent_event_id.clone(),
                created_at: self.now(),
            };
            let edge = DerivationEdge {
                edge_id: DerivationEdgeId::generate(),
                child_node_id: node.node_id.clone(),
                parent_node_id: input_context_node.node_id.clone(),
                relation: DerivationRelation::DerivedFrom,
                mappings: vec![LineageMapping {
                    child_selector: LineageSelector::Whole,
                    parent_selector: LineageSelector::Whole,
                }],
                producer_trace_event_id: intent_trace_id,
                created_by_event_id: intent_edge_event_id.clone(),
            };
            (node, edge)
        };
        let snapshot_hash = self.run_snapshot_hash(run_id)?;
        let permission_decision = if tool_batch.preapproved || interaction_resume.is_some() {
            PermissionDecision::Allow
        } else {
            match self.permission_policy.decide(&ToolPermissionRequest {
                run_id: run_id.clone(),
                turn_id: turn_id.clone(),
                call_ref: tool_call_ref.clone(),
                descriptor: descriptor.clone(),
                permission_scope: permission_scope.clone(),
            }) {
                Ok(decision) => decision,
                Err(_) => {
                    self.commit_tool_policy_failure(
                        scope,
                        run_id,
                        turn_id,
                        first_model_call_ref,
                        &tool_call_ref,
                        provider_request_id.clone(),
                        &descriptor,
                        argument_payload_ref.clone(),
                        argument_hash,
                        idempotency_key_hash,
                        operation_ref,
                        intent_event_id,
                        intent_node,
                        intent_edge_event_id,
                        intent_edge,
                        ErrorCode::PermissionPolicyFailed,
                        "TOOL_PERMISSION_POLICY_FAILED",
                        "tool permission policy could not produce a decision",
                    )?;
                    self.finish_tool_validation_from_ledger(
                        &validation_diagnostic_id,
                        run_id,
                        &tool_call_ref,
                    )?;
                    return Ok(());
                }
            }
        };
        if permission_decision == PermissionDecision::Deny {
            self.commit_tool_policy_failure(
                scope,
                run_id,
                turn_id,
                first_model_call_ref,
                &tool_call_ref,
                provider_request_id.clone(),
                &descriptor,
                argument_payload_ref,
                argument_hash,
                idempotency_key_hash,
                operation_ref,
                intent_event_id,
                intent_node,
                intent_edge_event_id,
                intent_edge,
                ErrorCode::PermissionDenied,
                "TOOL_PERMISSION_DENIED",
                "tool execution was denied by Runtime policy",
            )?;
            self.finish_tool_validation_from_ledger(
                &validation_diagnostic_id,
                run_id,
                &tool_call_ref,
            )?;
            return Ok(());
        }
        if permission_decision == PermissionDecision::Ask {
            let interaction_id = InteractionId::generate();
            let checkpoint_ref = CheckpointRef::generate();
            let request_payload_bytes = serde_json::to_vec(&PersistedToolBatchPayload {
                calls: vec![PersistedToolCallPayload {
                    call_ref: tool_call_ref.clone(),
                    provider_call_id: provider_call_id.clone(),
                    tool_name: descriptor.name.clone(),
                    arguments: intent_value["arguments"].clone(),
                }],
            })
            .map_err(EngineError::serialization)?;
            let request_payload = self.payloads.seal(
                session_id,
                PayloadPurpose::ToolIntent,
                "application/json",
                &request_payload_bytes,
            )?;
            let mut waiting_events = Vec::new();
            if !tool_batch.model_call_completed {
                waiting_events.push(self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::ModelCallCompleted {
                        call_ref: first_model_call_ref.clone(),
                        provider_request_id: provider_request_id.clone(),
                    },
                ));
                tool_batch.model_call_completed = true;
            }
            waiting_events.extend([
                self.proposal_with_id(
                    intent_event_id,
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    DomainEvent::LineageNodeCreated(intent_node),
                ),
                self.proposal_with_id(
                    intent_edge_event_id,
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    DomainEvent::DerivationEdgeCreated(intent_edge),
                ),
                self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::RunStageChanged {
                        status: RunStatus::WaitingForUserApproval,
                    },
                ),
                self.proposal_with_id(
                    EventId::generate(),
                    scope,
                    run_id,
                    turn_id,
                    vec![argument_payload_ref.clone()],
                    DomainEvent::ToolCallStarted {
                        call_ref: tool_call_ref.clone(),
                        model_call_ref: Some(first_model_call_ref.clone()),
                        provider_call_id: provider_call_id.clone(),
                        tool_name: descriptor.name.clone(),
                        argument_payload_ref: Some(argument_payload_ref.clone()),
                        argument_hash: argument_hash.clone(),
                        effect_class: descriptor.effect_class,
                        operation_ref,
                        idempotency_key_hash,
                        outcome_query_support: descriptor.outcome_query_support,
                    },
                ),
            ]);
            let pending_event_count = u64::try_from(waiting_events.len())
                .map_err(|_| EngineError::InteractionCheckpointSequenceOverflow)?
                .checked_add(1)
                .ok_or(EngineError::InteractionCheckpointSequenceOverflow)?;
            let current_sequence = self.ledger.current_scope_sequence(scope)?;
            let checkpoint_sequence = current_sequence
                .checked_add(pending_event_count)
                .ok_or(EngineError::InteractionCheckpointSequenceOverflow)?;
            let permission_scopes = vec![permission_scope];
            let tool_call_refs = vec![tool_call_ref.clone()];
            let request_hash = interaction_request_hash(&InteractionRequestHashInput {
                interaction_id: &interaction_id,
                run_id,
                turn_id,
                checkpoint_ref: &checkpoint_ref,
                checkpoint_sequence,
                tool_call_refs: &tool_call_refs,
                permission_scopes: &permission_scopes,
                request_payload_hash: &request_payload.content_hash,
                snapshot_hash: &snapshot_hash,
            })?;
            let thread_id = match scope {
                EventScope::Thread(thread_id) => thread_id.clone(),
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                    return Err(EngineError::SubmitRequiresThreadScope);
                }
            };
            let interaction = PendingInteraction {
                interaction_id: interaction_id.clone(),
                thread_id,
                run_id: run_id.clone(),
                turn_id: turn_id.clone(),
                checkpoint_ref,
                checkpoint_sequence,
                kind: InteractionKind::ToolPermission,
                tool_call_refs,
                permission_scopes,
                requested_from: local_user_actor(),
                expires_at: None,
                request_hash: request_hash.clone(),
            };
            waiting_events.push(self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                vec![request_payload.payload_ref.clone()],
                DomainEvent::InteractionRequested {
                    interaction,
                    request_payload_ref: request_payload.payload_ref,
                    request_payload_hash: request_payload.content_hash,
                },
            ));
            let waiting_command = self.worker_command(scope, run_id, "interaction_requested");
            self.ledger.commit_command(
                "worker.interaction_requested",
                RUNTIME_PRINCIPAL,
                &waiting_command,
                waiting_events,
            )?;
            self.finish_tool_validation_from_ledger(
                &validation_diagnostic_id,
                run_id,
                &tool_call_ref,
            )?;
            return Err(EngineError::InteractionPending {
                run_id: run_id.clone(),
                interaction_id,
            });
        }
        let mut attempt = 1_u32;
        let mut attempt_id = ToolAttemptId::generate();
        let responded_at = self.now();
        let started_events = if let Some(resume) = &interaction_resume {
            vec![
                self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::UserActionRecorded {
                        action_id: UserActionId::generate(),
                        action: UserActionKind::RespondInteraction,
                        actor: resume.command.payload.responder.clone(),
                    },
                ),
                self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::InteractionResponded {
                        interaction_id: resume.interaction.interaction_id.clone(),
                        request_hash: resume.interaction.request_hash.clone(),
                        response: InteractionResponse::Allow,
                        responder: resume.command.payload.responder.clone(),
                        responded_at,
                    },
                ),
                self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::RunStageChanged {
                        status: RunStatus::WaitingForTool,
                    },
                ),
                self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::ToolAttemptStarted {
                        call_ref: tool_call_ref.clone(),
                        attempt_id: attempt_id.clone(),
                        attempt,
                        snapshot_hash: snapshot_hash.clone(),
                        argument_hash: argument_hash.clone(),
                        effect_class: descriptor.effect_class,
                        operation_ref: operation_ref.clone(),
                        idempotency_key_hash: idempotency_key_hash.clone(),
                    },
                ),
            ]
        } else {
            let mut events = Vec::new();
            if !tool_batch.model_call_completed {
                events.push(self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::ModelCallCompleted {
                        call_ref: first_model_call_ref.clone(),
                        provider_request_id: provider_request_id.clone(),
                    },
                ));
                tool_batch.model_call_completed = true;
            }
            if planned_call_persisted {
                events.push(self.proposal(
                    scope,
                    run_id,
                    turn_id,
                    DomainEvent::RunStageChanged {
                        status: RunStatus::WaitingForTool,
                    },
                ));
            } else {
                events.extend([
                    self.proposal_with_id(
                        intent_event_id,
                        scope,
                        run_id,
                        turn_id,
                        Vec::new(),
                        DomainEvent::LineageNodeCreated(intent_node.clone()),
                    ),
                    self.proposal_with_id(
                        intent_edge_event_id,
                        scope,
                        run_id,
                        turn_id,
                        Vec::new(),
                        DomainEvent::DerivationEdgeCreated(intent_edge.clone()),
                    ),
                    self.proposal(
                        scope,
                        run_id,
                        turn_id,
                        DomainEvent::RunStageChanged {
                            status: RunStatus::WaitingForTool,
                        },
                    ),
                    self.proposal_with_id(
                        EventId::generate(),
                        scope,
                        run_id,
                        turn_id,
                        vec![argument_payload_ref.clone()],
                        DomainEvent::ToolCallStarted {
                            call_ref: tool_call_ref.clone(),
                            model_call_ref: Some(first_model_call_ref.clone()),
                            provider_call_id: provider_call_id.clone(),
                            tool_name: descriptor.name.clone(),
                            argument_payload_ref: Some(argument_payload_ref.clone()),
                            argument_hash: argument_hash.clone(),
                            effect_class: descriptor.effect_class,
                            operation_ref: operation_ref.clone(),
                            idempotency_key_hash: idempotency_key_hash.clone(),
                            outcome_query_support: descriptor.outcome_query_support,
                        },
                    ),
                ]);
            }
            events.push(self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ToolAttemptStarted {
                    call_ref: tool_call_ref.clone(),
                    attempt_id: attempt_id.clone(),
                    attempt,
                    snapshot_hash: snapshot_hash.clone(),
                    argument_hash: argument_hash.clone(),
                    effect_class: descriptor.effect_class,
                    operation_ref: operation_ref.clone(),
                    idempotency_key_hash: idempotency_key_hash.clone(),
                },
            ));
            events
        };
        let mut tool_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: child_diagnostic_context(
                diagnostic_context,
                &tool_call_ref,
                parent_diagnostic_id,
            ),
            parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
            operation_kind: OperationKind::ToolExecution,
            stage: OperationStage::ExternalCall,
            resource_refs: vec![tool_call_ref.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        if let Some(resume) = &interaction_resume {
            self.ledger.commit_command(
                RESPOND_INTERACTION_METHOD,
                USER_PRINCIPAL,
                &resume.command,
                started_events,
            )?;
        } else {
            let started_command = self.worker_command(scope, run_id, "tool_started");
            self.ledger.commit_command(
                "worker.tool_started",
                RUNTIME_PRINCIPAL,
                &started_command,
                started_events,
            )?;
        }
        self.finish_tool_validation_from_ledger(&validation_diagnostic_id, run_id, &tool_call_ref)?;
        let retry_policy = self.run_retry_policy(run_id)?;
        let tool_cancellation = CancellationToken::new();
        self.register_cancellation(run_id, tool_cancellation.clone())?;
        drop(_owner);

        let tool_output = loop {
            let tool_request = ToolRequest {
                call_ref: tool_call_ref.clone(),
                attempt_id: attempt_id.clone(),
                attempt,
                run_id: run_id.clone(),
                turn_id: turn_id.clone(),
                snapshot_hash: snapshot_hash.clone(),
                tool_name: descriptor.name.clone(),
                arguments: intent_value["arguments"].clone(),
                argument_hash: argument_hash.clone(),
                idempotency_key_hash: idempotency_key_hash.clone(),
                operation_ref: operation_ref.clone(),
            };
            let tool_result = self.tools.execute(&tool_request, &tool_cancellation);
            let owner = self
                .owner_lock
                .lock()
                .map_err(|_| EngineError::OwnerStateCorrupt)?;
            if self.run_termination(run_id)?.is_some() {
                self.remove_cancellation(run_id)?;
                self.finish_tool_diagnostic_from_ledger(
                    &tool_diagnostic_id,
                    run_id,
                    &tool_call_ref,
                )?;
                return Ok(());
            }
            if let Some(stop_request) = self.stop_request(run_id)? {
                self.remove_cancellation(run_id)?;
                self.commit_tool_cancelled(
                    scope,
                    session_id,
                    run_id,
                    turn_id,
                    &tool_call_ref,
                    &attempt_id,
                    attempt,
                    descriptor.effect_class,
                    idempotency_key_hash,
                    operation_ref,
                    tool_result,
                    &stop_request,
                    &tool_batch.results,
                    &tool_batch.side_effect_statuses,
                    &tool_batch.pending,
                )?;
                self.finish_tool_diagnostic_from_ledger(
                    &tool_diagnostic_id,
                    run_id,
                    &tool_call_ref,
                )?;
                return Ok(());
            }
            match tool_result {
                Ok(output) => {
                    self.remove_cancellation(run_id)?;
                    break output;
                }
                Err(ToolDispatchError::Execution(failure)) => {
                    let mut side_effect_status = self.side_effect_status_with_operation(
                        failure.external_effect_state,
                        Some(idempotency_key_hash.clone()),
                        operation_ref.clone(),
                    );
                    side_effect_status.reason_code = Some(failure.stable_code.clone());
                    let retry_scheduled = tool_retry_is_safe(
                        &retry_policy,
                        descriptor.effect_class,
                        &failure,
                        attempt,
                    );
                    let attempt_failure = self.tool_attempt_failed_proposal(
                        scope,
                        run_id,
                        turn_id,
                        &tool_call_ref,
                        &attempt_id,
                        attempt,
                        ErrorCode::ToolExecutionFailed,
                        &failure.stable_code,
                        &failure.safe_summary,
                        side_effect_status.clone(),
                        retry_scheduled,
                    );
                    if !retry_scheduled {
                        self.remove_cancellation(run_id)?;
                        self.commit_tool_failure(
                            scope,
                            run_id,
                            turn_id,
                            first_model_call_ref,
                            &tool_call_ref,
                            ErrorCode::ToolExecutionFailed,
                            &failure.stable_code,
                            &failure.safe_summary,
                            side_effect_status,
                            &tool_batch.results,
                            &tool_batch.side_effect_statuses,
                            &tool_batch.pending,
                            vec![attempt_failure],
                        )?;
                        self.finish_tool_diagnostic_from_ledger(
                            &tool_diagnostic_id,
                            run_id,
                            &tool_call_ref,
                        )?;
                        return Ok(());
                    }
                    let command = self.worker_command(
                        scope,
                        run_id,
                        &format!("tool_attempt_{attempt}_failed_retrying"),
                    );
                    let receipt = self.ledger.commit_command(
                        "worker.tool_attempt_failed",
                        RUNTIME_PRINCIPAL,
                        &command,
                        vec![attempt_failure],
                    )?;
                    self.finish_retryable_tool_attempt_diagnostic(
                        &tool_diagnostic_id,
                        &receipt,
                        &failure.safe_summary,
                        side_effect_status.clone(),
                    )?;
                    let backoff_millis = retry_policy.backoff_after(attempt).ok_or_else(|| {
                        EngineError::RetryPolicyInvalid(
                            "retry backoff is missing for the scheduled attempt".to_owned(),
                        )
                    })?;
                    drop(owner);
                    wait_for_retry_backoff(backoff_millis, &tool_cancellation);
                    let next_owner = self
                        .owner_lock
                        .lock()
                        .map_err(|_| EngineError::OwnerStateCorrupt)?;
                    if let Some(stop_request) = self.stop_request(run_id)? {
                        self.remove_cancellation(run_id)?;
                        self.commit_tool_retry_wait_cancelled(
                            scope,
                            run_id,
                            turn_id,
                            &tool_call_ref,
                            side_effect_status,
                            &stop_request,
                            &tool_batch.results,
                            &tool_batch.side_effect_statuses,
                            &tool_batch.pending,
                        )?;
                        return Ok(());
                    }
                    if tool_cancellation.is_cancelled() {
                        return Err(EngineError::ControlStateCorrupt);
                    }
                    attempt = attempt.checked_add(1).ok_or_else(|| {
                        EngineError::RetryPolicyInvalid("Tool retry attempt overflowed".to_owned())
                    })?;
                    attempt_id = ToolAttemptId::generate();
                    tool_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
                        context: child_diagnostic_context(
                            diagnostic_context,
                            &tool_call_ref,
                            parent_diagnostic_id,
                        ),
                        parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
                        operation_kind: OperationKind::ToolExecution,
                        stage: OperationStage::ExternalCall,
                        resource_refs: vec![tool_call_ref.to_string(), attempt_id.to_string()],
                        started_at: self.now(),
                        attempt,
                        payload: None,
                    })?;
                    let started = self.proposal(
                        scope,
                        run_id,
                        turn_id,
                        DomainEvent::ToolAttemptStarted {
                            call_ref: tool_call_ref.clone(),
                            attempt_id: attempt_id.clone(),
                            attempt,
                            snapshot_hash: snapshot_hash.clone(),
                            argument_hash: argument_hash.clone(),
                            effect_class: descriptor.effect_class,
                            operation_ref: operation_ref.clone(),
                            idempotency_key_hash: idempotency_key_hash.clone(),
                        },
                    );
                    let command = self.worker_command(
                        scope,
                        run_id,
                        &format!("tool_attempt_{attempt}_started"),
                    );
                    self.ledger.commit_command(
                        "worker.tool_attempt_started",
                        RUNTIME_PRINCIPAL,
                        &command,
                        vec![started],
                    )?;
                    drop(next_owner);
                }
                Err(
                    ToolDispatchError::UnknownTool(_)
                    | ToolDispatchError::ArgumentsInvalid
                    | ToolDispatchError::ArgumentHashMismatch
                    | ToolDispatchError::PermissionTargetInvalid,
                ) => {
                    self.remove_cancellation(run_id)?;
                    let mut side_effect_status = self.side_effect_status_with_operation(
                        ExternalEffectState::OutcomeUnknown,
                        Some(idempotency_key_hash.clone()),
                        operation_ref.clone(),
                    );
                    side_effect_status.reason_code = Some("TOOL_VALIDATION_CHANGED".to_owned());
                    let attempt_failure = self.tool_attempt_failed_proposal(
                        scope,
                        run_id,
                        turn_id,
                        &tool_call_ref,
                        &attempt_id,
                        attempt,
                        ErrorCode::InternalInvariantViolation,
                        "TOOL_VALIDATION_CHANGED",
                        "tool validation changed after dispatch was committed",
                        side_effect_status.clone(),
                        false,
                    );
                    self.commit_tool_failure(
                        scope,
                        run_id,
                        turn_id,
                        first_model_call_ref,
                        &tool_call_ref,
                        ErrorCode::InternalInvariantViolation,
                        "TOOL_VALIDATION_CHANGED",
                        "tool validation changed after dispatch was committed",
                        side_effect_status,
                        &tool_batch.results,
                        &tool_batch.side_effect_statuses,
                        &tool_batch.pending,
                        vec![attempt_failure],
                    )?;
                    self.finish_tool_diagnostic_from_ledger(
                        &tool_diagnostic_id,
                        run_id,
                        &tool_call_ref,
                    )?;
                    return Ok(());
                }
            }
        };
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;

        let output_text =
            serde_json::to_string(&tool_output.content).map_err(EngineError::serialization)?;
        let output_payload = self.payloads.seal(
            session_id,
            PayloadPurpose::ToolResult,
            "application/json",
            output_text.as_bytes(),
        )?;
        let observation_event_id = EventId::generate();
        let observation_trace_id = TraceEventId::generate();
        let observation_node = LineageNode {
            node_id: LineageNodeId::generate(),
            kind: LineageNodeKind::ToolObservation,
            subject_ref: TraceRef::parse(output_payload.payload_ref.as_str())
                .map_err(EngineError::identifier)?,
            content_hash: output_payload.content_hash.clone(),
            content_code_point_length: Some(output_text.chars().count() as u64),
            schema_ref: None,
            producer_trace_event_id: Some(observation_trace_id.clone()),
            created_by_event_id: observation_event_id.clone(),
            created_at: self.now(),
        };
        let observation_edge_event_id = EventId::generate();
        let observation_edge = DerivationEdge {
            edge_id: DerivationEdgeId::generate(),
            child_node_id: observation_node.node_id.clone(),
            parent_node_id: intent_node.node_id.clone(),
            relation: DerivationRelation::DerivedFrom,
            mappings: vec![LineageMapping {
                child_selector: LineageSelector::Whole,
                parent_selector: LineageSelector::Whole,
            }],
            producer_trace_event_id: observation_trace_id,
            created_by_event_id: observation_edge_event_id.clone(),
        };
        let side_effect_status = self.side_effect_status_with_operation(
            match descriptor.effect_class {
                ToolEffectClass::ReadOnly => ExternalEffectState::NotApplicable,
                ToolEffectClass::LocalMutation
                | ToolEffectClass::IdempotentExternalMutation
                | ToolEffectClass::NonIdempotentExternalMutation => ExternalEffectState::Applied,
            },
            Some(idempotency_key_hash),
            operation_ref,
        );
        let tool_result = ModelToolResult {
            call_ref: tool_call_ref.clone(),
            provider_call_id,
            tool_name: descriptor.name.clone(),
            arguments: intent_value["arguments"].clone(),
            content: output_text,
            content_hash: output_payload.content_hash.clone(),
        };
        tool_batch.results.push(tool_result);
        tool_batch.observation_nodes.push(observation_node.clone());
        tool_batch
            .side_effect_statuses
            .push(side_effect_status.clone());
        input_nodes.extend([intent_node.clone(), observation_node.clone()]);
        input_edges.extend([intent_edge.clone(), observation_edge.clone()]);
        let mut completed_events = vec![
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ToolAttemptCompleted {
                    call_ref: tool_call_ref.clone(),
                    attempt_id,
                    attempt,
                    side_effect_status: side_effect_status.clone(),
                },
            ),
            self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                vec![output_payload.payload_ref.clone()],
                DomainEvent::ToolCallCompleted {
                    call_ref: tool_call_ref.clone(),
                    payload_ref: output_payload.payload_ref.clone(),
                    output_hash: output_payload.content_hash.clone(),
                    side_effect_status: side_effect_status.clone(),
                },
            ),
            self.proposal_with_id(
                observation_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(observation_node.clone()),
            ),
            self.proposal_with_id(
                observation_edge_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(observation_edge.clone()),
            ),
        ];
        if !tool_batch.pending.is_empty() {
            completed_events.push(self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::WaitingForTool,
                },
            ));
            let completed_command = self.worker_command(scope, run_id, "tool_completed");
            self.ledger.commit_command(
                "worker.tool_completed",
                RUNTIME_PRINCIPAL,
                &completed_command,
                completed_events,
            )?;
            self.finish_tool_diagnostic_from_ledger(&tool_diagnostic_id, run_id, &tool_call_ref)?;
            drop(owner);
            return self.execute_tool_turn(
                scope,
                session_id,
                run_id,
                turn_id,
                first_model_call_ref,
                input_nodes,
                input_edges,
                input_context_node,
                model_inputs,
                provider_request_id,
                tool_batch,
                loop_state,
                diagnostic_context,
                parent_diagnostic_id,
                None,
            );
        }

        let second_model_call_ref = CallRef::generate();
        let second_model_attempt_id = ModelAttemptId::generate();
        let (final_context_node, aggregate_events) = self.aggregate_tool_observations(
            scope,
            run_id,
            turn_id,
            &second_model_call_ref,
            &tool_batch.results,
            &tool_batch.observation_nodes,
        )?;
        for event in &aggregate_events {
            match &event.event {
                DomainEvent::LineageNodeCreated(node) => input_nodes.push(node.clone()),
                DomainEvent::DerivationEdgeCreated(edge) => input_edges.push(edge.clone()),
                _ => return Err(EngineError::ControlStateCorrupt),
            }
        }
        completed_events.extend(aggregate_events);
        loop_state.tool_rounds.push(ModelToolRound {
            model_call_ref: first_model_call_ref.clone(),
            results: tool_batch.results,
        });
        loop_state
            .side_effect_statuses
            .extend(tool_batch.side_effect_statuses);
        let second_model_context_event_id = EventId::generate();
        let (second_model_context_snapshot, second_request) = prepare_model_request(
            run_id,
            turn_id,
            &second_model_call_ref,
            &self.run_snapshot_hash(run_id)?,
            model_inputs.clone(),
            loop_state.tool_rounds.clone(),
            second_model_context_event_id.clone(),
        )?;
        let second_request_hash = model_request_hash(&second_request)?;
        let second_model_context = child_diagnostic_context(
            diagnostic_context,
            &second_model_call_ref,
            parent_diagnostic_id,
        );
        let aggregate_side_effect_status =
            self.aggregate_side_effect_status(&loop_state.side_effect_statuses);
        completed_events.extend([
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::WaitingForModel,
                },
            ),
            self.proposal_with_id(
                second_model_context_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelContextAssembled {
                    snapshot: second_model_context_snapshot.clone(),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ModelCallStarted {
                    call_ref: second_model_call_ref.clone(),
                    model_context_snapshot_id: second_model_context_snapshot.snapshot_id.clone(),
                    model_context_snapshot_hash: second_model_context_snapshot
                        .snapshot_hash
                        .clone(),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ModelAttemptStarted {
                    call_ref: second_model_call_ref.clone(),
                    attempt_id: second_model_attempt_id.clone(),
                    attempt: 1,
                    snapshot_hash: second_request.run_snapshot_hash.clone(),
                    request_hash: second_request_hash,
                },
            ),
        ]);
        let second_model_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: second_model_context.clone(),
            parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
            operation_kind: OperationKind::ModelAttempt,
            stage: OperationStage::ExternalCall,
            resource_refs: vec![
                second_model_call_ref.to_string(),
                second_model_attempt_id.to_string(),
            ],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        let completed_command = self.worker_command(scope, run_id, "tool_completed");
        self.ledger.commit_command(
            "worker.tool_completed",
            RUNTIME_PRINCIPAL,
            &completed_command,
            completed_events,
        )?;
        self.finish_tool_diagnostic_from_ledger(&tool_diagnostic_id, run_id, &tool_call_ref)?;
        let model_cancellation = CancellationToken::new();
        self.register_cancellation(run_id, model_cancellation.clone())?;
        drop(owner);

        let execution = self.invoke_model_with_retries(
            scope,
            session_id,
            run_id,
            turn_id,
            &second_model_call_ref,
            &final_context_node,
            &second_request,
            &model_cancellation,
            second_model_attempt_id,
            1,
            second_model_diagnostic_id,
            &second_model_context,
            Some(parent_diagnostic_id),
        )?;
        let ModelExecutionResult::Attempt(attempt_result) = execution else {
            let _owner = self
                .owner_lock
                .lock()
                .map_err(|_| EngineError::OwnerStateCorrupt)?;
            self.remove_cancellation(run_id)?;
            return Ok(());
        };
        let attempt_result = *attempt_result;
        let second_model_attempt_id = attempt_result.attempt_id;
        let second_model_attempt = attempt_result.attempt;
        let second_model_diagnostic_id = attempt_result.diagnostic_id;
        let provider_result = attempt_result.invocation.result;
        let failure_code = attempt_result.invocation.failure_code;
        let streamed_message = attempt_result.invocation.streamed_message;
        let cancellation_provider_request_id = match &provider_result {
            Ok(response) => Some(response.provider_request_id.clone()),
            Err(failure) => failure.provider_request_id.clone(),
        };
        let owner = self
            .owner_lock
            .lock()
            .map_err(|_| EngineError::OwnerStateCorrupt)?;
        self.remove_cancellation(run_id)?;
        if self.run_termination(run_id)?.is_some() {
            self.finish_model_attempt_diagnostic_from_ledger(
                &second_model_diagnostic_id,
                run_id,
                &second_model_call_ref,
                &second_model_attempt_id,
            )?;
            return Ok(());
        }
        if let Some(stop_request) = self.stop_request(run_id)? {
            self.commit_model_cancelled(
                scope,
                run_id,
                turn_id,
                &stop_request,
                CancelledModelAttempt {
                    call_ref: &second_model_call_ref,
                    attempt_id: &second_model_attempt_id,
                    attempt: second_model_attempt,
                    provider_request_id: cancellation_provider_request_id,
                    usage: model_result_usage(&provider_result),
                    streamed_message: streamed_message.as_ref(),
                },
            )?;
            self.finish_model_attempt_diagnostic_from_ledger(
                &second_model_diagnostic_id,
                run_id,
                &second_model_call_ref,
                &second_model_attempt_id,
            )?;
            return Ok(());
        }
        if let Ok(response) = &provider_result {
            self.commit_model_attempt_completed(
                scope,
                run_id,
                turn_id,
                &second_model_call_ref,
                &second_model_attempt_id,
                second_model_attempt,
                response,
            )?;
        }
        let next_tool_turn = match provider_result {
            Ok(response) => match response.directive {
                ModelDirective::FinalText { content } if !content.is_empty() => {
                    self.commit_final_text_or_reject(
                        scope,
                        session_id,
                        run_id,
                        turn_id,
                        &second_model_call_ref,
                        input_nodes.clone(),
                        input_edges.clone(),
                        final_context_node.node_id.clone(),
                        aggregate_side_effect_status.clone(),
                        &response.provider_request_id,
                        content,
                        diagnostic_context,
                        &second_model_diagnostic_id,
                        streamed_message.as_ref(),
                    )?;
                    None
                }
                ModelDirective::FinalText { .. } => {
                    self.commit_model_failure(
                        scope,
                        run_id,
                        turn_id,
                        &second_model_call_ref,
                        None,
                        "MODEL_EMPTY_FINAL",
                        "model returned an empty final response",
                        ErrorCode::ModelProtocolFailure,
                        streamed_message.as_ref(),
                        None,
                    )?;
                    None
                }
                ModelDirective::ToolCall {
                    tool_name,
                    arguments,
                } => Some((
                    response.provider_request_id,
                    vec![ModelToolCall {
                        provider_call_id: String::new(),
                        tool_name,
                        arguments,
                    }],
                )),
                ModelDirective::ToolCalls { calls } => Some((response.provider_request_id, calls)),
            },
            Err(failure) => {
                self.commit_model_failure(
                    scope,
                    run_id,
                    turn_id,
                    &second_model_call_ref,
                    failure.provider_request_id,
                    &failure.stable_code,
                    &failure.safe_summary,
                    failure_code,
                    streamed_message.as_ref(),
                    Some(FailedModelAttempt {
                        attempt_id: &second_model_attempt_id,
                        attempt: second_model_attempt,
                        usage: failure.usage,
                    }),
                )?;
                None
            }
        };
        drop(owner);
        if let Some((provider_request_id, tool_calls)) = next_tool_turn {
            let tool_result = self.execute_tool_batch(
                scope,
                session_id,
                run_id,
                turn_id,
                &second_model_call_ref,
                input_nodes,
                input_edges,
                final_context_node,
                model_inputs,
                provider_request_id,
                tool_calls,
                loop_state,
                &second_model_context,
                &second_model_diagnostic_id,
            );
            self.finish_model_attempt_diagnostic_from_ledger(
                &second_model_diagnostic_id,
                run_id,
                &second_model_call_ref,
                &second_model_attempt_id,
            )?;
            tool_result?;
            return Ok(());
        }
        self.finish_model_attempt_diagnostic_from_ledger(
            &second_model_diagnostic_id,
            run_id,
            &second_model_call_ref,
            &second_model_attempt_id,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn aggregate_tool_observations(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        results: &[ModelToolResult],
        observations: &[LineageNode],
    ) -> Result<(LineageNode, Vec<EventProposal>), EngineError> {
        if observations.len() != results.len()
            || observations.is_empty()
            || observations
                .iter()
                .any(|node| node.kind != LineageNodeKind::ToolObservation)
        {
            return Err(EngineError::ControlStateCorrupt);
        }
        if observations.len() == 1 {
            return observations
                .iter()
                .next()
                .cloned()
                .map(|node| (node, Vec::new()))
                .ok_or(EngineError::ControlStateCorrupt);
        }

        let content = serde_json::to_string(
            &results
                .iter()
                .map(|result| {
                    serde_json::json!({
                        "callRef": result.call_ref,
                        "providerCallId": result.provider_call_id,
                        "contentHash": result.content_hash,
                    })
                })
                .collect::<Vec<_>>(),
        )
        .map_err(EngineError::serialization)?;
        let node_event_id = EventId::generate();
        let trace_event_id = TraceEventId::generate();
        let node = LineageNode {
            node_id: LineageNodeId::generate(),
            kind: LineageNodeKind::InputContribution,
            subject_ref: TraceRef::parse(model_call_ref.as_str())
                .map_err(EngineError::identifier)?,
            content_hash: Sha256Digest::hash_bytes(content.as_bytes()),
            content_code_point_length: Some(content.chars().count() as u64),
            schema_ref: None,
            producer_trace_event_id: Some(trace_event_id.clone()),
            created_by_event_id: node_event_id.clone(),
            created_at: self.now(),
        };
        let mut events = vec![self.proposal_with_id(
            node_event_id,
            scope,
            run_id,
            turn_id,
            Vec::new(),
            DomainEvent::LineageNodeCreated(node.clone()),
        )];
        for observation in observations {
            let edge_event_id = EventId::generate();
            events.push(self.proposal_with_id(
                edge_event_id.clone(),
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(DerivationEdge {
                    edge_id: DerivationEdgeId::generate(),
                    child_node_id: node.node_id.clone(),
                    parent_node_id: observation.node_id.clone(),
                    relation: DerivationRelation::DerivedFrom,
                    mappings: vec![LineageMapping {
                        child_selector: LineageSelector::Whole,
                        parent_selector: LineageSelector::Whole,
                    }],
                    producer_trace_event_id: trace_event_id.clone(),
                    created_by_event_id: edge_event_id,
                }),
            ));
        }
        Ok((node, events))
    }

    fn aggregate_side_effect_status(
        &self,
        statuses: &[ExternalSideEffectStatus],
    ) -> ExternalSideEffectStatus {
        if statuses.len() == 1 {
            return statuses[0].clone();
        }
        let state = if statuses
            .iter()
            .any(|status| status.state == ExternalEffectState::OutcomeUnknown)
        {
            ExternalEffectState::OutcomeUnknown
        } else if statuses
            .iter()
            .any(|status| status.state == ExternalEffectState::Applied)
        {
            ExternalEffectState::Applied
        } else if statuses
            .iter()
            .any(|status| status.state == ExternalEffectState::KnownNotApplied)
        {
            ExternalEffectState::KnownNotApplied
        } else if statuses
            .iter()
            .any(|status| status.state == ExternalEffectState::NotDispatched)
        {
            ExternalEffectState::NotDispatched
        } else {
            ExternalEffectState::NotApplicable
        };
        let mut aggregate = self.side_effect_status(state, None);
        aggregate.reason_code = Some("MULTIPLE_TOOL_CALLS".to_owned());
        aggregate
    }

    fn tool_batch_termination_context(
        &self,
        model_call_ref: &CallRef,
        current_call_ref: &CallRef,
        prior_results: &[ModelToolResult],
        prior_statuses: &[ExternalSideEffectStatus],
        current_status: &ExternalSideEffectStatus,
        pending_abortions: &[(CallRef, ExternalSideEffectStatus)],
    ) -> Result<(Vec<CallRef>, ExternalSideEffectStatus), EngineError> {
        if prior_results.len() != prior_statuses.len() {
            return Err(EngineError::ControlStateCorrupt);
        }
        let mut affected_call_refs = Vec::with_capacity(prior_results.len() + 2);
        affected_call_refs.push(model_call_ref.clone());
        affected_call_refs.extend(prior_results.iter().map(|result| result.call_ref.clone()));
        affected_call_refs.push(current_call_ref.clone());
        affected_call_refs.extend(
            pending_abortions
                .iter()
                .map(|(call_ref, _)| call_ref.clone()),
        );
        let unique_call_refs: BTreeSet<_> = affected_call_refs.iter().collect();
        if unique_call_refs.len() != affected_call_refs.len() {
            return Err(EngineError::ControlStateCorrupt);
        }

        let mut statuses = prior_statuses.to_vec();
        statuses.push(current_status.clone());
        statuses.extend(pending_abortions.iter().map(|(_, status)| status.clone()));
        Ok((
            affected_call_refs,
            self.aggregate_side_effect_status(&statuses),
        ))
    }

    fn stopped_tool_batch_context(
        &self,
        stop_request: &StopRequestState,
        prior_results: &[ModelToolResult],
        prior_statuses: &[ExternalSideEffectStatus],
        current_status: &ExternalSideEffectStatus,
        pending_abortions: &[(CallRef, ExternalSideEffectStatus)],
    ) -> Result<(Vec<CallRef>, ExternalSideEffectStatus), EngineError> {
        if prior_results.len() != prior_statuses.len() {
            return Err(EngineError::ControlStateCorrupt);
        }
        let mut affected_call_refs: Vec<_> = prior_results
            .iter()
            .map(|result| result.call_ref.clone())
            .collect();
        for call_ref in &stop_request.affected_call_refs {
            if !affected_call_refs.contains(call_ref) {
                affected_call_refs.push(call_ref.clone());
            }
        }
        for (call_ref, _) in pending_abortions {
            if !affected_call_refs.contains(call_ref) {
                affected_call_refs.push(call_ref.clone());
            }
        }
        if affected_call_refs.is_empty() {
            return Err(EngineError::ControlStateCorrupt);
        }
        let mut statuses = prior_statuses.to_vec();
        statuses.push(current_status.clone());
        statuses.extend(pending_abortions.iter().map(|(_, status)| status.clone()));
        Ok((
            affected_call_refs,
            self.aggregate_side_effect_status(&statuses),
        ))
    }

    fn persisted_pending_tool_abortions(
        &self,
        run_id: &RunId,
        pending: &VecDeque<PlannedToolCall>,
        reason_code: &str,
    ) -> Result<Vec<(CallRef, ExternalSideEffectStatus)>, EngineError> {
        let mut abortions = Vec::new();
        for call in pending.iter().filter(|call| call.persisted) {
            let persisted = self
                .persisted_tool_start(run_id, &call.call_ref)?
                .ok_or(EngineError::ControlStateCorrupt)?;
            let mut status = self.side_effect_status_with_operation(
                ExternalEffectState::NotDispatched,
                Some(persisted.idempotency_key_hash),
                persisted.operation_ref,
            );
            status.reason_code = Some(reason_code.to_owned());
            abortions.push((call.call_ref.clone(), status));
        }
        Ok(abortions)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_tool_cancelled(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        tool_call_ref: &CallRef,
        attempt_id: &ToolAttemptId,
        attempt: u32,
        effect_class: ToolEffectClass,
        idempotency_key_hash: Sha256Digest,
        operation_ref: Option<ExternalOperationRef>,
        tool_result: Result<arcwise_contracts::ToolOutput, ToolDispatchError>,
        stop_request: &StopRequestState,
        prior_results: &[ModelToolResult],
        prior_side_effect_statuses: &[ExternalSideEffectStatus],
        pending: &VecDeque<PlannedToolCall>,
    ) -> Result<(), EngineError> {
        let current_terminal_event_id = EventId::generate();
        let (terminal_event, attempt_event, payload_refs, side_effect_status) = match tool_result {
            Ok(output) => {
                let output_text =
                    serde_json::to_string(&output.content).map_err(EngineError::serialization)?;
                let output_payload = self.payloads.seal(
                    session_id,
                    PayloadPurpose::ToolResult,
                    "application/json",
                    output_text.as_bytes(),
                )?;
                let status = self.side_effect_status_with_operation(
                    match effect_class {
                        ToolEffectClass::ReadOnly => ExternalEffectState::NotApplicable,
                        ToolEffectClass::LocalMutation
                        | ToolEffectClass::IdempotentExternalMutation
                        | ToolEffectClass::NonIdempotentExternalMutation => {
                            ExternalEffectState::Applied
                        }
                    },
                    Some(idempotency_key_hash),
                    operation_ref,
                );
                (
                    DomainEvent::ToolCallCompleted {
                        call_ref: tool_call_ref.clone(),
                        payload_ref: output_payload.payload_ref.clone(),
                        output_hash: output_payload.content_hash,
                        side_effect_status: status.clone(),
                    },
                    DomainEvent::ToolAttemptCompleted {
                        call_ref: tool_call_ref.clone(),
                        attempt_id: attempt_id.clone(),
                        attempt,
                        side_effect_status: status.clone(),
                    },
                    vec![output_payload.payload_ref],
                    status,
                )
            }
            Err(ToolDispatchError::Execution(failure)) => {
                let mut status = self.side_effect_status_with_operation(
                    failure.external_effect_state,
                    Some(idempotency_key_hash),
                    operation_ref,
                );
                status.reason_code = Some(failure.stable_code.clone());
                (
                    DomainEvent::ToolCallAborted {
                        call_ref: tool_call_ref.clone(),
                        tool_error_code: failure.stable_code,
                        side_effect_status: status.clone(),
                    },
                    DomainEvent::ToolAttemptAborted {
                        call_ref: tool_call_ref.clone(),
                        attempt_id: attempt_id.clone(),
                        attempt,
                        reason_code: "USER_REQUESTED_STOP".to_owned(),
                        side_effect_status: status.clone(),
                    },
                    Vec::new(),
                    status,
                )
            }
            Err(
                ToolDispatchError::UnknownTool(_)
                | ToolDispatchError::ArgumentsInvalid
                | ToolDispatchError::ArgumentHashMismatch
                | ToolDispatchError::PermissionTargetInvalid,
            ) => {
                let stable_code = "TOOL_VALIDATION_CHANGED_DURING_CANCELLATION";
                let mut status = self.side_effect_status_with_operation(
                    ExternalEffectState::OutcomeUnknown,
                    Some(idempotency_key_hash),
                    operation_ref,
                );
                status.reason_code = Some(stable_code.to_owned());
                (
                    DomainEvent::ToolCallAborted {
                        call_ref: tool_call_ref.clone(),
                        tool_error_code: stable_code.to_owned(),
                        side_effect_status: status.clone(),
                    },
                    DomainEvent::ToolAttemptAborted {
                        call_ref: tool_call_ref.clone(),
                        attempt_id: attempt_id.clone(),
                        attempt,
                        reason_code: "USER_REQUESTED_STOP".to_owned(),
                        side_effect_status: status.clone(),
                    },
                    Vec::new(),
                    status,
                )
            }
        };
        let pending_abortions = self.persisted_pending_tool_abortions(
            run_id,
            pending,
            "TOOL_BATCH_STOPPED_BEFORE_DISPATCH",
        )?;
        let (affected_call_refs, aggregate_side_effect_status) = self.stopped_tool_batch_context(
            stop_request,
            prior_results,
            prior_side_effect_statuses,
            &side_effect_status,
            &pending_abortions,
        )?;
        let last_committed_event_id = pending_abortions.last().map_or_else(
            || current_terminal_event_id.clone(),
            |_| EventId::generate(),
        );
        let termination = RunTermination {
            kind: RunTerminationKind::UserRequestedStop,
            terminal_status: RunStatus::Cancelled,
            initiator: ActorRef::User {
                subject_id: USER_PRINCIPAL.to_owned(),
            },
            requested_at: Some(stop_request.requested_at),
            effective_at: self.now(),
            last_committed_event_id: last_committed_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: None,
            affected_call_refs,
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: aggregate_side_effect_status,
        };
        let mut events = vec![
            self.proposal(scope, run_id, turn_id, attempt_event),
            self.proposal_with_id(
                current_terminal_event_id,
                scope,
                run_id,
                turn_id,
                payload_refs,
                terminal_event,
            ),
        ];
        let pending_count = pending_abortions.len();
        for (index, (call_ref, status)) in pending_abortions.into_iter().enumerate() {
            let event = DomainEvent::ToolCallAborted {
                call_ref,
                tool_error_code: "TOOL_BATCH_STOPPED_BEFORE_DISPATCH".to_owned(),
                side_effect_status: status,
            };
            if index + 1 == pending_count {
                events.push(self.proposal_with_id(
                    last_committed_event_id.clone(),
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    event,
                ));
            } else {
                events.push(self.proposal(scope, run_id, turn_id, event));
            }
        }
        events.push(self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        let worker_command = self.worker_command(scope, run_id, "USER_REQUESTED_STOP");
        self.ledger.commit_command(
            "worker.tool_cancelled",
            RUNTIME_PRINCIPAL,
            &worker_command,
            events,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn tool_attempt_failed_proposal(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        tool_call_ref: &CallRef,
        attempt_id: &ToolAttemptId,
        attempt: u32,
        code: ErrorCode,
        stable_code: &str,
        safe_summary: &str,
        side_effect_status: ExternalSideEffectStatus,
        retry_scheduled: bool,
    ) -> EventProposal {
        self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ToolAttemptFailed {
                call_ref: tool_call_ref.clone(),
                attempt_id: attempt_id.clone(),
                attempt,
                tool_error_code: stable_code.to_owned(),
                error: SerializedError {
                    code,
                    safe_summary: safe_summary.to_owned(),
                    context: DiagnosticContext {
                        thread_id: match scope {
                            EventScope::Thread(id) => Some(id.clone()),
                            EventScope::Profile(_)
                            | EventScope::Workspace(_)
                            | EventScope::Session(_) => None,
                        },
                        run_id: Some(run_id.clone()),
                        turn_id: Some(turn_id.clone()),
                        call_ref: Some(tool_call_ref.clone()),
                        resource_refs: vec![attempt_id.to_string()],
                        ..DiagnosticContext::default()
                    },
                },
                side_effect_status,
                retry_scheduled,
            },
        )
    }

    fn finish_retryable_tool_attempt_diagnostic(
        &self,
        diagnostic_id: &DiagnosticId,
        receipt: &CommitReceipt,
        safe_summary: &str,
        side_effect_status: ExternalSideEffectStatus,
    ) -> Result<(), EngineError> {
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: self.now().max(started_at),
                ledger_event_refs: receipt.event_ids.clone(),
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: ErrorCode::ToolExecutionFailed,
                    failure_class: FailureClass::Tool,
                    safe_summary: safe_summary.to_owned(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: side_effect_status,
                }),
            },
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_tool_retry_wait_cancelled(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        tool_call_ref: &CallRef,
        mut side_effect_status: ExternalSideEffectStatus,
        stop_request: &StopRequestState,
        prior_results: &[ModelToolResult],
        prior_side_effect_statuses: &[ExternalSideEffectStatus],
        pending: &VecDeque<PlannedToolCall>,
    ) -> Result<(), EngineError> {
        side_effect_status.reason_code = Some("USER_STOP_DURING_RETRY_BACKOFF".to_owned());
        let pending_abortions = self.persisted_pending_tool_abortions(
            run_id,
            pending,
            "TOOL_BATCH_STOPPED_BEFORE_DISPATCH",
        )?;
        let (affected_call_refs, aggregate_side_effect_status) = self.stopped_tool_batch_context(
            stop_request,
            prior_results,
            prior_side_effect_statuses,
            &side_effect_status,
            &pending_abortions,
        )?;
        let current_terminal_event_id = EventId::generate();
        let last_committed_event_id = pending_abortions.last().map_or_else(
            || current_terminal_event_id.clone(),
            |_| EventId::generate(),
        );
        let termination = RunTermination {
            kind: RunTerminationKind::UserRequestedStop,
            terminal_status: RunStatus::Cancelled,
            initiator: local_user_actor(),
            requested_at: Some(stop_request.requested_at),
            effective_at: self.now(),
            last_committed_event_id: last_committed_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: None,
            affected_call_refs,
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: aggregate_side_effect_status,
        };
        let mut events = vec![self.proposal_with_id(
            current_terminal_event_id,
            scope,
            run_id,
            turn_id,
            Vec::new(),
            DomainEvent::ToolCallAborted {
                call_ref: tool_call_ref.clone(),
                tool_error_code: "USER_STOP_DURING_RETRY_BACKOFF".to_owned(),
                side_effect_status,
            },
        )];
        let pending_count = pending_abortions.len();
        for (index, (call_ref, status)) in pending_abortions.into_iter().enumerate() {
            let event = DomainEvent::ToolCallAborted {
                call_ref,
                tool_error_code: "TOOL_BATCH_STOPPED_BEFORE_DISPATCH".to_owned(),
                side_effect_status: status,
            };
            if index + 1 == pending_count {
                events.push(self.proposal_with_id(
                    last_committed_event_id.clone(),
                    scope,
                    run_id,
                    turn_id,
                    Vec::new(),
                    event,
                ));
            } else {
                events.push(self.proposal(scope, run_id, turn_id, event));
            }
        }
        events.push(self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        let command = self.worker_command(scope, run_id, "USER_STOP_DURING_RETRY_BACKOFF");
        self.ledger.commit_command(
            "worker.tool_retry_wait_cancelled",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_tool_failure(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        tool_call_ref: &CallRef,
        code: ErrorCode,
        stable_code: &str,
        safe_summary: &str,
        side_effect_status: ExternalSideEffectStatus,
        prior_results: &[ModelToolResult],
        prior_side_effect_statuses: &[ExternalSideEffectStatus],
        pending: &VecDeque<PlannedToolCall>,
        mut prefix_events: Vec<EventProposal>,
    ) -> Result<(), EngineError> {
        let pending_abortions = self.persisted_pending_tool_abortions(
            run_id,
            pending,
            "TOOL_BATCH_ABORTED_AFTER_FAILURE",
        )?;
        let (affected_call_refs, aggregate_side_effect_status) = self
            .tool_batch_termination_context(
                model_call_ref,
                tool_call_ref,
                prior_results,
                prior_side_effect_statuses,
                &side_effect_status,
                &pending_abortions,
            )?;
        let error = SerializedError {
            code,
            safe_summary: safe_summary.to_owned(),
            context: DiagnosticContext {
                thread_id: match scope {
                    EventScope::Thread(id) => Some(id.clone()),
                    EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                        None
                    }
                },
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                call_ref: Some(tool_call_ref.clone()),
                ..DiagnosticContext::default()
            },
        };
        let failure_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::ToolFailure,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: failure_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs,
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: aggregate_side_effect_status,
        };
        prefix_events.extend(pending_abortions.into_iter().map(|(call_ref, status)| {
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ToolCallAborted {
                    call_ref,
                    tool_error_code: "TOOL_BATCH_ABORTED_AFTER_FAILURE".to_owned(),
                    side_effect_status: status,
                },
            )
        }));
        prefix_events.push(self.proposal_with_id(
            failure_event_id,
            scope,
            run_id,
            turn_id,
            Vec::new(),
            DomainEvent::ToolCallFailed {
                call_ref: tool_call_ref.clone(),
                tool_error_code: stable_code.to_owned(),
                error,
                side_effect_status,
            },
        ));
        prefix_events.push(self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        let command = self.worker_command(scope, run_id, stable_code);
        self.ledger.commit_command(
            "worker.tool_failure",
            RUNTIME_PRINCIPAL,
            &command,
            prefix_events,
        )?;
        Ok(())
    }

    fn side_effect_status(
        &self,
        state: ExternalEffectState,
        idempotency_key_hash: Option<Sha256Digest>,
    ) -> ExternalSideEffectStatus {
        self.side_effect_status_with_operation(state, idempotency_key_hash, None)
    }

    fn side_effect_status_with_operation(
        &self,
        state: ExternalEffectState,
        idempotency_key_hash: Option<Sha256Digest>,
        operation_ref: Option<ExternalOperationRef>,
    ) -> ExternalSideEffectStatus {
        ExternalSideEffectStatus {
            state,
            operation_ref,
            idempotency_key_hash,
            receipt_ref: None,
            reason_code: None,
            checked_at: self.now(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_final_text_or_reject(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        lineage_nodes: Vec<LineageNode>,
        lineage_edges: Vec<DerivationEdge>,
        final_parent_node_id: LineageNodeId,
        external_side_effect_status: ExternalSideEffectStatus,
        provider_request_id: &str,
        content: String,
        diagnostic_context: &DiagnosticContext,
        parent_diagnostic_id: &DiagnosticId,
        streamed_message: Option<&StreamedMessageState>,
    ) -> Result<(), EngineError> {
        let rejection_effect_status = external_side_effect_status.clone();
        let provenance_diagnostic_id = self.diagnostics.start(NewOperationDiagnostic {
            context: child_diagnostic_context(
                diagnostic_context,
                model_call_ref,
                parent_diagnostic_id,
            ),
            parent_diagnostic_id: Some(parent_diagnostic_id.clone()),
            operation_kind: OperationKind::ProvenanceValidation,
            stage: OperationStage::ResultValidation,
            resource_refs: vec![model_call_ref.to_string()],
            started_at: self.now(),
            attempt: 1,
            payload: None,
        })?;
        match self.commit_final_text(
            scope,
            session_id,
            run_id,
            turn_id,
            model_call_ref,
            lineage_nodes,
            lineage_edges,
            final_parent_node_id,
            external_side_effect_status,
            provider_request_id,
            content,
            streamed_message,
        ) {
            Ok(()) => {
                self.finish_provenance_diagnostic_from_ledger(&provenance_diagnostic_id, run_id)
            }
            Err(EngineError::Lineage(error)) => {
                self.commit_provenance_failure(
                    scope,
                    run_id,
                    turn_id,
                    model_call_ref,
                    provider_request_id,
                    error,
                    rejection_effect_status,
                    streamed_message,
                )?;
                self.finish_provenance_diagnostic_from_ledger(&provenance_diagnostic_id, run_id)
            }
            Err(error) => {
                self.finish_attempt_without_ledger(
                    &provenance_diagnostic_id,
                    ErrorCode::InternalInvariantViolation,
                    FailureClass::Provenance,
                    "publication could not complete after provenance validation",
                )?;
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_final_text(
        &self,
        scope: &EventScope,
        session_id: &SessionId,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        mut lineage_nodes: Vec<LineageNode>,
        mut lineage_edges: Vec<DerivationEdge>,
        final_parent_node_id: LineageNodeId,
        external_side_effect_status: ExternalSideEffectStatus,
        provider_request_id: &str,
        content: String,
        streamed_message: Option<&StreamedMessageState>,
    ) -> Result<(), EngineError> {
        let content_hash = Sha256Digest::hash_bytes(content.as_bytes());
        let content_code_point_length = content.chars().count() as u64;
        let message_id = streamed_message
            .map(|message| message.message_id.clone())
            .unwrap_or_else(MessageId::generate);
        let artifact_ref = ArtifactRef::generate();
        let generated_node_id = LineageNodeId::generate();
        let deliverable_node_id = LineageNodeId::generate();
        let generated_event_id = EventId::generate();
        let deliverable_event_id = EventId::generate();
        let generated_trace_id = TraceEventId::generate();
        let publication_trace_id = TraceEventId::generate();
        let generated_node = LineageNode {
            node_id: generated_node_id.clone(),
            kind: LineageNodeKind::ModelGeneration,
            subject_ref: TraceRef::parse(message_id.as_str()).map_err(EngineError::identifier)?,
            content_hash: content_hash.clone(),
            content_code_point_length: Some(content_code_point_length),
            schema_ref: None,
            producer_trace_event_id: Some(generated_trace_id.clone()),
            created_by_event_id: generated_event_id.clone(),
            created_at: self.now(),
        };
        let deliverable_node = LineageNode {
            node_id: deliverable_node_id.clone(),
            kind: LineageNodeKind::DeliverableArtifact,
            subject_ref: TraceRef::parse(artifact_ref.as_str()).map_err(EngineError::identifier)?,
            content_hash: content_hash.clone(),
            content_code_point_length: Some(content_code_point_length),
            schema_ref: None,
            producer_trace_event_id: Some(publication_trace_id.clone()),
            created_by_event_id: deliverable_event_id.clone(),
            created_at: self.now(),
        };
        let generated_edge_event_id = EventId::generate();
        let generated_edge = DerivationEdge {
            edge_id: DerivationEdgeId::generate(),
            child_node_id: generated_node_id.clone(),
            parent_node_id: final_parent_node_id,
            relation: DerivationRelation::DerivedFrom,
            mappings: vec![LineageMapping {
                child_selector: LineageSelector::Whole,
                parent_selector: LineageSelector::Whole,
            }],
            producer_trace_event_id: generated_trace_id,
            created_by_event_id: generated_edge_event_id.clone(),
        };
        let deliverable_edge_event_id = EventId::generate();
        let deliverable_edge = DerivationEdge {
            edge_id: DerivationEdgeId::generate(),
            child_node_id: deliverable_node_id.clone(),
            parent_node_id: generated_node_id,
            relation: DerivationRelation::DerivedFrom,
            mappings: vec![LineageMapping {
                child_selector: LineageSelector::Whole,
                parent_selector: LineageSelector::Whole,
            }],
            producer_trace_event_id: publication_trace_id.clone(),
            created_by_event_id: deliverable_edge_event_id.clone(),
        };
        lineage_nodes.push(generated_node.clone());
        lineage_nodes.push(deliverable_node.clone());
        lineage_edges.push(generated_edge.clone());
        lineage_edges.push(deliverable_edge.clone());
        self.publication_validator.validate(
            &lineage_nodes,
            &lineage_edges,
            &deliverable_node_id,
        )?;

        let message_payload = self.payloads.seal(
            session_id,
            PayloadPurpose::Message,
            "text/plain; charset=utf-8",
            content.as_bytes(),
        )?;
        let artifact_payload = self.payloads.seal(
            session_id,
            PayloadPurpose::Artifact,
            "text/plain; charset=utf-8",
            content.as_bytes(),
        )?;

        let sealed_event_id = EventId::generate();
        let validating_event_id = EventId::generate();
        let validated_event_id = EventId::generate();
        let published_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::NormalCompletion,
            terminal_status: RunStatus::Completed,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: published_event_id.clone(),
            last_checkpoint_ref: streamed_message
                .and_then(|message| message.last_checkpoint_ref.clone()),
            error_ref: None,
            affected_call_refs: vec![model_call_ref.clone()],
            partial_artifact_refs: Vec::new(),
            external_side_effect_status,
        };
        let mut events = vec![
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ModelCallCompleted {
                    call_ref: model_call_ref.clone(),
                    provider_request_id: provider_request_id.to_owned(),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::CompilingProvenance,
                },
            ),
        ];
        if streamed_message.is_none() {
            let snapshot_hash = self.run_snapshot_hash(run_id)?;
            events.push(self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::MessageStarted {
                    message_id: message_id.clone(),
                    model_call_ref: model_call_ref.clone(),
                    snapshot_hash,
                    stream_generation: STREAM_GENERATION,
                    stream_policy_version: STREAM_POLICY_VERSION,
                    content_type: MessageContentType::Text,
                },
            ));
        }
        let stream_generation =
            streamed_message.map_or(STREAM_GENERATION, |message| message.stream_generation);
        let delta_count = streamed_message.map_or(0, |message| message.delta_count);
        let last_delta_hash = streamed_message.and_then(|message| message.last_delta_hash.clone());
        events.extend([
            self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                vec![message_payload.payload_ref.clone()],
                DomainEvent::MessageEnded {
                    message_id,
                    stream_generation,
                    payload_ref: message_payload.payload_ref,
                    content_hash: message_payload.content_hash.clone(),
                    content_code_point_length,
                    delta_count,
                    last_delta_hash,
                    end_reason: MessageEndReason::ProviderCompleted,
                },
            ),
            self.proposal_with_id(
                generated_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(generated_node),
            ),
            self.proposal_with_id(
                deliverable_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(deliverable_node),
            ),
            self.proposal_with_id(
                generated_edge_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(generated_edge),
            ),
            self.proposal_with_id(
                deliverable_edge_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(deliverable_edge),
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::Validating,
                },
            ),
            self.proposal_with_id(
                sealed_event_id,
                scope,
                run_id,
                turn_id,
                vec![artifact_payload.payload_ref.clone()],
                DomainEvent::ArtifactSealed {
                    artifact_ref: artifact_ref.clone(),
                    role: ArtifactRole::Deliverable,
                    audience: ArtifactAudience::User,
                    payload_ref: Some(artifact_payload.payload_ref),
                    media_type: Some(artifact_payload.media_type),
                    byte_length: Some(artifact_payload.byte_length),
                    content_hash: artifact_payload.content_hash.clone(),
                    lineage_node_id: deliverable_node_id,
                    producer_trace_event_id: Some(publication_trace_id),
                },
            ),
            self.proposal_with_id(
                validating_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ArtifactValidationStarted {
                    artifact_ref: artifact_ref.clone(),
                },
            ),
            self.proposal_with_id(
                validated_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ArtifactValidated {
                    artifact_ref: artifact_ref.clone(),
                },
            ),
            self.proposal_with_id(
                published_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ArtifactPublished {
                    artifact_ref,
                    content_hash: artifact_payload.content_hash,
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ]);
        let worker_command = self.worker_command(scope, run_id, "model_final");
        self.ledger.commit_command(
            "worker.model_final",
            RUNTIME_PRINCIPAL,
            &worker_command,
            events,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_provenance_failure(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        provider_request_id: &str,
        lineage_error: crate::LineageError,
        external_side_effect_status: ExternalSideEffectStatus,
        streamed_message: Option<&StreamedMessageState>,
    ) -> Result<(), EngineError> {
        let failure_event_id = EventId::generate();
        let error = SerializedError {
            code: lineage_error_code(&lineage_error),
            safe_summary: lineage_error.to_string(),
            context: DiagnosticContext {
                thread_id: match scope {
                    EventScope::Thread(id) => Some(id.clone()),
                    EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                        None
                    }
                },
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                call_ref: Some(model_call_ref.clone()),
                ..DiagnosticContext::default()
            },
        };
        let termination = RunTermination {
            kind: RunTerminationKind::ProvenanceRejected,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: failure_event_id.clone(),
            last_checkpoint_ref: streamed_message
                .and_then(|message| message.last_checkpoint_ref.clone()),
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: vec![model_call_ref.clone()],
            partial_artifact_refs: Vec::new(),
            external_side_effect_status,
        };
        let mut events = vec![self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ModelCallCompleted {
                call_ref: model_call_ref.clone(),
                provider_request_id: provider_request_id.to_owned(),
            },
        )];
        if let Some(message) = streamed_message {
            events.push(self.message_aborted_proposal(
                scope,
                run_id,
                turn_id,
                message,
                error.clone(),
            ));
        }
        events.extend([
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunStageChanged {
                    status: RunStatus::CompilingProvenance,
                },
            ),
            self.proposal_with_id(
                failure_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ProvenanceRejected {
                    error: error.clone(),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ]);
        let worker_command = self.worker_command(scope, run_id, "PROVENANCE_REJECTED");
        self.ledger.commit_command(
            "worker.provenance_failure",
            RUNTIME_PRINCIPAL,
            &worker_command,
            events,
        )?;
        Ok(())
    }

    fn message_aborted_proposal(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        message: &StreamedMessageState,
        error: SerializedError,
    ) -> EventProposal {
        self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::MessageAborted {
                message_id: message.message_id.clone(),
                stream_generation: message.stream_generation,
                delta_count: message.delta_count,
                last_checkpoint_ref: message.last_checkpoint_ref.clone(),
                error,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_model_attempt_completed(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        call_ref: &CallRef,
        attempt_id: &ModelAttemptId,
        attempt: u32,
        response: &ModelResponse,
    ) -> Result<(), EngineError> {
        let event = self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ModelAttemptCompleted {
                call_ref: call_ref.clone(),
                attempt_id: attempt_id.clone(),
                attempt,
                provider_request_id: response.provider_request_id.clone(),
                usage: response.usage,
            },
        );
        let command =
            self.worker_command(scope, run_id, &format!("model_attempt_{attempt}_completed"));
        self.ledger.commit_command(
            "worker.model_attempt_completed",
            RUNTIME_PRINCIPAL,
            &command,
            vec![event],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn model_attempt_failed_proposal(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        call_ref: &CallRef,
        attempt_id: &ModelAttemptId,
        attempt: u32,
        code: ErrorCode,
        failure: &ModelFailure,
        retry_scheduled: bool,
    ) -> EventProposal {
        self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ModelAttemptFailed {
                call_ref: call_ref.clone(),
                attempt_id: attempt_id.clone(),
                attempt,
                provider_request_id: failure.provider_request_id.clone(),
                provider_error_code: failure.stable_code.clone(),
                error: SerializedError {
                    code,
                    safe_summary: failure.safe_summary.clone(),
                    context: DiagnosticContext {
                        thread_id: match scope {
                            EventScope::Thread(id) => Some(id.clone()),
                            EventScope::Profile(_)
                            | EventScope::Workspace(_)
                            | EventScope::Session(_) => None,
                        },
                        run_id: Some(run_id.clone()),
                        turn_id: Some(turn_id.clone()),
                        call_ref: Some(call_ref.clone()),
                        ..DiagnosticContext::default()
                    },
                },
                usage: failure.usage,
                retry_scheduled,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_model_retry_exhausted(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        call_ref: &CallRef,
        provider_request_id: Option<String>,
        attempt_failure: EventProposal,
        exhaustion: ModelRetryExhaustion,
    ) -> Result<(), EngineError> {
        let (kind, terminal_status, error_code, reason_code, summary) = match exhaustion {
            ModelRetryExhaustion::Budget => (
                RunTerminationKind::BudgetExceeded,
                RunStatus::BudgetExhausted,
                ErrorCode::ModelRetryBudgetExhausted,
                "MODEL_RETRY_BUDGET_EXHAUSTED",
                "model retry would exceed the resolved run budget",
            ),
            ModelRetryExhaustion::Deadline => (
                RunTerminationKind::DeadlineExceeded,
                RunStatus::DeadlineExhausted,
                ErrorCode::ModelRetryDeadlineExhausted,
                "MODEL_RETRY_DEADLINE_EXHAUSTED",
                "model retry would exceed the resolved run deadline",
            ),
        };
        let error = SerializedError {
            code: error_code,
            safe_summary: summary.to_owned(),
            context: DiagnosticContext {
                thread_id: match scope {
                    EventScope::Thread(id) => Some(id.clone()),
                    EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                        None
                    }
                },
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                call_ref: Some(call_ref.clone()),
                ..DiagnosticContext::default()
            },
        };
        let aborted_event_id = EventId::generate();
        let termination = RunTermination {
            kind,
            terminal_status,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: aborted_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: vec![call_ref.clone()],
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: ExternalSideEffectStatus::none(self.now()),
        };
        let events = vec![
            attempt_failure,
            self.proposal_with_id(
                aborted_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelCallAborted {
                    call_ref: call_ref.clone(),
                    provider_request_id,
                    reason_code: reason_code.to_owned(),
                    error: Some(error),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ];
        let command = self.worker_command(scope, run_id, reason_code);
        self.ledger.commit_command(
            "worker.model_retry_exhausted",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(())
    }

    fn commit_model_retry_wait_cancelled(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        call_ref: &CallRef,
        stop_request: &StopRequestState,
    ) -> Result<(), EngineError> {
        let aborted_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::UserRequestedStop,
            terminal_status: RunStatus::Cancelled,
            initiator: ActorRef::User {
                subject_id: USER_PRINCIPAL.to_owned(),
            },
            requested_at: Some(stop_request.requested_at),
            effective_at: self.now(),
            last_committed_event_id: aborted_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: None,
            affected_call_refs: stop_request.affected_call_refs.clone(),
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: stop_request.external_side_effect_status.clone(),
        };
        let events = vec![
            self.proposal_with_id(
                aborted_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelCallAborted {
                    call_ref: call_ref.clone(),
                    provider_request_id: None,
                    reason_code: "USER_REQUESTED_STOP".to_owned(),
                    error: None,
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ];
        let command = self.worker_command(scope, run_id, "model_retry_wait_cancelled");
        self.ledger.commit_command(
            "worker.model_retry_wait_cancelled",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_model_failure(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        provider_request_id: Option<String>,
        stable_code: &str,
        safe_summary: &str,
        code: ErrorCode,
        streamed_message: Option<&StreamedMessageState>,
        failed_attempt: Option<FailedModelAttempt<'_>>,
    ) -> Result<(), EngineError> {
        let context = DiagnosticContext {
            thread_id: match scope {
                EventScope::Thread(id) => Some(id.clone()),
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => None,
            },
            run_id: Some(run_id.clone()),
            turn_id: Some(turn_id.clone()),
            call_ref: Some(model_call_ref.clone()),
            ..DiagnosticContext::default()
        };
        let error = SerializedError {
            code,
            safe_summary: safe_summary.to_owned(),
            context,
        };
        let failure_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::ModelFailure,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: failure_event_id.clone(),
            last_checkpoint_ref: streamed_message
                .and_then(|message| message.last_checkpoint_ref.clone()),
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: vec![model_call_ref.clone()],
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: ExternalSideEffectStatus::none(self.now()),
        };
        let mut events = Vec::new();
        if let Some(attempt) = failed_attempt {
            events.push(self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ModelAttemptFailed {
                    call_ref: model_call_ref.clone(),
                    attempt_id: attempt.attempt_id.clone(),
                    attempt: attempt.attempt,
                    provider_request_id: provider_request_id.clone(),
                    provider_error_code: stable_code.to_owned(),
                    error: error.clone(),
                    usage: attempt.usage,
                    retry_scheduled: false,
                },
            ));
        }
        if let Some(message) = streamed_message {
            events.push(self.message_aborted_proposal(
                scope,
                run_id,
                turn_id,
                message,
                error.clone(),
            ));
        }
        events.extend([
            self.proposal_with_id(
                failure_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelCallFailed {
                    call_ref: model_call_ref.clone(),
                    provider_request_id,
                    provider_error_code: stable_code.to_owned(),
                    error: error.clone(),
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ]);
        let worker_command = self.worker_command(scope, run_id, stable_code);
        self.ledger.commit_command(
            "worker.model_failure",
            RUNTIME_PRINCIPAL,
            &worker_command,
            events,
        )?;
        Ok(())
    }

    fn commit_model_cancelled(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        stop_request: &StopRequestState,
        attempt: CancelledModelAttempt<'_>,
    ) -> Result<(), EngineError> {
        let aborted_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::UserRequestedStop,
            terminal_status: RunStatus::Cancelled,
            initiator: ActorRef::User {
                subject_id: USER_PRINCIPAL.to_owned(),
            },
            requested_at: Some(stop_request.requested_at),
            effective_at: self.now(),
            last_committed_event_id: aborted_event_id.clone(),
            last_checkpoint_ref: attempt
                .streamed_message
                .and_then(|message| message.last_checkpoint_ref.clone()),
            error_ref: None,
            affected_call_refs: stop_request.affected_call_refs.clone(),
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: stop_request.external_side_effect_status.clone(),
        };
        let mut events = Vec::new();
        if let Some(message) = attempt.streamed_message {
            let error = SerializedError {
                code: ErrorCode::RunCancelled,
                safe_summary: "model stream was stopped by the user".to_owned(),
                context: DiagnosticContext {
                    thread_id: match scope {
                        EventScope::Thread(id) => Some(id.clone()),
                        EventScope::Profile(_)
                        | EventScope::Workspace(_)
                        | EventScope::Session(_) => None,
                    },
                    run_id: Some(run_id.clone()),
                    turn_id: Some(turn_id.clone()),
                    call_ref: Some(attempt.call_ref.clone()),
                    ..DiagnosticContext::default()
                },
            };
            events.push(self.message_aborted_proposal(scope, run_id, turn_id, message, error));
        }
        events.push(self.proposal(
            scope,
            run_id,
            turn_id,
            DomainEvent::ModelAttemptAborted {
                call_ref: attempt.call_ref.clone(),
                attempt_id: attempt.attempt_id.clone(),
                attempt: attempt.attempt,
                provider_request_id: attempt.provider_request_id.clone(),
                reason_code: "USER_REQUESTED_STOP".to_owned(),
                usage: attempt.usage,
            },
        ));
        events.extend([
            self.proposal_with_id(
                aborted_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ModelCallAborted {
                    call_ref: attempt.call_ref.clone(),
                    provider_request_id: attempt.provider_request_id,
                    reason_code: "USER_REQUESTED_STOP".to_owned(),
                    error: None,
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ]);
        let worker_command = self.worker_command(scope, run_id, "USER_REQUESTED_STOP");
        self.ledger.commit_command(
            "worker.model_cancelled",
            RUNTIME_PRINCIPAL,
            &worker_command,
            events,
        )?;
        Ok(())
    }

    fn register_cancellation(
        &self,
        run_id: &RunId,
        cancellation: CancellationToken,
    ) -> Result<(), EngineError> {
        let mut active = self
            .active_cancellations
            .lock()
            .map_err(|_| EngineError::ControlStateCorrupt)?;
        if active.insert(run_id.clone(), cancellation).is_some() {
            return Err(EngineError::ActiveCancellationAlreadyRegistered(
                run_id.clone(),
            ));
        }
        Ok(())
    }

    fn cancellation_is_active(&self, run_id: &RunId) -> Result<bool, EngineError> {
        Ok(self
            .active_cancellations
            .lock()
            .map_err(|_| EngineError::ControlStateCorrupt)?
            .contains_key(run_id))
    }

    fn remove_cancellation(&self, run_id: &RunId) -> Result<(), EngineError> {
        let removed = self
            .active_cancellations
            .lock()
            .map_err(|_| EngineError::ControlStateCorrupt)?
            .remove(run_id);
        if removed.is_none() {
            return Err(EngineError::ActiveCancellationMissing(run_id.clone()));
        }
        Ok(())
    }

    fn run_events(&self, run_id: &RunId) -> Result<Vec<EventEnvelope>, EngineError> {
        let events: Vec<_> = self
            .ledger
            .replay(None, 10_000)?
            .into_iter()
            .filter(|event| event.run_id.as_ref() == Some(run_id))
            .collect();
        if events.is_empty() {
            return Err(EngineError::CommittedRunMissing);
        }
        Ok(events)
    }

    fn validate_pending_interaction_response(
        &self,
        command: &CommandEnvelope<RespondInteractionCommand>,
        interaction: &PendingInteraction,
    ) -> Result<(), EngineError> {
        if command.payload.interaction_id != interaction.interaction_id {
            return Err(EngineError::UnknownInteraction(
                command.payload.interaction_id.clone(),
            ));
        }
        if command.payload.request_hash != interaction.request_hash {
            return Err(EngineError::InteractionRequestHashMismatch(
                interaction.interaction_id.clone(),
            ));
        }
        if command.payload.responder != interaction.requested_from
            || command.payload.responder != local_user_actor()
        {
            return Err(EngineError::InteractionResponderUnauthorized);
        }
        let thread_id = match &command.scope {
            EventScope::Thread(thread_id) => thread_id,
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::InteractionRequiresThreadScope);
            }
        };
        if thread_id != &interaction.thread_id {
            return Err(EngineError::InteractionScopeMismatch(
                interaction.interaction_id.clone(),
            ));
        }
        if interaction.kind != InteractionKind::ToolPermission
            || interaction.tool_call_refs.is_empty()
            || interaction.tool_call_refs.len() != interaction.permission_scopes.len()
        {
            return Err(EngineError::InteractionContractInvalid(
                interaction.interaction_id.clone(),
            ));
        }
        if interaction
            .expires_at
            .is_some_and(|expires_at| expires_at <= self.now())
        {
            return Err(EngineError::InteractionExpired(
                interaction.interaction_id.clone(),
            ));
        }
        let run_events = self.run_events(&interaction.run_id)?;
        let request_event = run_events
            .iter()
            .find(|event| {
                matches!(
                    &event.event,
                    DomainEvent::InteractionRequested { interaction: recorded, .. }
                        if recorded.interaction_id == interaction.interaction_id
                )
            })
            .ok_or_else(|| EngineError::UnknownInteraction(interaction.interaction_id.clone()))?;
        if request_event.scope_sequence != interaction.checkpoint_sequence
            || request_event.scope != command.scope
            || request_event.run_id.as_ref() != Some(&interaction.run_id)
            || request_event.turn_id.as_ref() != Some(&interaction.turn_id)
            || run_events
                .iter()
                .any(|event| matches!(event.event, DomainEvent::RunTerminated(_)))
        {
            return Err(EngineError::InteractionCheckpointInvalid(
                interaction.interaction_id.clone(),
            ));
        }
        let active = run_events
            .iter()
            .rev()
            .find_map(|event| match &event.event {
                DomainEvent::RunStageChanged { status } => Some(*status),
                DomainEvent::RunStarted { .. } => Some(RunStatus::Running),
                _ => None,
            });
        if active != Some(RunStatus::WaitingForUserApproval) {
            return Err(EngineError::InteractionRunNotWaiting(
                interaction.run_id.clone(),
            ));
        }
        Ok(())
    }

    fn persisted_tool_start(
        &self,
        run_id: &RunId,
        tool_call_ref: &CallRef,
    ) -> Result<Option<PersistedToolStart>, EngineError> {
        let mut starts =
            self.run_events(run_id)?
                .into_iter()
                .filter_map(|event| match event.event {
                    DomainEvent::ToolCallStarted {
                        call_ref,
                        model_call_ref,
                        provider_call_id,
                        tool_name,
                        argument_payload_ref,
                        argument_hash,
                        effect_class,
                        operation_ref,
                        idempotency_key_hash,
                        outcome_query_support,
                    } if &call_ref == tool_call_ref => Some(PersistedToolStart {
                        model_call_ref,
                        provider_call_id: if provider_call_id.is_empty() {
                            legacy_provider_call_id(&call_ref)
                        } else {
                            provider_call_id
                        },
                        tool_name,
                        argument_payload_ref,
                        argument_hash,
                        effect_class,
                        operation_ref,
                        idempotency_key_hash,
                        outcome_query_support,
                    }),
                    _ => None,
                });
        let first = starts.next();
        if starts.next().is_some() {
            return Err(EngineError::InteractionToolCallDuplicated(
                tool_call_ref.clone(),
            ));
        }
        Ok(first)
    }

    fn reconstruct_model_loop_state(
        &self,
        events: &[EventEnvelope],
        session_id: &SessionId,
    ) -> Result<ModelLoopState, EngineError> {
        let mut round_order = Vec::new();
        let mut starts = BTreeMap::new();
        let mut start_order = Vec::new();
        let mut completions = BTreeMap::new();

        for event in events {
            match &event.event {
                DomainEvent::ModelCallCompleted { call_ref, .. } => {
                    if !round_order.contains(call_ref) {
                        round_order.push(call_ref.clone());
                    }
                }
                DomainEvent::ToolCallStarted {
                    call_ref,
                    model_call_ref,
                    provider_call_id,
                    tool_name,
                    argument_payload_ref,
                    argument_hash,
                    effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    outcome_query_support,
                } => {
                    let start = PersistedToolStart {
                        model_call_ref: model_call_ref.clone(),
                        provider_call_id: if provider_call_id.is_empty() {
                            legacy_provider_call_id(call_ref)
                        } else {
                            provider_call_id.clone()
                        },
                        tool_name: tool_name.clone(),
                        argument_payload_ref: argument_payload_ref.clone(),
                        argument_hash: argument_hash.clone(),
                        effect_class: *effect_class,
                        operation_ref: operation_ref.clone(),
                        idempotency_key_hash: idempotency_key_hash.clone(),
                        outcome_query_support: *outcome_query_support,
                    };
                    if starts.insert(call_ref.clone(), start).is_some() {
                        return Err(EngineError::InteractionToolCallDuplicated(call_ref.clone()));
                    }
                    start_order.push(call_ref.clone());
                }
                DomainEvent::ToolCallCompleted {
                    call_ref,
                    payload_ref,
                    output_hash,
                    side_effect_status,
                } => match completions.entry(call_ref.clone()) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert((
                            payload_ref.clone(),
                            output_hash.clone(),
                            side_effect_status.clone(),
                        ));
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {
                        return Err(EngineError::ControlStateCorrupt);
                    }
                },
                _ => {}
            }
        }

        let mut state = ModelLoopState::default();
        let mut adopted_completions = BTreeSet::new();
        for model_call_ref in round_order {
            let mut results = Vec::new();
            for call_ref in &start_order {
                let start = starts
                    .get(call_ref)
                    .ok_or(EngineError::ControlStateCorrupt)?;
                if start.model_call_ref.as_ref() != Some(&model_call_ref) {
                    continue;
                }
                let Some((output_payload_ref, output_hash, side_effect_status)) =
                    completions.get(call_ref)
                else {
                    continue;
                };
                let argument_payload_ref = start
                    .argument_payload_ref
                    .as_ref()
                    .ok_or(EngineError::ControlStateCorrupt)?;
                let argument_bytes = self.payloads.open(
                    argument_payload_ref,
                    session_id,
                    PayloadPurpose::ToolIntent,
                )?;
                if Sha256Digest::hash_bytes(&argument_bytes) != start.argument_hash {
                    return Err(EngineError::InteractionRequestPayloadMismatch);
                }
                let arguments =
                    serde_json::from_slice(&argument_bytes).map_err(EngineError::serialization)?;
                let output_bytes = self.payloads.open(
                    output_payload_ref,
                    session_id,
                    PayloadPurpose::ToolResult,
                )?;
                if Sha256Digest::hash_bytes(&output_bytes) != *output_hash {
                    return Err(EngineError::InteractionRequestPayloadMismatch);
                }
                let content = String::from_utf8(output_bytes)
                    .map_err(|_| EngineError::ToolResultInvalidUtf8(call_ref.clone()))?;
                results.push(ModelToolResult {
                    call_ref: call_ref.clone(),
                    provider_call_id: start.provider_call_id.clone(),
                    tool_name: start.tool_name.clone(),
                    arguments,
                    content,
                    content_hash: output_hash.clone(),
                });
                state.side_effect_statuses.push(side_effect_status.clone());
                adopted_completions.insert(call_ref.clone());
            }
            if !results.is_empty() {
                state.tool_rounds.push(ModelToolRound {
                    model_call_ref,
                    results,
                });
            }
        }
        if adopted_completions.len() != completions.len() {
            return Err(EngineError::ControlStateCorrupt);
        }
        Ok(state)
    }

    fn commit_non_allow_interaction_response(
        &self,
        command: &CommandEnvelope<RespondInteractionCommand>,
        interaction: &PendingInteraction,
        run_events: &[EventEnvelope],
    ) -> Result<(), EngineError> {
        if interaction.tool_call_refs.is_empty() {
            return Err(EngineError::InteractionContractInvalid(
                interaction.interaction_id.clone(),
            ));
        }
        let (model_call_ref, _) = interaction_model_call(run_events, interaction)?;
        let terminal_event_id = EventId::generate();
        let responded_at = self.now();
        let (interaction_terminal, termination_kind, terminal_status, error_ref) =
            match command.payload.response {
                InteractionResponse::Deny => (
                    DomainEvent::InteractionResponded {
                        interaction_id: interaction.interaction_id.clone(),
                        request_hash: interaction.request_hash.clone(),
                        response: InteractionResponse::Deny,
                        responder: command.payload.responder.clone(),
                        responded_at,
                    },
                    RunTerminationKind::PolicyDenied,
                    RunStatus::Failed,
                    Some(ErrorRef::generate()),
                ),
                InteractionResponse::Cancel => (
                    DomainEvent::InteractionCancelled {
                        interaction_id: interaction.interaction_id.clone(),
                        request_hash: interaction.request_hash.clone(),
                        cancelled_by: command.payload.responder.clone(),
                        cancelled_at: responded_at,
                    },
                    RunTerminationKind::UserRequestedStop,
                    RunStatus::Cancelled,
                    None,
                ),
                InteractionResponse::Allow => return Err(EngineError::ControlStateCorrupt),
            };
        let mut statuses = Vec::with_capacity(interaction.tool_call_refs.len());
        let mut tool_terminals = Vec::with_capacity(interaction.tool_call_refs.len());
        for tool_call_ref in &interaction.tool_call_refs {
            let persisted = self
                .persisted_tool_start(&interaction.run_id, tool_call_ref)?
                .ok_or_else(|| {
                    EngineError::InteractionToolStateMismatch(interaction.interaction_id.clone())
                })?;
            let side_effect_status = self.side_effect_status_with_operation(
                ExternalEffectState::NotDispatched,
                Some(persisted.idempotency_key_hash),
                persisted.operation_ref,
            );
            let terminal = match command.payload.response {
                InteractionResponse::Deny => DomainEvent::ToolCallFailed {
                    call_ref: tool_call_ref.clone(),
                    tool_error_code: "TOOL_PERMISSION_DENIED".to_owned(),
                    error: SerializedError {
                        code: ErrorCode::PermissionDenied,
                        safe_summary: "tool execution was denied by the responder".to_owned(),
                        context: DiagnosticContext {
                            thread_id: Some(interaction.thread_id.clone()),
                            run_id: Some(interaction.run_id.clone()),
                            turn_id: Some(interaction.turn_id.clone()),
                            call_ref: Some(tool_call_ref.clone()),
                            ..DiagnosticContext::default()
                        },
                    },
                    side_effect_status: side_effect_status.clone(),
                },
                InteractionResponse::Cancel => DomainEvent::ToolCallAborted {
                    call_ref: tool_call_ref.clone(),
                    tool_error_code: "INTERACTION_CANCELLED".to_owned(),
                    side_effect_status: side_effect_status.clone(),
                },
                InteractionResponse::Allow => return Err(EngineError::ControlStateCorrupt),
            };
            statuses.push(side_effect_status);
            tool_terminals.push(terminal);
        }
        let side_effect_status = self.aggregate_side_effect_status(&statuses);
        let mut affected_call_refs = vec![model_call_ref];
        affected_call_refs.extend(interaction.tool_call_refs.iter().cloned());
        let termination = RunTermination {
            kind: termination_kind,
            terminal_status,
            initiator: command.payload.responder.clone(),
            requested_at: Some(responded_at),
            effective_at: responded_at,
            last_committed_event_id: terminal_event_id.clone(),
            last_checkpoint_ref: Some(interaction.checkpoint_ref.clone()),
            error_ref,
            affected_call_refs,
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: side_effect_status,
        };
        let mut events = vec![
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::RespondInteraction,
                    actor: command.payload.responder.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                interaction_terminal,
            ),
        ];
        let terminal_count = tool_terminals.len();
        for (index, terminal) in tool_terminals.into_iter().enumerate() {
            let event = if index + 1 == terminal_count {
                self.proposal_with_id(
                    terminal_event_id.clone(),
                    &command.scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    Vec::new(),
                    terminal,
                )
            } else {
                self.proposal(
                    &command.scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    terminal,
                )
            };
            events.push(event);
        }
        events.push(self.proposal(
            &command.scope,
            &interaction.run_id,
            &interaction.turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        self.ledger
            .commit_command(RESPOND_INTERACTION_METHOD, USER_PRINCIPAL, command, events)?;
        Ok(())
    }

    fn commit_stop_waiting_interaction(
        &self,
        command: &CommandEnvelope<StopRunCommand>,
        interaction: &PendingInteraction,
        run_events: &[EventEnvelope],
    ) -> Result<CommitReceipt, EngineError> {
        if interaction.tool_call_refs.is_empty() {
            return Err(EngineError::InteractionContractInvalid(
                interaction.interaction_id.clone(),
            ));
        }
        let model_call_ref = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ModelCallCompleted { call_ref, .. } => Some(call_ref.clone()),
                _ => None,
            })
            .ok_or(EngineError::InteractionModelCallMissing)?;
        let mut statuses = Vec::with_capacity(interaction.tool_call_refs.len());
        for tool_call_ref in &interaction.tool_call_refs {
            let persisted = self
                .persisted_tool_start(&interaction.run_id, tool_call_ref)?
                .ok_or_else(|| {
                    EngineError::InteractionToolStateMismatch(interaction.interaction_id.clone())
                })?;
            let mut status = self.side_effect_status_with_operation(
                ExternalEffectState::NotDispatched,
                Some(persisted.idempotency_key_hash),
                persisted.operation_ref,
            );
            status.reason_code = Some("USER_STOPPED_PENDING_INTERACTION".to_owned());
            statuses.push(status);
        }
        let side_effect_status = self.aggregate_side_effect_status(&statuses);
        let actor = local_user_actor();
        let action_id = UserActionId::generate();
        let requested_at = self.now();
        let terminal_event_id = EventId::generate();
        let mut affected_call_refs = vec![model_call_ref];
        affected_call_refs.extend(interaction.tool_call_refs.iter().cloned());
        let termination = RunTermination {
            kind: RunTerminationKind::UserRequestedStop,
            terminal_status: RunStatus::Cancelled,
            initiator: actor.clone(),
            requested_at: Some(requested_at),
            effective_at: requested_at,
            last_committed_event_id: terminal_event_id.clone(),
            last_checkpoint_ref: Some(interaction.checkpoint_ref.clone()),
            error_ref: None,
            affected_call_refs: affected_call_refs.clone(),
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: side_effect_status.clone(),
        };
        let mut events = vec![
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: action_id.clone(),
                    action: UserActionKind::StopRun,
                    actor: actor.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::RunStopRequested {
                    action_id,
                    requested_at,
                    affected_call_refs,
                    external_side_effect_status: side_effect_status.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::InteractionCancelled {
                    interaction_id: interaction.interaction_id.clone(),
                    request_hash: interaction.request_hash.clone(),
                    cancelled_by: actor,
                    cancelled_at: requested_at,
                },
            ),
        ];
        let call_count = interaction.tool_call_refs.len();
        for (index, (tool_call_ref, status)) in
            interaction.tool_call_refs.iter().zip(statuses).enumerate()
        {
            let terminal = DomainEvent::ToolCallAborted {
                call_ref: tool_call_ref.clone(),
                tool_error_code: "USER_STOPPED_PENDING_INTERACTION".to_owned(),
                side_effect_status: status,
            };
            let proposal = if index + 1 == call_count {
                self.proposal_with_id(
                    terminal_event_id.clone(),
                    &command.scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    Vec::new(),
                    terminal,
                )
            } else {
                self.proposal(
                    &command.scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    terminal,
                )
            };
            events.push(proposal);
        }
        events.push(self.proposal(
            &command.scope,
            &interaction.run_id,
            &interaction.turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        self.ledger
            .commit_command(STOP_METHOD, USER_PRINCIPAL, command, events)
            .map_err(EngineError::from)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_interaction_validation_failure(
        &self,
        command: &CommandEnvelope<RespondInteractionCommand>,
        interaction: &PendingInteraction,
        model_call_ref: &CallRef,
        tool_call_ref: &CallRef,
        code: ErrorCode,
        stable_code: &str,
        safe_summary: &str,
    ) -> Result<(), EngineError> {
        if !interaction.tool_call_refs.contains(tool_call_ref) {
            return Err(EngineError::InteractionToolStateMismatch(
                interaction.interaction_id.clone(),
            ));
        }
        let mut statuses = Vec::with_capacity(interaction.tool_call_refs.len());
        for call_ref in &interaction.tool_call_refs {
            let persisted = self
                .persisted_tool_start(&interaction.run_id, call_ref)?
                .ok_or_else(|| {
                    EngineError::InteractionToolStateMismatch(interaction.interaction_id.clone())
                })?;
            let mut status = self.side_effect_status_with_operation(
                ExternalEffectState::NotDispatched,
                Some(persisted.idempotency_key_hash),
                persisted.operation_ref,
            );
            status.reason_code = Some(if call_ref == tool_call_ref {
                stable_code.to_owned()
            } else {
                "TOOL_BATCH_VALIDATION_ABORTED".to_owned()
            });
            statuses.push(status);
        }
        let aggregate_status = self.aggregate_side_effect_status(&statuses);
        let responded_at = self.now();
        let failure_event_id = EventId::generate();
        let error = SerializedError {
            code,
            safe_summary: safe_summary.to_owned(),
            context: DiagnosticContext {
                thread_id: Some(interaction.thread_id.clone()),
                run_id: Some(interaction.run_id.clone()),
                turn_id: Some(interaction.turn_id.clone()),
                call_ref: Some(tool_call_ref.clone()),
                ..DiagnosticContext::default()
            },
        };
        let termination = RunTermination {
            kind: RunTerminationKind::ToolFailure,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: Some(responded_at),
            effective_at: responded_at,
            last_committed_event_id: failure_event_id.clone(),
            last_checkpoint_ref: Some(interaction.checkpoint_ref.clone()),
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: std::iter::once(model_call_ref.clone())
                .chain(interaction.tool_call_refs.iter().cloned())
                .collect(),
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: aggregate_status,
        };
        let mut events = vec![
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::UserActionRecorded {
                    action_id: UserActionId::generate(),
                    action: UserActionKind::RespondInteraction,
                    actor: command.payload.responder.clone(),
                },
            ),
            self.proposal(
                &command.scope,
                &interaction.run_id,
                &interaction.turn_id,
                DomainEvent::InteractionResponded {
                    interaction_id: interaction.interaction_id.clone(),
                    request_hash: interaction.request_hash.clone(),
                    response: InteractionResponse::Allow,
                    responder: command.payload.responder.clone(),
                    responded_at,
                },
            ),
        ];
        let mut failed_status = None;
        for (call_ref, status) in interaction.tool_call_refs.iter().zip(statuses) {
            if call_ref == tool_call_ref {
                failed_status = Some(status);
            } else {
                events.push(self.proposal(
                    &command.scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    DomainEvent::ToolCallAborted {
                        call_ref: call_ref.clone(),
                        tool_error_code: "TOOL_BATCH_VALIDATION_ABORTED".to_owned(),
                        side_effect_status: status,
                    },
                ));
            }
        }
        events.push(self.proposal_with_id(
            failure_event_id.clone(),
            &command.scope,
            &interaction.run_id,
            &interaction.turn_id,
            Vec::new(),
            DomainEvent::ToolCallFailed {
                call_ref: tool_call_ref.clone(),
                tool_error_code: stable_code.to_owned(),
                error,
                side_effect_status: failed_status.ok_or(EngineError::ControlStateCorrupt)?,
            },
        ));
        events.push(self.proposal(
            &command.scope,
            &interaction.run_id,
            &interaction.turn_id,
            DomainEvent::RunTerminated(termination),
        ));
        self.ledger
            .commit_command(RESPOND_INTERACTION_METHOD, USER_PRINCIPAL, command, events)?;
        Ok(())
    }

    fn commit_expired_interaction(
        &self,
        interaction: &PendingInteraction,
    ) -> Result<RunTermination, EngineError> {
        if interaction.tool_call_refs.is_empty() {
            return Err(EngineError::InteractionContractInvalid(
                interaction.interaction_id.clone(),
            ));
        }
        let run_events = self.run_events(&interaction.run_id)?;
        let model_call_ref = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ModelCallCompleted { call_ref, .. } => Some(call_ref.clone()),
                _ => None,
            })
            .ok_or(EngineError::InteractionModelCallMissing)?;
        let mut statuses = Vec::with_capacity(interaction.tool_call_refs.len());
        for tool_call_ref in &interaction.tool_call_refs {
            let persisted = self
                .persisted_tool_start(&interaction.run_id, tool_call_ref)?
                .ok_or_else(|| {
                    EngineError::InteractionToolStateMismatch(interaction.interaction_id.clone())
                })?;
            let mut status = self.side_effect_status_with_operation(
                ExternalEffectState::NotDispatched,
                Some(persisted.idempotency_key_hash),
                persisted.operation_ref,
            );
            status.reason_code = Some("INTERACTION_EXPIRED".to_owned());
            statuses.push(status);
        }
        let side_effect_status = self.aggregate_side_effect_status(&statuses);
        let expired_at = self.now();
        let terminal_event_id = EventId::generate();
        let termination = RunTermination {
            kind: RunTerminationKind::InteractionExpired,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: interaction.expires_at,
            effective_at: expired_at,
            last_committed_event_id: terminal_event_id.clone(),
            last_checkpoint_ref: Some(interaction.checkpoint_ref.clone()),
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: std::iter::once(model_call_ref)
                .chain(interaction.tool_call_refs.iter().cloned())
                .collect(),
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: side_effect_status.clone(),
        };
        let scope = EventScope::Thread(interaction.thread_id.clone());
        let mut events = vec![self.proposal(
            &scope,
            &interaction.run_id,
            &interaction.turn_id,
            DomainEvent::InteractionExpired {
                interaction_id: interaction.interaction_id.clone(),
                request_hash: interaction.request_hash.clone(),
                expired_at,
            },
        )];
        let call_count = interaction.tool_call_refs.len();
        for (index, (tool_call_ref, status)) in
            interaction.tool_call_refs.iter().zip(statuses).enumerate()
        {
            let terminal = DomainEvent::ToolCallAborted {
                call_ref: tool_call_ref.clone(),
                tool_error_code: "INTERACTION_EXPIRED".to_owned(),
                side_effect_status: status,
            };
            let proposal = if index + 1 == call_count {
                self.proposal_with_id(
                    terminal_event_id.clone(),
                    &scope,
                    &interaction.run_id,
                    &interaction.turn_id,
                    Vec::new(),
                    terminal,
                )
            } else {
                self.proposal(&scope, &interaction.run_id, &interaction.turn_id, terminal)
            };
            events.push(proposal);
        }
        events.push(self.proposal(
            &scope,
            &interaction.run_id,
            &interaction.turn_id,
            DomainEvent::RunTerminated(termination.clone()),
        ));
        let command = self.worker_command(&scope, &interaction.run_id, "interaction_expired");
        self.ledger.commit_command(
            "worker.interaction_expired",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(termination)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_tool_policy_failure(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        model_call_ref: &CallRef,
        tool_call_ref: &CallRef,
        provider_request_id: String,
        descriptor: &ToolDescriptor,
        argument_payload_ref: PayloadRef,
        argument_hash: Sha256Digest,
        idempotency_key_hash: Sha256Digest,
        operation_ref: Option<ExternalOperationRef>,
        intent_event_id: EventId,
        intent_node: LineageNode,
        intent_edge_event_id: EventId,
        intent_edge: DerivationEdge,
        error_code: ErrorCode,
        stable_code: &str,
        safe_summary: &str,
    ) -> Result<(), EngineError> {
        let mut side_effect_status = self.side_effect_status_with_operation(
            ExternalEffectState::NotDispatched,
            Some(idempotency_key_hash.clone()),
            operation_ref.clone(),
        );
        side_effect_status.reason_code = Some(stable_code.to_owned());
        let failure_event_id = EventId::generate();
        let error = SerializedError {
            code: error_code,
            safe_summary: safe_summary.to_owned(),
            context: DiagnosticContext {
                thread_id: match scope {
                    EventScope::Thread(thread_id) => Some(thread_id.clone()),
                    EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                        None
                    }
                },
                run_id: Some(run_id.clone()),
                turn_id: Some(turn_id.clone()),
                call_ref: Some(tool_call_ref.clone()),
                ..DiagnosticContext::default()
            },
        };
        let termination = RunTermination {
            kind: RunTerminationKind::PolicyDenied,
            terminal_status: RunStatus::Failed,
            initiator: ActorRef::Runtime,
            requested_at: None,
            effective_at: self.now(),
            last_committed_event_id: failure_event_id.clone(),
            last_checkpoint_ref: None,
            error_ref: Some(ErrorRef::generate()),
            affected_call_refs: vec![model_call_ref.clone(), tool_call_ref.clone()],
            partial_artifact_refs: Vec::new(),
            external_side_effect_status: side_effect_status.clone(),
        };
        let events = vec![
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::ModelCallCompleted {
                    call_ref: model_call_ref.clone(),
                    provider_request_id,
                },
            ),
            self.proposal_with_id(
                intent_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::LineageNodeCreated(intent_node),
            ),
            self.proposal_with_id(
                intent_edge_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::DerivationEdgeCreated(intent_edge),
            ),
            self.proposal_with_id(
                EventId::generate(),
                scope,
                run_id,
                turn_id,
                vec![argument_payload_ref.clone()],
                DomainEvent::ToolCallStarted {
                    call_ref: tool_call_ref.clone(),
                    model_call_ref: Some(model_call_ref.clone()),
                    provider_call_id: legacy_provider_call_id(tool_call_ref),
                    tool_name: descriptor.name.clone(),
                    argument_payload_ref: Some(argument_payload_ref),
                    argument_hash,
                    effect_class: descriptor.effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    outcome_query_support: descriptor.outcome_query_support,
                },
            ),
            self.proposal_with_id(
                failure_event_id,
                scope,
                run_id,
                turn_id,
                Vec::new(),
                DomainEvent::ToolCallFailed {
                    call_ref: tool_call_ref.clone(),
                    tool_error_code: stable_code.to_owned(),
                    error,
                    side_effect_status,
                },
            ),
            self.proposal(
                scope,
                run_id,
                turn_id,
                DomainEvent::RunTerminated(termination),
            ),
        ];
        let command = self.worker_command(scope, run_id, stable_code);
        self.ledger.commit_command(
            "worker.tool_permission_failure",
            RUNTIME_PRINCIPAL,
            &command,
            events,
        )?;
        Ok(())
    }

    fn finish_interaction_response_diagnostic(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
    ) -> Result<(), EngineError> {
        let ledger_event_refs = self
            .run_events(run_id)?
            .into_iter()
            .filter_map(|event| match event.event {
                DomainEvent::InteractionResponded { .. } => Some(event.event_id),
                _ => None,
            })
            .collect();
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: self.now().max(started_at),
                ledger_event_refs,
                outcome: DiagnosticOutcome::default(),
                failure: None,
            },
        )?;
        Ok(())
    }

    fn external_outcome(
        &self,
        run_id: &RunId,
        call_ref: &CallRef,
    ) -> Result<ExternalOutcomeView, EngineError> {
        self.external_outcomes(run_id)?
            .into_iter()
            .find(|outcome| &outcome.call_ref == call_ref)
            .ok_or_else(|| EngineError::UnknownExternalOutcomeCall(call_ref.clone()))
    }

    fn external_outcome_query_command_result(
        &self,
        command: &CommandEnvelope<QueryExternalOutcomeCommand>,
    ) -> Result<ExternalOutcomeView, EngineError> {
        let events = self.run_events(&command.payload.run_id)?;
        let query_call_ref = events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ExternalOutcomeQueryStarted {
                    query_call_ref,
                    call_ref,
                    ..
                } if event.causation_command_id.as_ref() == Some(&command.command_id)
                    && call_ref == &command.payload.call_ref =>
                {
                    Some(query_call_ref.clone())
                }
                _ => None,
            })
            .ok_or_else(|| {
                EngineError::ExternalOutcomeQueryAttemptIncomplete(command.payload.call_ref.clone())
            })?;
        for event in events.iter().rev() {
            match &event.event {
                DomainEvent::ExternalOutcomeQueryCompleted {
                    query_call_ref: completed,
                    ..
                } if completed == &query_call_ref => {
                    return self
                        .external_outcome(&command.payload.run_id, &command.payload.call_ref);
                }
                DomainEvent::ExternalOutcomeQueryFailed {
                    query_call_ref: failed,
                    tool_error_code,
                    error,
                    ..
                } if failed == &query_call_ref => {
                    return Err(EngineError::ExternalOutcomeQueryFailed {
                        call_ref: command.payload.call_ref.clone(),
                        stable_code: tool_error_code.clone(),
                        safe_summary: error.safe_summary.clone(),
                    });
                }
                DomainEvent::ExternalOutcomeQueryAborted {
                    query_call_ref: aborted,
                    ..
                } if aborted == &query_call_ref => {
                    return Err(EngineError::ExternalOutcomeQueryAttemptInterrupted(
                        command.payload.call_ref.clone(),
                    ));
                }
                _ => {}
            }
        }
        Err(EngineError::ExternalOutcomeQueryAttemptIncomplete(
            command.payload.call_ref.clone(),
        ))
    }

    fn validate_external_outcome_scope(
        &self,
        run_events: &[EventEnvelope],
        command_scope: &EventScope,
        run_id: &RunId,
    ) -> Result<(), EngineError> {
        if run_events.first().map(|event| &event.scope) != Some(command_scope) {
            return Err(EngineError::RunScopeMismatch(run_id.clone()));
        }
        Ok(())
    }

    fn validate_closed_unknown_run(
        &self,
        run_events: &[EventEnvelope],
        run_id: &RunId,
    ) -> Result<(), EngineError> {
        let terminations = run_events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::RunTerminated(termination) => Some(termination),
                _ => None,
            })
            .collect::<Vec<_>>();
        if terminations.len() != 1
            || !terminations[0]
                .external_side_effect_status
                .outcome_unknown()
        {
            return Err(EngineError::ExternalOutcomeRunNotUnknown(run_id.clone()));
        }
        Ok(())
    }

    fn validate_external_outcome_session(
        &self,
        run_events: &[EventEnvelope],
        session_id: &SessionId,
    ) -> Result<(), EngineError> {
        let input_payload_ref = run_events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::UserMessageRecorded { payload_ref, .. } => Some(payload_ref),
                _ => None,
            })
            .ok_or(EngineError::ExternalOutcomeRunInputMissing)?;
        let descriptor = self
            .ledger
            .payload_descriptor(input_payload_ref)?
            .ok_or(EngineError::ExternalOutcomeRunInputMissing)?;
        if &descriptor.owner_session_id != session_id {
            return Err(EngineError::ExternalOutcomeSessionMismatch);
        }
        Ok(())
    }

    fn start_external_outcome_diagnostic(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        call_ref: &CallRef,
        command_id: &CommandId,
    ) -> Result<DiagnosticId, EngineError> {
        let thread_id = match scope {
            EventScope::Thread(thread_id) => thread_id.clone(),
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::ExternalOutcomeRequiresThreadScope);
            }
        };
        self.diagnostics
            .start(NewOperationDiagnostic {
                context: DiagnosticContext {
                    trace_id: Some(TraceId::generate()),
                    thread_id: Some(thread_id),
                    run_id: Some(run_id.clone()),
                    turn_id: Some(turn_id.clone()),
                    call_ref: Some(call_ref.clone()),
                    command_id: Some(command_id.clone()),
                    ..DiagnosticContext::default()
                },
                parent_diagnostic_id: None,
                operation_kind: OperationKind::ExternalOutcomeReconciliation,
                stage: OperationStage::ResultValidation,
                resource_refs: vec![call_ref.to_string()],
                started_at: self.now(),
                attempt: 1,
                payload: None,
            })
            .map_err(EngineError::from)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_external_outcome_query_diagnostic(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        query_call_ref: &CallRef,
        original_call_ref: &CallRef,
        operation_ref: &ExternalOperationRef,
        command_id: &CommandId,
        attempt: u32,
    ) -> Result<DiagnosticId, EngineError> {
        let thread_id = match scope {
            EventScope::Thread(thread_id) => thread_id.clone(),
            EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                return Err(EngineError::ExternalOutcomeRequiresThreadScope);
            }
        };
        self.diagnostics
            .start(NewOperationDiagnostic {
                context: DiagnosticContext {
                    trace_id: Some(TraceId::generate()),
                    thread_id: Some(thread_id),
                    run_id: Some(run_id.clone()),
                    turn_id: Some(turn_id.clone()),
                    call_ref: Some(query_call_ref.clone()),
                    command_id: Some(command_id.clone()),
                    resource_refs: vec![original_call_ref.to_string(), operation_ref.to_string()],
                    ..DiagnosticContext::default()
                },
                parent_diagnostic_id: None,
                operation_kind: OperationKind::ExternalOutcomeQuery,
                stage: OperationStage::ExternalCall,
                resource_refs: vec![
                    query_call_ref.to_string(),
                    original_call_ref.to_string(),
                    operation_ref.to_string(),
                ],
                started_at: self.now(),
                attempt,
                payload: None,
            })
            .map_err(EngineError::from)
    }

    fn finish_external_outcome_query_success(
        &self,
        diagnostic_id: &DiagnosticId,
        receipt: &CommitReceipt,
        payload_ref: arcwise_contracts::PayloadRef,
        output_hash: Sha256Digest,
    ) -> Result<(), EngineError> {
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: self.now(),
                ledger_event_refs: receipt.event_ids.clone(),
                outcome: DiagnosticOutcome {
                    output_payload_ref: Some(payload_ref),
                    output_hash: Some(output_hash),
                    ..DiagnosticOutcome::default()
                },
                failure: None,
            },
        )?;
        Ok(())
    }

    fn finish_external_outcome_query_failure(
        &self,
        diagnostic_id: &DiagnosticId,
        receipt: &CommitReceipt,
        error_code: ErrorCode,
        safe_summary: &str,
        external_side_effect_status: ExternalSideEffectStatus,
    ) -> Result<(), EngineError> {
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: self.now(),
                ledger_event_refs: receipt.event_ids.clone(),
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code,
                    failure_class: FailureClass::Tool,
                    safe_summary: safe_summary.to_owned(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status,
                }),
            },
        )?;
        Ok(())
    }

    fn finish_external_outcome_diagnostic(
        &self,
        diagnostic_id: &DiagnosticId,
        receipt: &CommitReceipt,
    ) -> Result<(), EngineError> {
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: self.now(),
                ledger_event_refs: receipt.event_ids.clone(),
                outcome: DiagnosticOutcome::default(),
                failure: None,
            },
        )?;
        Ok(())
    }

    fn run_termination(&self, run_id: &RunId) -> Result<Option<RunTermination>, EngineError> {
        Ok(self
            .run_events(run_id)?
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::RunTerminated(termination) => Some(termination.clone()),
                _ => None,
            }))
    }

    fn run_snapshot_hash(&self, run_id: &RunId) -> Result<Sha256Digest, EngineError> {
        let events = self.run_events(run_id)?;
        let resolved = events.iter().find_map(|event| match &event.event {
            DomainEvent::RunSnapshotResolved {
                snapshot,
                snapshot_hash,
            } => Some((snapshot, snapshot_hash)),
            _ => None,
        });
        let started = events.iter().find_map(|event| match &event.event {
            DomainEvent::RunStarted { snapshot_hash } => Some(snapshot_hash),
            _ => None,
        });
        let (snapshot, resolved_hash) =
            resolved.ok_or_else(|| EngineError::RunSnapshotMissing(run_id.clone()))?;
        let started_hash =
            started.ok_or_else(|| EngineError::RunSnapshotMissing(run_id.clone()))?;
        let computed_hash = snapshot.digest().map_err(EngineError::serialization)?;
        if &computed_hash != resolved_hash || resolved_hash != started_hash {
            return Err(EngineError::RunSnapshotHashMismatch(run_id.clone()));
        }
        Ok(computed_hash)
    }

    fn run_retry_policy(&self, run_id: &RunId) -> Result<ResolvedRetryPolicy, EngineError> {
        let events = self.run_events(run_id)?;
        let policy = events.iter().find_map(|event| match &event.event {
            DomainEvent::RunSnapshotResolved { snapshot, .. } => {
                Some(snapshot.retry_policy.clone())
            }
            _ => None,
        });
        let policy = policy.ok_or_else(|| EngineError::RunSnapshotMissing(run_id.clone()))?;
        policy
            .validate()
            .map_err(|error| EngineError::RetryPolicyInvalid(error.to_string()))?;
        Ok(policy)
    }

    fn run_budgets(&self, run_id: &RunId) -> Result<ResolvedRunBudgets, EngineError> {
        let events = self.run_events(run_id)?;
        let budgets = events.iter().find_map(|event| match &event.event {
            DomainEvent::RunSnapshotResolved { snapshot, .. } => Some(snapshot.budgets.clone()),
            _ => None,
        });
        let budgets = budgets.ok_or_else(|| EngineError::RunSnapshotMissing(run_id.clone()))?;
        budgets
            .validate()
            .map_err(|error| EngineError::RunBudgetInvalid(error.to_string()))?;
        Ok(budgets)
    }

    #[allow(clippy::too_many_arguments)]
    fn model_retry_decision(
        &self,
        run_id: &RunId,
        retry_policy: &ResolvedRetryPolicy,
        budgets: &ResolvedRunBudgets,
        failure: &ModelFailure,
        failure_code: ErrorCode,
        has_adopted_output: bool,
        completed_attempt: u32,
    ) -> Result<ModelRetryDecision, EngineError> {
        if failure_code != ErrorCode::ModelProviderFailure
            || !failure.retryable
            || has_adopted_output
            || !retry_policy.allows_model_retry(&failure.stable_code, completed_attempt)
        {
            return Ok(ModelRetryDecision::Finish);
        }
        let backoff_millis = retry_policy
            .model_backoff_after(completed_attempt)
            .ok_or(EngineError::ModelRetryStateInvalid)?;
        let prior_usage = match self.run_model_usage(run_id) {
            Ok(usage) => usage,
            Err(EngineError::ModelUsageOverflow) => {
                return Ok(ModelRetryDecision::BudgetExhausted { backoff_millis });
            }
            Err(error) => return Err(error),
        };
        let Some(used) = prior_usage.checked_add(&failure.usage) else {
            return Ok(ModelRetryDecision::BudgetExhausted { backoff_millis });
        };
        let Some(reserved) = used.checked_add(&budgets.model_retry_reservation) else {
            return Ok(ModelRetryDecision::BudgetExhausted { backoff_millis });
        };
        let token_budget_unavailable = budgets.max_model_tokens.is_some_and(|limit| {
            reserved
                .total_tokens()
                .is_none_or(|reserved_tokens| reserved_tokens > limit)
        });
        let cost_budget_unavailable = budgets.max_model_cost_microunits.is_some_and(|limit| {
            reserved
                .cost_microunits
                .is_none_or(|reserved_cost| reserved_cost > limit)
        });
        if token_budget_unavailable || cost_budget_unavailable {
            return Ok(ModelRetryDecision::BudgetExhausted { backoff_millis });
        }
        if let Some(max_elapsed_millis) = budgets.max_elapsed_millis {
            let started_at = self
                .run_events(run_id)?
                .iter()
                .find_map(|event| match event.event {
                    DomainEvent::RunStarted { .. } => Some(event.occurred_at),
                    _ => None,
                })
                .ok_or_else(|| EngineError::RunSnapshotMissing(run_id.clone()))?;
            let now = self.logical_clock.load(Ordering::SeqCst);
            let elapsed = now
                .checked_sub(started_at.as_unix_millis())
                .and_then(|value| u64::try_from(value).ok())
                .ok_or(EngineError::ModelRetryStateInvalid)?;
            let projected = elapsed
                .checked_add(backoff_millis)
                .ok_or(EngineError::ModelRetryStateInvalid)?;
            if projected >= max_elapsed_millis {
                return Ok(ModelRetryDecision::DeadlineExhausted { backoff_millis });
            }
        }
        Ok(ModelRetryDecision::Retry { backoff_millis })
    }

    fn run_model_usage(&self, run_id: &RunId) -> Result<ModelUsage, EngineError> {
        self.run_events(run_id)?
            .iter()
            .try_fold(ModelUsage::known_zero(), |total, event| {
                match &event.event {
                    DomainEvent::ModelAttemptCompleted { usage, .. }
                    | DomainEvent::ModelAttemptFailed { usage, .. }
                    | DomainEvent::ModelAttemptAborted { usage, .. } => total
                        .checked_add(usage)
                        .ok_or(EngineError::ModelUsageOverflow),
                    _ => Ok(total),
                }
            })
    }

    fn verified_recovery_checkpoint(
        &self,
        events: &[EventEnvelope],
        session_id: &SessionId,
        predecessor_run_id: &RunId,
        root_node: &LineageNode,
    ) -> Result<Option<VerifiedRecoveryCheckpoint>, EngineError> {
        let Some((
            call_ref,
            message_id,
            checkpoint_ref,
            provider_request_id,
            cumulative_content_hash,
            content_code_point_length,
            delta_count,
            lineage_node_id,
        )) = events.iter().rev().find_map(|event| match &event.event {
            DomainEvent::ModelRecoveryCheckpointVerified {
                call_ref,
                message_id,
                checkpoint_ref,
                provider_request_id,
                cumulative_content_hash,
                content_code_point_length,
                delta_count,
                lineage_node_id,
                ..
            } => Some((
                call_ref,
                message_id,
                checkpoint_ref,
                provider_request_id,
                cumulative_content_hash,
                *content_code_point_length,
                *delta_count,
                lineage_node_id,
            )),
            _ => None,
        })
        else {
            return Ok(None);
        };
        if provider_request_id.is_empty() || content_code_point_length == 0 || delta_count == 0 {
            return Err(EngineError::ContinuationCheckpointInvalid(
                predecessor_run_id.clone(),
            ));
        }
        let started = events.iter().find_map(|event| match &event.event {
            DomainEvent::MessageStarted {
                message_id: started_message_id,
                model_call_ref,
                stream_generation,
                ..
            } if started_message_id == message_id && model_call_ref == call_ref => {
                Some(*stream_generation)
            }
            _ => None,
        });
        let Some(stream_generation) = started else {
            return Err(EngineError::ContinuationCheckpointInvalid(
                predecessor_run_id.clone(),
            ));
        };
        let aborted = events.iter().find_map(|event| match &event.event {
            DomainEvent::MessageAborted {
                message_id: aborted_message_id,
                stream_generation: aborted_generation,
                delta_count: aborted_delta_count,
                ..
            } if aborted_message_id == message_id && *aborted_generation == stream_generation => {
                Some(*aborted_delta_count)
            }
            _ => None,
        });
        if aborted.is_none_or(|aborted_delta_count| aborted_delta_count < delta_count)
            || !events.iter().any(|event| {
                matches!(
                    &event.event,
                    DomainEvent::ModelCallAborted {
                        call_ref: aborted_call_ref,
                        provider_request_id: aborted_provider_request_id,
                        ..
                    } if aborted_call_ref == call_ref
                        && aborted_provider_request_id
                            .as_ref()
                            .is_none_or(|value| value == provider_request_id)
                )
            })
        {
            return Err(EngineError::ContinuationCheckpointInvalid(
                predecessor_run_id.clone(),
            ));
        }

        let mut content = String::new();
        let mut expected_delta_index = 0_u64;
        let mut previous_delta_hash = None;
        let mut found = false;
        for event in events {
            let DomainEvent::MessageDelta {
                message_id: delta_message_id,
                stream_generation: delta_generation,
                delta_index,
                payload_ref,
                delta_content_hash,
                cumulative_content_hash: delta_cumulative_hash,
                code_point_start,
                code_point_end,
                previous_delta_hash: recorded_previous_hash,
                checkpoint_ref: delta_checkpoint_ref,
            } = &event.event
            else {
                continue;
            };
            if delta_message_id != message_id || *delta_generation != stream_generation {
                continue;
            }
            if *delta_index != expected_delta_index
                || recorded_previous_hash != &previous_delta_hash
                || *code_point_start != content.chars().count() as u64
            {
                return Err(EngineError::ContinuationCheckpointInvalid(
                    predecessor_run_id.clone(),
                ));
            }
            let delta_bytes =
                self.payloads
                    .open(payload_ref, session_id, PayloadPurpose::Message)?;
            let delta_text = String::from_utf8(delta_bytes).map_err(|_| {
                EngineError::ContinuationCheckpointInvalidUtf8(predecessor_run_id.clone())
            })?;
            if Sha256Digest::hash_bytes(delta_text.as_bytes()) != *delta_content_hash {
                return Err(EngineError::ContinuationCheckpointHashMismatch(
                    predecessor_run_id.clone(),
                ));
            }
            content.push_str(&delta_text);
            if *code_point_end != content.chars().count() as u64
                || Sha256Digest::hash_bytes(content.as_bytes()) != *delta_cumulative_hash
            {
                return Err(EngineError::ContinuationCheckpointHashMismatch(
                    predecessor_run_id.clone(),
                ));
            }
            expected_delta_index += 1;
            previous_delta_hash = Some(delta_content_hash.clone());
            if delta_checkpoint_ref == checkpoint_ref {
                found = true;
                break;
            }
        }
        if !found
            || expected_delta_index != delta_count
            || Sha256Digest::hash_bytes(content.as_bytes()) != *cumulative_content_hash
            || content.chars().count() as u64 != content_code_point_length
        {
            return Err(EngineError::ContinuationCheckpointHashMismatch(
                predecessor_run_id.clone(),
            ));
        }

        let checkpoint_subject =
            TraceRef::parse(checkpoint_ref.as_str()).map_err(EngineError::identifier)?;
        let lineage_nodes = events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::LineageNodeCreated(node) if &node.node_id == lineage_node_id => {
                    Some(node.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if lineage_nodes.len() != 1 {
            return Err(EngineError::ContinuationCheckpointLineageMissing(
                predecessor_run_id.clone(),
            ));
        }
        let lineage_node = lineage_nodes[0].clone();
        if lineage_node.kind != LineageNodeKind::ModelGeneration
            || lineage_node.subject_ref != checkpoint_subject
            || lineage_node.content_hash != *cumulative_content_hash
            || lineage_node.content_code_point_length != Some(content_code_point_length)
        {
            return Err(EngineError::ContinuationCheckpointLineageMissing(
                predecessor_run_id.clone(),
            ));
        }
        let lineage_edges = events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::DerivationEdgeCreated(edge)
                    if edge.child_node_id == lineage_node.node_id =>
                {
                    Some(edge.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if lineage_edges.len() != 1
            || lineage_edges[0].parent_node_id != root_node.node_id
            || lineage_edges[0].relation != DerivationRelation::DerivedFrom
            || lineage_edges[0].mappings.len() != 1
            || !matches!(
                lineage_edges[0].mappings[0].child_selector,
                LineageSelector::Whole
            )
            || !matches!(
                lineage_edges[0].mappings[0].parent_selector,
                LineageSelector::Whole
            )
        {
            return Err(EngineError::ContinuationCheckpointLineageMissing(
                predecessor_run_id.clone(),
            ));
        }
        Ok(Some(VerifiedRecoveryCheckpoint {
            checkpoint_ref: checkpoint_ref.clone(),
            content,
            content_hash: cumulative_content_hash.clone(),
            lineage_node,
            lineage_edge: lineage_edges[0].clone(),
        }))
    }

    fn active_call_refs(events: &[EventEnvelope]) -> Vec<CallRef> {
        Self::active_calls(events).into_keys().collect()
    }

    fn active_calls(events: &[EventEnvelope]) -> BTreeMap<CallRef, ActiveCallKind> {
        let mut active = BTreeMap::new();
        for event in events {
            match &event.event {
                DomainEvent::ModelCallStarted { call_ref, .. } => {
                    active.insert(call_ref.clone(), ActiveCallKind::Model);
                }
                DomainEvent::ToolCallStarted { call_ref, .. } => {
                    active.insert(call_ref.clone(), ActiveCallKind::Tool);
                }
                DomainEvent::ModelCallCompleted { call_ref, .. }
                | DomainEvent::ModelCallFailed { call_ref, .. }
                | DomainEvent::ModelCallAborted { call_ref, .. }
                | DomainEvent::ToolCallCompleted { call_ref, .. }
                | DomainEvent::ToolCallFailed { call_ref, .. }
                | DomainEvent::ToolCallAborted { call_ref, .. } => {
                    active.remove(call_ref);
                }
                _ => {}
            }
        }
        active
    }

    #[allow(clippy::type_complexity)]
    fn active_tool_attempts(
        events: &[EventEnvelope],
    ) -> Result<
        BTreeMap<
            CallRef,
            (
                ToolAttemptId,
                u32,
                ToolEffectClass,
                Option<ExternalOperationRef>,
                Sha256Digest,
            ),
        >,
        EngineError,
    > {
        let mut active = BTreeMap::new();
        for event in events {
            match &event.event {
                DomainEvent::ToolAttemptStarted {
                    call_ref,
                    attempt_id,
                    attempt,
                    effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    ..
                } => {
                    if *attempt == 0
                        || active
                            .insert(
                                call_ref.clone(),
                                (
                                    attempt_id.clone(),
                                    *attempt,
                                    *effect_class,
                                    operation_ref.clone(),
                                    idempotency_key_hash.clone(),
                                ),
                            )
                            .is_some()
                    {
                        return Err(EngineError::RecoveryToolAttemptStateInvalid);
                    }
                }
                DomainEvent::ToolAttemptCompleted {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                }
                | DomainEvent::ToolAttemptFailed {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                }
                | DomainEvent::ToolAttemptAborted {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                } => {
                    let matches_active =
                        active
                            .get(call_ref)
                            .is_some_and(|(active_id, active_attempt, ..)| {
                                active_id == attempt_id && active_attempt == attempt
                            });
                    if !matches_active {
                        return Err(EngineError::RecoveryToolAttemptStateInvalid);
                    }
                    active.remove(call_ref);
                }
                _ => {}
            }
        }
        Ok(active)
    }

    fn active_model_attempts(
        events: &[EventEnvelope],
    ) -> Result<BTreeMap<CallRef, (ModelAttemptId, u32)>, EngineError> {
        let mut active = BTreeMap::new();
        for event in events {
            match &event.event {
                DomainEvent::ModelAttemptStarted {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                } => {
                    if *attempt == 0
                        || active
                            .insert(call_ref.clone(), (attempt_id.clone(), *attempt))
                            .is_some()
                    {
                        return Err(EngineError::RecoveryModelAttemptStateInvalid);
                    }
                }
                DomainEvent::ModelAttemptCompleted {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                }
                | DomainEvent::ModelAttemptFailed {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                }
                | DomainEvent::ModelAttemptAborted {
                    call_ref,
                    attempt_id,
                    attempt,
                    ..
                } => {
                    if active.get(call_ref) != Some(&(attempt_id.clone(), *attempt)) {
                        return Err(EngineError::RecoveryModelAttemptStateInvalid);
                    }
                    active.remove(call_ref);
                }
                _ => {}
            }
        }
        Ok(active)
    }

    fn active_streamed_message(
        events: &[EventEnvelope],
    ) -> Result<Option<StreamedMessageState>, EngineError> {
        let mut active: Option<StreamedMessageState> = None;
        for event in events {
            match &event.event {
                DomainEvent::MessageStarted {
                    message_id,
                    stream_generation,
                    ..
                } => {
                    if active.is_some() {
                        return Err(EngineError::RecoveryMessageStateInvalid);
                    }
                    active = Some(StreamedMessageState {
                        message_id: message_id.clone(),
                        stream_generation: *stream_generation,
                        delta_count: 0,
                        last_delta_hash: None,
                        last_checkpoint_ref: None,
                    });
                }
                DomainEvent::MessageDelta {
                    message_id,
                    stream_generation,
                    delta_index,
                    delta_content_hash,
                    checkpoint_ref,
                    ..
                } => {
                    let message = active
                        .as_mut()
                        .ok_or(EngineError::RecoveryMessageStateInvalid)?;
                    if &message.message_id != message_id
                        || message.stream_generation != *stream_generation
                        || message.delta_count != *delta_index
                    {
                        return Err(EngineError::RecoveryMessageStateInvalid);
                    }
                    message.delta_count += 1;
                    message.last_delta_hash = Some(delta_content_hash.clone());
                    message.last_checkpoint_ref = Some(checkpoint_ref.clone());
                }
                DomainEvent::MessageEnded { message_id, .. }
                | DomainEvent::MessageAborted { message_id, .. } => {
                    if active.as_ref().map(|message| &message.message_id) != Some(message_id) {
                        return Err(EngineError::RecoveryMessageStateInvalid);
                    }
                    active = None;
                }
                _ => {}
            }
        }
        Ok(active)
    }

    fn stop_request(&self, run_id: &RunId) -> Result<Option<StopRequestState>, EngineError> {
        let events = self.run_events(run_id)?;
        Ok(events.iter().find_map(|event| match &event.event {
            DomainEvent::RunStopRequested {
                requested_at,
                affected_call_refs,
                external_side_effect_status,
                ..
            } => Some(StopRequestState {
                requested_at: *requested_at,
                affected_call_refs: affected_call_refs.clone(),
                external_side_effect_status: external_side_effect_status.clone(),
            }),
            _ => None,
        }))
    }

    fn run_external_effect_status(&self, events: &[EventEnvelope]) -> ExternalSideEffectStatus {
        struct OpenToolEffect {
            effect_class: ToolEffectClass,
            operation_ref: Option<ExternalOperationRef>,
            idempotency_key_hash: Sha256Digest,
            attempt_active: bool,
            last_attempt_status: Option<ExternalSideEffectStatus>,
        }

        let mut open_calls = BTreeMap::<CallRef, OpenToolEffect>::new();
        let mut terminal_statuses = Vec::new();
        for event in events {
            match &event.event {
                DomainEvent::ToolCallStarted {
                    call_ref,
                    effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    ..
                } => {
                    open_calls.insert(
                        call_ref.clone(),
                        OpenToolEffect {
                            effect_class: *effect_class,
                            operation_ref: operation_ref.clone(),
                            idempotency_key_hash: idempotency_key_hash.clone(),
                            attempt_active: false,
                            last_attempt_status: None,
                        },
                    );
                }
                DomainEvent::ToolAttemptStarted {
                    call_ref,
                    effect_class,
                    operation_ref,
                    idempotency_key_hash,
                    ..
                } => {
                    if let Some(open) = open_calls.get_mut(call_ref) {
                        open.effect_class = *effect_class;
                        open.operation_ref = operation_ref.clone();
                        open.idempotency_key_hash = idempotency_key_hash.clone();
                        open.attempt_active = true;
                        open.last_attempt_status = None;
                    }
                }
                DomainEvent::ToolAttemptCompleted {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolAttemptFailed {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolAttemptAborted {
                    call_ref,
                    side_effect_status,
                    ..
                } => {
                    if let Some(open) = open_calls.get_mut(call_ref) {
                        open.attempt_active = false;
                        open.last_attempt_status = Some(side_effect_status.clone());
                    }
                }
                DomainEvent::ToolCallCompleted {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolCallFailed {
                    call_ref,
                    side_effect_status,
                    ..
                }
                | DomainEvent::ToolCallAborted {
                    call_ref,
                    side_effect_status,
                    ..
                } => {
                    open_calls.remove(call_ref);
                    terminal_statuses.push(side_effect_status.clone());
                }
                _ => {}
            }
        }
        for open in open_calls.into_values() {
            let status = if open.attempt_active {
                match open.effect_class {
                    ToolEffectClass::ReadOnly => {
                        self.side_effect_status(ExternalEffectState::NotApplicable, None)
                    }
                    ToolEffectClass::LocalMutation
                    | ToolEffectClass::IdempotentExternalMutation
                    | ToolEffectClass::NonIdempotentExternalMutation => self
                        .side_effect_status_with_operation(
                            ExternalEffectState::OutcomeUnknown,
                            Some(open.idempotency_key_hash),
                            open.operation_ref,
                        ),
                }
            } else if let Some(status) = open.last_attempt_status {
                status
            } else {
                match open.effect_class {
                    ToolEffectClass::ReadOnly => {
                        self.side_effect_status(ExternalEffectState::NotApplicable, None)
                    }
                    ToolEffectClass::LocalMutation
                    | ToolEffectClass::IdempotentExternalMutation
                    | ToolEffectClass::NonIdempotentExternalMutation => self
                        .side_effect_status_with_operation(
                            ExternalEffectState::NotDispatched,
                            Some(open.idempotency_key_hash),
                            open.operation_ref,
                        ),
                }
            };
            terminal_statuses.push(status);
        }
        if terminal_statuses.is_empty() {
            ExternalSideEffectStatus::none(self.now())
        } else {
            self.aggregate_side_effect_status(&terminal_statuses)
        }
    }

    fn worker_command(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        result_code: &str,
    ) -> CommandEnvelope<WorkerResultCommand> {
        CommandEnvelope {
            request_id: RequestId::generate(),
            command_id: CommandId::generate(),
            idempotency_key: IdempotencyKey::generate(),
            client_instance_id: ClientInstanceId::generate(),
            scope: scope.clone(),
            expected_scope_sequence: None,
            session_control_lease: None,
            payload: WorkerResultCommand {
                run_id: run_id.clone(),
                result_code: result_code.to_owned(),
            },
        }
    }

    fn proposal(
        &self,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        event: DomainEvent,
    ) -> EventProposal {
        self.proposal_with_id(
            EventId::generate(),
            scope,
            run_id,
            turn_id,
            Vec::new(),
            event,
        )
    }

    fn proposal_with_id(
        &self,
        event_id: EventId,
        scope: &EventScope,
        run_id: &RunId,
        turn_id: &TurnId,
        payload_refs: Vec<arcwise_contracts::PayloadRef>,
        event: DomainEvent,
    ) -> EventProposal {
        EventProposal {
            event_id,
            scope: scope.clone(),
            run_id: Some(run_id.clone()),
            turn_id: Some(turn_id.clone()),
            payload_refs,
            event,
            occurred_at: self.now(),
        }
    }

    fn run_id_from_receipt(&self, receipt: &CommitReceipt) -> Result<RunId, EngineError> {
        let events = self.ledger.replay(None, 10_000)?;
        events
            .iter()
            .find(|event| receipt.event_ids.contains(&event.event_id))
            .and_then(|event| event.run_id.clone())
            .ok_or(EngineError::CommittedRunMissing)
    }

    fn load_outcome(
        &self,
        run_id: &RunId,
        session_id: &SessionId,
    ) -> Result<RunOutcome, EngineError> {
        let events = self.ledger.replay(None, 10_000)?;
        let run_events: Vec<_> = events
            .iter()
            .filter(|event| event.run_id.as_ref() == Some(run_id))
            .collect();
        let terminations: Vec<_> = run_events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::RunTerminated(termination) => Some(termination.clone()),
                _ => None,
            })
            .collect();
        if terminations.is_empty()
            && let Some(interaction) = crate::build_projection(&events)?
                .interactions
                .into_iter()
                .find(|view| {
                    view.interaction.run_id == *run_id
                        && matches!(view.state, InteractionState::Pending)
                })
        {
            return Err(EngineError::InteractionPending {
                run_id: run_id.clone(),
                interaction_id: interaction.interaction.interaction_id,
            });
        }
        if terminations.len() != 1 {
            return Err(EngineError::RunNotClosed {
                run_id: run_id.clone(),
                termination_count: terminations.len(),
            });
        }
        let termination = terminations[0].clone();
        let turn_id = run_events
            .iter()
            .find_map(|event| event.turn_id.clone())
            .ok_or(EngineError::CommittedRunMissing)?;
        let artifact_ref = run_events.iter().find_map(|event| match &event.event {
            DomainEvent::ArtifactPublished { artifact_ref, .. } => Some(artifact_ref.clone()),
            _ => None,
        });
        let artifact_payload_ref = artifact_ref.as_ref().and_then(|published_ref| {
            run_events.iter().find_map(|event| match &event.event {
                DomainEvent::ArtifactSealed {
                    artifact_ref,
                    payload_ref,
                    ..
                } if artifact_ref == published_ref => payload_ref.clone(),
                _ => None,
            })
        });
        let final_payload = artifact_payload_ref
            .map(|payload_ref| (payload_ref, PayloadPurpose::Artifact))
            .or_else(|| {
                run_events.iter().find_map(|event| match &event.event {
                    DomainEvent::MessageEnded { payload_ref, .. } => {
                        Some((payload_ref.clone(), PayloadPurpose::Message))
                    }
                    _ => None,
                })
            });
        let published_text = final_payload
            .map(|(payload_ref, purpose)| {
                let bytes = self.payloads.open(&payload_ref, session_id, purpose)?;
                String::from_utf8(bytes).map_err(|_| EngineError::PublishedTextInvalidUtf8)
            })
            .transpose()?;
        let mut tool_names = BTreeMap::new();
        let mut tool_results = Vec::new();
        for event in &run_events {
            match &event.event {
                DomainEvent::ToolCallStarted {
                    call_ref,
                    tool_name,
                    ..
                } => {
                    tool_names.insert(call_ref.clone(), tool_name.clone());
                }
                DomainEvent::ToolCallCompleted {
                    call_ref,
                    payload_ref,
                    ..
                } => {
                    let tool_name = tool_names
                        .get(call_ref)
                        .cloned()
                        .ok_or_else(|| EngineError::ToolResultMissingStart(call_ref.clone()))?;
                    let bytes =
                        self.payloads
                            .open(payload_ref, session_id, PayloadPurpose::ToolResult)?;
                    let content = String::from_utf8(bytes)
                        .map_err(|_| EngineError::ToolResultInvalidUtf8(call_ref.clone()))?;
                    tool_results.push(RunToolResult {
                        call_ref: call_ref.clone(),
                        tool_name,
                        content,
                    });
                }
                _ => {}
            }
        }
        let all_event_refs: Vec<_> = events.iter().collect();
        let origin_blocks = match &artifact_ref {
            Some(artifact_ref) => Self::origin_blocks(&all_event_refs, artifact_ref)?,
            None => Vec::new(),
        };
        let error = run_events.iter().find_map(|event| match &event.event {
            DomainEvent::ModelCallFailed { error, .. }
            | DomainEvent::ToolCallFailed { error, .. }
            | DomainEvent::ProvenanceRejected { error } => Some(error.clone()),
            DomainEvent::ModelCallAborted {
                error: Some(error), ..
            } => Some(error.clone()),
            _ => None,
        });
        Ok(RunOutcome {
            run_id: run_id.clone(),
            turn_id,
            artifact_ref,
            published_text,
            tool_results,
            origin_blocks,
            termination,
            termination_count: terminations.len(),
            error,
        })
    }

    fn origin_blocks(
        events: &[&EventEnvelope],
        artifact_ref: &ArtifactRef,
    ) -> Result<Vec<RunOriginBlock>, EngineError> {
        let nodes: BTreeMap<_, _> = events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::LineageNodeCreated(node) => Some((node.node_id.clone(), node)),
                _ => None,
            })
            .collect();
        let edges: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.event {
                DomainEvent::DerivationEdgeCreated(edge) => Some(edge),
                _ => None,
            })
            .collect();
        let deliverable_node_id = events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ArtifactSealed {
                    artifact_ref: sealed_ref,
                    lineage_node_id,
                    ..
                } if sealed_ref == artifact_ref => Some(lineage_node_id),
                _ => None,
            })
            .ok_or_else(|| EngineError::PublishedArtifactMissingLineage(artifact_ref.clone()))?;
        let deliverable_edges: Vec<_> = edges
            .iter()
            .filter(|edge| &edge.child_node_id == deliverable_node_id)
            .copied()
            .collect();
        if deliverable_edges.is_empty() {
            return Err(EngineError::PublishedArtifactMissingLineage(
                artifact_ref.clone(),
            ));
        }

        let mut blocks = Vec::new();
        for deliverable_edge in deliverable_edges {
            let exact_bridge = deliverable_edge.mappings.iter().all(|mapping| {
                matches!(mapping.child_selector, LineageSelector::Whole)
                    && matches!(mapping.parent_selector, LineageSelector::Whole)
            });
            for origin_edge in edges
                .iter()
                .filter(|edge| edge.child_node_id == deliverable_edge.parent_node_id)
            {
                let origin = nodes.get(&origin_edge.parent_node_id).ok_or_else(|| {
                    EngineError::PublishedArtifactMissingLineage(artifact_ref.clone())
                })?;
                for mapping in &origin_edge.mappings {
                    let output_selector = if exact_bridge {
                        mapping.child_selector.clone()
                    } else {
                        LineageSelector::Whole
                    };
                    let block = RunOriginBlock {
                        node_id: origin.node_id.clone(),
                        kind: origin.kind.clone(),
                        output_selector,
                    };
                    if !blocks.contains(&block) {
                        blocks.push(block);
                    }
                }
            }
        }
        if blocks.is_empty() {
            return Err(EngineError::PublishedArtifactMissingLineage(
                artifact_ref.clone(),
            ));
        }
        Ok(blocks)
    }

    fn finish_attempt_without_ledger(
        &self,
        diagnostic_id: &DiagnosticId,
        error_code: ErrorCode,
        failure_class: FailureClass,
        safe_summary: &str,
    ) -> Result<(), EngineError> {
        let ended_at = self.now();
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at,
                ledger_event_refs: Vec::new(),
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code,
                    failure_class,
                    safe_summary: safe_summary.to_owned(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: ExternalSideEffectStatus::none(ended_at),
                }),
            },
        )?;
        Ok(())
    }

    fn finish_model_attempt_diagnostic_from_ledger(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
        call_ref: &CallRef,
        attempt_id: &ModelAttemptId,
    ) -> Result<(), EngineError> {
        if self.diagnostic_is_terminal(diagnostic_id)? {
            return Ok(());
        }
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        let terminal = self
            .run_events(run_id)?
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ModelAttemptCompleted {
                    call_ref: event_call_ref,
                    attempt_id: event_attempt_id,
                    provider_request_id,
                    usage,
                    ..
                } if event_call_ref == call_ref && event_attempt_id == attempt_id => {
                    Some(TerminalDiagnostic {
                        status: DiagnosticStatus::Succeeded,
                        ended_at: event.occurred_at.max(started_at),
                        ledger_event_refs: vec![event.event_id.clone()],
                        outcome: DiagnosticOutcome {
                            provider_request_id: Some(provider_request_id.clone()),
                            usage: Some(*usage),
                            ..DiagnosticOutcome::default()
                        },
                        failure: None,
                    })
                }
                DomainEvent::ModelAttemptFailed {
                    call_ref: event_call_ref,
                    attempt_id: event_attempt_id,
                    provider_request_id,
                    error,
                    usage,
                    ..
                } if event_call_ref == call_ref && event_attempt_id == attempt_id => {
                    Some(TerminalDiagnostic {
                        status: DiagnosticStatus::Failed,
                        ended_at: event.occurred_at.max(started_at),
                        ledger_event_refs: vec![event.event_id.clone()],
                        outcome: DiagnosticOutcome {
                            provider_request_id: provider_request_id.clone(),
                            usage: Some(*usage),
                            ..DiagnosticOutcome::default()
                        },
                        failure: Some(DiagnosticFailure {
                            error_code: error.code.clone(),
                            failure_class: FailureClass::Model,
                            safe_summary: error.safe_summary.clone(),
                            cause_diagnostic_id: None,
                            provider_error_ref: None,
                            external_side_effect_status: ExternalSideEffectStatus::none(
                                event.occurred_at,
                            ),
                        }),
                    })
                }
                DomainEvent::ModelAttemptAborted {
                    call_ref: event_call_ref,
                    attempt_id: event_attempt_id,
                    provider_request_id,
                    reason_code,
                    usage,
                    ..
                } if event_call_ref == call_ref && event_attempt_id == attempt_id => {
                    Some(TerminalDiagnostic {
                        status: if reason_code == "RUNTIME_RESTART" {
                            DiagnosticStatus::Abandoned
                        } else {
                            DiagnosticStatus::Cancelled
                        },
                        ended_at: event.occurred_at.max(started_at),
                        ledger_event_refs: vec![event.event_id.clone()],
                        outcome: DiagnosticOutcome {
                            provider_request_id: provider_request_id.clone(),
                            usage: Some(*usage),
                            ..DiagnosticOutcome::default()
                        },
                        failure: None,
                    })
                }
                _ => None,
            })
            .ok_or_else(|| EngineError::DiagnosticAttemptTerminalMissing {
                call_ref: call_ref.clone(),
                attempt_id: attempt_id.clone(),
            })?;
        self.diagnostics.finish(diagnostic_id, terminal)?;
        Ok(())
    }

    fn finish_tool_diagnostic_from_ledger(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
        call_ref: &CallRef,
    ) -> Result<(), EngineError> {
        if self.diagnostic_is_terminal(diagnostic_id)? {
            return Ok(());
        }
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        let events = self.run_events(run_id)?;
        let terminal = events.iter().find_map(|event| match &event.event {
            DomainEvent::ToolCallCompleted {
                call_ref: event_call_ref,
                payload_ref,
                output_hash,
                ..
            } if event_call_ref == call_ref => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome {
                    output_payload_ref: Some(payload_ref.clone()),
                    output_hash: Some(output_hash.clone()),
                    ..DiagnosticOutcome::default()
                },
                failure: None,
            }),
            DomainEvent::ToolCallFailed {
                call_ref: event_call_ref,
                error,
                side_effect_status,
                ..
            } if event_call_ref == call_ref => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: error.code.clone(),
                    failure_class: FailureClass::Tool,
                    safe_summary: error.safe_summary.clone(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: side_effect_status.clone(),
                }),
            }),
            DomainEvent::ToolCallAborted {
                call_ref: event_call_ref,
                tool_error_code,
                side_effect_status,
            } if event_call_ref == call_ref => {
                let abandoned = tool_error_code.starts_with("RUNTIME_RESTART");
                Some(TerminalDiagnostic {
                    status: if abandoned {
                        DiagnosticStatus::Abandoned
                    } else {
                        DiagnosticStatus::Cancelled
                    },
                    ended_at: event.occurred_at.max(started_at),
                    ledger_event_refs: vec![event.event_id.clone()],
                    outcome: DiagnosticOutcome::default(),
                    failure: abandoned.then(|| DiagnosticFailure {
                        error_code: ErrorCode::RuntimeRestartInterrupted,
                        failure_class: FailureClass::Runtime,
                        safe_summary: "runtime restart interrupted the Tool attempt".to_owned(),
                        cause_diagnostic_id: None,
                        provider_error_ref: None,
                        external_side_effect_status: side_effect_status.clone(),
                    }),
                })
            }
            _ => None,
        });
        let terminal = terminal.ok_or_else(|| EngineError::DiagnosticTerminalMissing {
            call_ref: call_ref.clone(),
        })?;
        self.diagnostics.finish(diagnostic_id, terminal)?;
        Ok(())
    }

    fn finish_tool_validation_from_ledger(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
        call_ref: &CallRef,
    ) -> Result<(), EngineError> {
        if self.diagnostic_is_terminal(diagnostic_id)? {
            return Ok(());
        }
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        let events = self.run_events(run_id)?;
        let terminal = events.iter().find_map(|event| match &event.event {
            DomainEvent::ToolCallStarted {
                call_ref: event_call_ref,
                ..
            } if event_call_ref == call_ref => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: None,
            }),
            DomainEvent::ToolCallFailed {
                call_ref: event_call_ref,
                error,
                side_effect_status,
                ..
            } if event_call_ref == call_ref => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: error.code.clone(),
                    failure_class: FailureClass::Tool,
                    safe_summary: error.safe_summary.clone(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: side_effect_status.clone(),
                }),
            }),
            _ => None,
        });
        let terminal = terminal.ok_or_else(|| EngineError::DiagnosticTerminalMissing {
            call_ref: call_ref.clone(),
        })?;
        self.diagnostics.finish(diagnostic_id, terminal)?;
        Ok(())
    }

    fn finish_provenance_diagnostic_from_ledger(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
    ) -> Result<(), EngineError> {
        if self.diagnostic_is_terminal(diagnostic_id)? {
            return Ok(());
        }
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        let events = self.run_events(run_id)?;
        let terminal = events.iter().find_map(|event| match &event.event {
            DomainEvent::ProvenanceRejected { error } => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Failed,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: error.code.clone(),
                    failure_class: FailureClass::Provenance,
                    safe_summary: error.safe_summary.clone(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: ExternalSideEffectStatus::none(event.occurred_at),
                }),
            }),
            DomainEvent::ArtifactPublished { .. } => Some(TerminalDiagnostic {
                status: DiagnosticStatus::Succeeded,
                ended_at: event.occurred_at.max(started_at),
                ledger_event_refs: vec![event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: None,
            }),
            _ => None,
        });
        let terminal = terminal.ok_or(EngineError::ProvenanceDiagnosticTerminalMissing)?;
        self.diagnostics.finish(diagnostic_id, terminal)?;
        Ok(())
    }

    fn finish_recovered_diagnostics(&self, run_id: &RunId) -> Result<(), EngineError> {
        loop {
            let started = self.diagnostics.query(&DiagnosticQuery {
                run_id: Some(run_id.clone()),
                status: Some(DiagnosticStatus::Started),
                ..DiagnosticQuery::default()
            })?;
            if started.is_empty() {
                return Ok(());
            }
            let leaf = started
                .iter()
                .find(|candidate| {
                    !started.iter().any(|possible_child| {
                        possible_child.parent_diagnostic_id.as_ref()
                            == Some(&candidate.diagnostic_id)
                    })
                })
                .ok_or(EngineError::DiagnosticRecoveryCycle)?;
            let result = match leaf.operation_kind {
                OperationKind::ModelAttempt => leaf.call_ref.as_ref().map_or_else(
                    || Err(EngineError::DiagnosticRecordMissingCallRef),
                    |call_ref| {
                        let attempt_id = self
                            .run_events(run_id)?
                            .iter()
                            .find_map(|event| match &event.event {
                                DomainEvent::ModelAttemptStarted {
                                    call_ref: event_call_ref,
                                    attempt_id,
                                    attempt,
                                    ..
                                } if event_call_ref == call_ref && *attempt == leaf.attempt => {
                                    Some(attempt_id.clone())
                                }
                                _ => None,
                            })
                            .ok_or(EngineError::RecoveryModelAttemptStateInvalid)?;
                        self.finish_model_attempt_diagnostic_from_ledger(
                            &leaf.diagnostic_id,
                            run_id,
                            call_ref,
                            &attempt_id,
                        )
                    },
                ),
                OperationKind::ToolExecution => leaf.call_ref.as_ref().map_or_else(
                    || Err(EngineError::DiagnosticRecordMissingCallRef),
                    |call_ref| {
                        self.finish_tool_diagnostic_from_ledger(
                            &leaf.diagnostic_id,
                            run_id,
                            call_ref,
                        )
                    },
                ),
                OperationKind::ToolValidation => leaf.call_ref.as_ref().map_or_else(
                    || Err(EngineError::DiagnosticRecordMissingCallRef),
                    |call_ref| {
                        self.finish_tool_validation_from_ledger(
                            &leaf.diagnostic_id,
                            run_id,
                            call_ref,
                        )
                    },
                ),
                OperationKind::ProvenanceValidation => {
                    self.finish_provenance_diagnostic_from_ledger(&leaf.diagnostic_id, run_id)
                }
                _ => self.finish_recovered_generic(&leaf.diagnostic_id, run_id),
            };
            match result {
                Ok(()) => {}
                Err(EngineError::DiagnosticTerminalMissing { .. })
                | Err(EngineError::ProvenanceDiagnosticTerminalMissing) => {
                    self.finish_recovered_generic(&leaf.diagnostic_id, run_id)?;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn finish_recovered_generic(
        &self,
        diagnostic_id: &DiagnosticId,
        run_id: &RunId,
    ) -> Result<(), EngineError> {
        if self.diagnostic_is_terminal(diagnostic_id)? {
            return Ok(());
        }
        let started_at = self.diagnostic_started_at(diagnostic_id)?;
        let events = self.run_events(run_id)?;
        let recovery_event = events
            .iter()
            .find(|event| matches!(event.event, DomainEvent::RunRecoveryAborted { .. }))
            .ok_or(EngineError::RecoveryDiagnosticEventMissing)?;
        let side_effect_status = events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::RunTerminated(termination) => {
                    Some(termination.external_side_effect_status.clone())
                }
                _ => None,
            })
            .ok_or(EngineError::RecoveryDiagnosticEventMissing)?;
        self.diagnostics.finish(
            diagnostic_id,
            TerminalDiagnostic {
                status: DiagnosticStatus::Abandoned,
                ended_at: recovery_event.occurred_at.max(started_at),
                ledger_event_refs: vec![recovery_event.event_id.clone()],
                outcome: DiagnosticOutcome::default(),
                failure: Some(DiagnosticFailure {
                    error_code: ErrorCode::RuntimeRestartInterrupted,
                    failure_class: FailureClass::Runtime,
                    safe_summary: "runtime restart interrupted the operation".to_owned(),
                    cause_diagnostic_id: None,
                    provider_error_ref: None,
                    external_side_effect_status: side_effect_status,
                }),
            },
        )?;
        Ok(())
    }

    fn diagnostic_is_terminal(&self, diagnostic_id: &DiagnosticId) -> Result<bool, EngineError> {
        self.diagnostics
            .get(diagnostic_id)?
            .map(|record| record.status.is_terminal())
            .ok_or_else(|| EngineError::DiagnosticRecordMissing(diagnostic_id.clone()))
    }

    fn diagnostic_started_at(
        &self,
        diagnostic_id: &DiagnosticId,
    ) -> Result<Timestamp, EngineError> {
        self.diagnostics
            .get(diagnostic_id)?
            .map(|record| record.started_at)
            .ok_or_else(|| EngineError::DiagnosticRecordMissing(diagnostic_id.clone()))
    }

    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.logical_clock.fetch_add(1, Ordering::SeqCst))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelRetryDecision {
    Finish,
    Retry { backoff_millis: u64 },
    BudgetExhausted { backoff_millis: u64 },
    DeadlineExhausted { backoff_millis: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelRetryExhaustion {
    Budget,
    Deadline,
}

fn model_request_hash(request: &ModelRequest) -> Result<Sha256Digest, EngineError> {
    serde_json::to_vec(request)
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
        .map_err(EngineError::serialization)
}

fn prepare_model_request(
    run_id: &RunId,
    turn_id: &TurnId,
    call_ref: &CallRef,
    run_snapshot_hash: &Sha256Digest,
    inputs: Vec<ModelInput>,
    tool_rounds: Vec<ModelToolRound>,
    snapshot_event_id: EventId,
) -> Result<(ModelContextSnapshot, ModelRequest), EngineError> {
    let snapshot_id = ModelContextSnapshotId::generate();
    let pending_hash = Sha256Digest::hash_bytes(b"pending-model-context-snapshot");
    let mut request = ModelRequest {
        call_ref: call_ref.clone(),
        run_id: run_id.clone(),
        turn_id: turn_id.clone(),
        run_snapshot_hash: run_snapshot_hash.clone(),
        model_context_snapshot_id: snapshot_id.clone(),
        model_context_snapshot_hash: pending_hash.clone(),
        inputs,
        tool_rounds,
    };
    let provider_request_hash = request
        .provider_request_hash()
        .map_err(EngineError::model_request)?;
    let assembly_policy_ref =
        ResourceRef::parse(MODEL_CONTEXT_ASSEMBLY_POLICY_REF).map_err(EngineError::identifier)?;
    let token_estimator_ref =
        ResourceRef::parse(MODEL_CONTEXT_TOKEN_ESTIMATOR_REF).map_err(EngineError::identifier)?;
    let mut snapshot = ModelContextSnapshot {
        snapshot_id,
        model_call_ref: call_ref.clone(),
        run_id: run_id.clone(),
        turn_id: turn_id.clone(),
        run_snapshot_hash: run_snapshot_hash.clone(),
        thread_context_snapshot_ref: None,
        recall_id: None,
        assembly_policy_ref,
        assembly_policy_hash: Sha256Digest::hash_bytes(
            MODEL_CONTEXT_ASSEMBLY_POLICY_REF.as_bytes(),
        ),
        token_estimator_ref,
        token_estimator_hash: Sha256Digest::hash_bytes(
            MODEL_CONTEXT_TOKEN_ESTIMATOR_REF.as_bytes(),
        ),
        token_budget: 0,
        ordered_segments: Vec::new(),
        included_token_total: 0,
        provider_request_hash,
        snapshot_hash: pending_hash,
        created_by_event_id: snapshot_event_id,
    };
    snapshot
        .finalize_hash()
        .map_err(EngineError::serialization)?;
    request.model_context_snapshot_hash = snapshot.snapshot_hash.clone();
    request
        .validate_for_snapshot(&snapshot)
        .map_err(EngineError::model_request)?;
    Ok((snapshot, request))
}

fn legacy_provider_call_id(call_ref: &CallRef) -> String {
    format!("arcwise-{}", call_ref.as_str())
}

fn interaction_model_call(
    events: &[EventEnvelope],
    interaction: &PendingInteraction,
) -> Result<(CallRef, String), EngineError> {
    let request_index = events
        .iter()
        .position(|event| {
            matches!(
                &event.event,
                DomainEvent::InteractionRequested { interaction: recorded, .. }
                    if recorded.interaction_id == interaction.interaction_id
            )
        })
        .ok_or_else(|| EngineError::UnknownInteraction(interaction.interaction_id.clone()))?;
    events[..=request_index]
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            DomainEvent::ModelCallCompleted {
                call_ref,
                provider_request_id,
            } => Some((call_ref.clone(), provider_request_id.clone())),
            _ => None,
        })
        .ok_or(EngineError::InteractionModelCallMissing)
}

fn interaction_input_context_node(
    nodes: &[LineageNode],
    edges: &[DerivationEdge],
    interaction: &PendingInteraction,
) -> Result<LineageNode, EngineError> {
    let mut parent_id = None;
    for call_ref in &interaction.tool_call_refs {
        let subject_ref = TraceRef::parse(call_ref.as_str()).map_err(EngineError::identifier)?;
        let intent = nodes
            .iter()
            .find(|node| {
                node.kind == LineageNodeKind::ModelGeneration && node.subject_ref == subject_ref
            })
            .ok_or(EngineError::InteractionInputLineageMissing)?;
        let edge = edges
            .iter()
            .find(|edge| edge.child_node_id == intent.node_id)
            .ok_or(EngineError::InteractionInputLineageMissing)?;
        match &parent_id {
            Some(expected) if expected != &edge.parent_node_id => {
                return Err(EngineError::InteractionInputLineageMissing);
            }
            Some(_) => {}
            None => parent_id = Some(edge.parent_node_id.clone()),
        }
    }
    let parent_id = parent_id.ok_or(EngineError::InteractionInputLineageMissing)?;
    nodes
        .iter()
        .find(|node| node.node_id == parent_id)
        .cloned()
        .ok_or(EngineError::InteractionInputLineageMissing)
}

fn interaction_request_hash(
    input: &InteractionRequestHashInput<'_>,
) -> Result<Sha256Digest, EngineError> {
    serde_json::to_vec(input)
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
        .map_err(EngineError::serialization)
}

fn model_result_usage(result: &Result<ModelResponse, ModelFailure>) -> ModelUsage {
    match result {
        Ok(response) => response.usage,
        Err(failure) => failure.usage,
    }
}

fn stream_failure(
    accumulator: &ModelStreamAccumulator,
    stable_code: &str,
    safe_summary: &str,
    failure_code: ErrorCode,
) -> ModelInvocationResult {
    ModelInvocationResult {
        result: Err(ModelFailure {
            provider_request_id: accumulator.provider_request_id.clone(),
            stable_code: stable_code.to_owned(),
            safe_summary: safe_summary.to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
        }),
        failure_code,
        streamed_message: accumulator.message.clone(),
    }
}

fn cancelled_stream_result(accumulator: &ModelStreamAccumulator) -> ModelInvocationResult {
    ModelInvocationResult {
        result: Err(ModelFailure {
            provider_request_id: accumulator.provider_request_id.clone(),
            stable_code: "MODEL_CANCELLED".to_owned(),
            safe_summary: "model request was cancelled".to_owned(),
            retryable: false,
            usage: ModelUsage::default(),
        }),
        failure_code: ErrorCode::ModelProviderFailure,
        streamed_message: accumulator.message.clone(),
    }
}

fn durable_prefix_length(buffer: &str) -> Option<usize> {
    if buffer.len() < MAX_DURABLE_DELTA_BYTES {
        return None;
    }
    let mut split_at = 0;
    for (start, character) in buffer.char_indices() {
        let end = start + character.len_utf8();
        if end > MAX_DURABLE_DELTA_BYTES {
            break;
        }
        split_at = end;
    }
    if split_at == 0 {
        buffer.chars().next().map(char::len_utf8)
    } else {
        Some(split_at)
    }
}

fn take_prefix(value: &mut String, length: usize) -> String {
    let suffix = value.split_off(length);
    std::mem::replace(value, suffix)
}

fn run_turn_id(events: &[EventEnvelope]) -> Result<TurnId, EngineError> {
    events
        .iter()
        .find_map(|event| event.turn_id.clone())
        .ok_or(EngineError::CommittedRunMissing)
}

fn local_user_actor() -> ActorRef {
    ActorRef::User {
        subject_id: USER_PRINCIPAL.to_owned(),
    }
}

fn valid_reason_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn tool_retry_is_safe(
    policy: &ResolvedRetryPolicy,
    effect_class: ToolEffectClass,
    failure: &ToolFailure,
    completed_attempt: u32,
) -> bool {
    if !failure.retryable
        || !policy.allows_tool_retry(&failure.stable_code, completed_attempt)
        || failure.external_effect_state == ExternalEffectState::OutcomeUnknown
    {
        return false;
    }
    match effect_class {
        ToolEffectClass::ReadOnly => matches!(
            failure.external_effect_state,
            ExternalEffectState::NotApplicable
                | ExternalEffectState::NotDispatched
                | ExternalEffectState::KnownNotApplied
        ),
        ToolEffectClass::LocalMutation
        | ToolEffectClass::IdempotentExternalMutation
        | ToolEffectClass::NonIdempotentExternalMutation => matches!(
            failure.external_effect_state,
            ExternalEffectState::NotDispatched | ExternalEffectState::KnownNotApplied
        ),
    }
}

fn wait_for_retry_backoff(backoff_millis: u64, cancellation: &CancellationToken) {
    let mut remaining = backoff_millis;
    while remaining > 0 && !cancellation.is_cancelled() {
        let step = remaining.min(20);
        std::thread::sleep(Duration::from_millis(step));
        remaining -= step;
    }
}

fn normalize_model_context(
    mut context: DiagnosticContext,
    scope: &EventScope,
    run_id: &RunId,
    turn_id: &TurnId,
    call_ref: &CallRef,
    command_id: &CommandId,
) -> Result<DiagnosticContext, EngineError> {
    let thread_id = match scope {
        EventScope::Thread(thread_id) => thread_id,
        EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
            return Err(EngineError::SubmitRequiresThreadScope);
        }
    };
    if context.trace_id.is_none() {
        return Err(EngineError::DiagnosticContextInvalid(
            "trace_id is required".to_owned(),
        ));
    }
    if context
        .thread_id
        .as_ref()
        .is_some_and(|value| value != thread_id)
        || context.run_id.as_ref().is_some_and(|value| value != run_id)
        || context
            .turn_id
            .as_ref()
            .is_some_and(|value| value != turn_id)
        || context
            .call_ref
            .as_ref()
            .is_some_and(|value| value != call_ref)
        || context
            .command_id
            .as_ref()
            .is_some_and(|value| value != command_id)
    {
        return Err(EngineError::DiagnosticContextInvalid(
            "context IDs conflict with the submitted command".to_owned(),
        ));
    }
    context.thread_id = Some(thread_id.clone());
    context.run_id = Some(run_id.clone());
    context.turn_id = Some(turn_id.clone());
    context.call_ref = Some(call_ref.clone());
    context.command_id = Some(command_id.clone());
    Ok(context)
}

fn child_diagnostic_context(
    context: &DiagnosticContext,
    call_ref: &CallRef,
    parent_diagnostic_id: &DiagnosticId,
) -> DiagnosticContext {
    let mut child = context.clone();
    child.call_ref = Some(call_ref.clone());
    child.parent_diagnostic_id = Some(parent_diagnostic_id.clone());
    child
}

const fn lineage_error_code(error: &crate::LineageError) -> ErrorCode {
    match error {
        crate::LineageError::UnknownNode(_) => ErrorCode::LineageUnknownNode,
        crate::LineageError::UnknownParent(_) => ErrorCode::LineageUnknownParent,
        crate::LineageError::SelfEdge(_) => ErrorCode::LineageSelfEdge,
        crate::LineageError::CreationEventMismatch { .. } => {
            ErrorCode::LineageCreationEventMismatch
        }
        crate::LineageError::Cycle(_) => ErrorCode::LineageCycle,
        crate::LineageError::InvalidRoot(_) => ErrorCode::LineageInvalidRoot,
        crate::LineageError::CoverageGap { .. } => ErrorCode::ProvenanceCoverageGap,
        crate::LineageError::MissingContentLength(_)
        | crate::LineageError::EmptyPublishedContent(_) => ErrorCode::LineageClosureIncomplete,
        crate::LineageError::NodeConflict(_)
        | crate::LineageError::EdgeConflict(_)
        | crate::LineageError::MissingMapping(_)
        | crate::LineageError::InvalidSelector(_) => ErrorCode::PublicationRejected,
    }
}

#[derive(Clone, Debug)]
struct StopRequestState {
    requested_at: Timestamp,
    affected_call_refs: Vec<CallRef>,
    external_side_effect_status: ExternalSideEffectStatus,
}

struct CancelledModelAttempt<'a> {
    call_ref: &'a CallRef,
    attempt_id: &'a ModelAttemptId,
    attempt: u32,
    provider_request_id: Option<String>,
    usage: ModelUsage,
    streamed_message: Option<&'a StreamedMessageState>,
}

struct FailedModelAttempt<'a> {
    attempt_id: &'a ModelAttemptId,
    attempt: u32,
    usage: ModelUsage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveCallKind {
    Model,
    Tool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerResultCommand {
    run_id: RunId,
    result_code: String,
}

fn map_outcome_query_error(
    error: ToolOutcomeQueryDispatchError,
    call_ref: &CallRef,
) -> (ErrorCode, String, String, EngineError) {
    let (error_code, stable_code, safe_summary) = match error {
        ToolOutcomeQueryDispatchError::Unsupported(_) => (
            ErrorCode::ExternalOutcomeQueryUnsupported,
            "TOOL_OUTCOME_QUERY_UNSUPPORTED".to_owned(),
            "tool does not support operation status queries".to_owned(),
        ),
        ToolOutcomeQueryDispatchError::TimedOut => (
            ErrorCode::ExternalOutcomeQueryTimedOut,
            "TOOL_OUTCOME_QUERY_TIMEOUT".to_owned(),
            "tool operation status query timed out".to_owned(),
        ),
        ToolOutcomeQueryDispatchError::Query(failure) => (
            ErrorCode::ExternalOutcomeQueryFailed,
            failure.stable_code,
            failure.safe_summary,
        ),
        ToolOutcomeQueryDispatchError::UnknownTool(_)
        | ToolOutcomeQueryDispatchError::WorkerStartFailed
        | ToolOutcomeQueryDispatchError::WorkerDisconnected => (
            ErrorCode::ExternalOutcomeQueryFailed,
            "TOOL_OUTCOME_QUERY_UNAVAILABLE".to_owned(),
            "tool operation status query is unavailable".to_owned(),
        ),
        ToolOutcomeQueryDispatchError::InvalidTimeout => (
            ErrorCode::InternalInvariantViolation,
            "TOOL_OUTCOME_QUERY_TIMEOUT_INVALID".to_owned(),
            "tool operation status query timeout is invalid".to_owned(),
        ),
    };
    let returned = EngineError::ExternalOutcomeQueryFailed {
        call_ref: call_ref.clone(),
        stable_code: stable_code.clone(),
        safe_summary: safe_summary.clone(),
    };
    (error_code, stable_code, safe_summary, returned)
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("resolved retry policy is invalid: {0}")]
    RetryPolicyInvalid(String),
    #[error("resolved run budget is invalid: {0}")]
    RunBudgetInvalid(String),
    #[error("model retry state is invalid")]
    ModelRetryStateInvalid,
    #[error("model usage overflowed")]
    ModelUsageOverflow,
    #[error("model request is not bound to a valid committed Model Context snapshot: {0}")]
    ModelRequestInvalid(String),
    #[error("Model Context snapshot {0} is missing before provider dispatch")]
    ModelContextSnapshotMissing(ModelContextSnapshotId),
    #[error("Model Context snapshot {0} appears more than once")]
    ModelContextSnapshotDuplicated(ModelContextSnapshotId),
    #[error("model call {0} does not have exactly one committed Model Context binding")]
    ModelCallSnapshotBindingInvalid(CallRef),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Payload(#[from] PayloadStoreError),
    #[error(transparent)]
    Diagnostic(#[from] DiagnosticStoreError),
    #[error(transparent)]
    Lineage(#[from] crate::LineageError),
    #[error(transparent)]
    Projection(#[from] crate::ProjectionError),
    #[error("runtime owner state is corrupt")]
    OwnerStateCorrupt,
    #[error("text submission requires Thread scope")]
    SubmitRequiresThreadScope,
    #[error("run continuation requires Thread scope")]
    ContinueRequiresThreadScope,
    #[error("run stop requires Thread scope")]
    StopRequiresThreadScope,
    #[error("interaction operations require Thread scope")]
    InteractionRequiresThreadScope,
    #[error("interaction responder is not authorized")]
    InteractionResponderUnauthorized,
    #[error("interaction {0} does not exist")]
    UnknownInteraction(InteractionId),
    #[error("interaction {0} was already consumed")]
    InteractionAlreadyConsumed(InteractionId),
    #[error("interaction {0} request hash does not match")]
    InteractionRequestHashMismatch(InteractionId),
    #[error("interaction {0} does not belong to the command scope")]
    InteractionScopeMismatch(InteractionId),
    #[error("interaction {0} has an invalid persisted contract")]
    InteractionContractInvalid(InteractionId),
    #[error("interaction {0} expired")]
    InteractionExpired(InteractionId),
    #[error("interaction {0} checkpoint is invalid")]
    InteractionCheckpointInvalid(InteractionId),
    #[error("run {0} is not waiting for an interaction response")]
    InteractionRunNotWaiting(RunId),
    #[error("run {run_id} is waiting for interaction {interaction_id}")]
    InteractionPending {
        run_id: RunId,
        interaction_id: InteractionId,
    },
    #[error("interaction checkpoint sequence overflowed")]
    InteractionCheckpointSequenceOverflow,
    #[error("interaction request payload does not match its committed hash")]
    InteractionRequestPayloadMismatch,
    #[error("interaction Tool state changed after the request was committed: {0}")]
    InteractionToolStateMismatch(InteractionId),
    #[error("interaction Tool call {0} was started more than once")]
    InteractionToolCallDuplicated(CallRef),
    #[error("interaction Tool intent lineage is missing for call {0}")]
    InteractionIntentLineageMissing(CallRef),
    #[error("interaction has no completed Model call")]
    InteractionModelCallMissing,
    #[error("interaction has no original input")]
    InteractionInputMissing,
    #[error("interaction original input is not valid UTF-8")]
    InteractionInputInvalidUtf8,
    #[error("interaction original input hash does not match")]
    InteractionInputHashMismatch,
    #[error("interaction original input lineage is missing")]
    InteractionInputLineageMissing,
    #[error("user input must not be empty")]
    EmptyUserInput,
    #[error("committed run cannot be located from its receipt")]
    CommittedRunMissing,
    #[error("run {0} has no immutable snapshot")]
    RunSnapshotMissing(RunId),
    #[error("run {0} snapshot hash does not match its resolved snapshot and activation")]
    RunSnapshotHashMismatch(RunId),
    #[error("run {run_id} has {termination_count} termination records")]
    RunNotClosed {
        run_id: RunId,
        termination_count: usize,
    },
    #[error("run {0} does not belong to the command scope")]
    RunScopeMismatch(RunId),
    #[error("run {0} must have exactly one termination before continuation")]
    ContinuationRequiresClosedPredecessor(RunId),
    #[error("run {0} has an unresolved external side effect and cannot continue")]
    ContinuationBlockedByUnknownExternalEffect(RunId),
    #[error("run {0} has an abandoned external outcome and requires a fresh run")]
    ContinuationRequiresFreshRunAfterAbandon(RunId),
    #[error("run {0} has an applied external result that must be adopted before continuation")]
    ContinuationRequiresExternalResultAdoption(RunId),
    #[error("external outcome operations require Thread scope")]
    ExternalOutcomeRequiresThreadScope,
    #[error("external outcome reason code is invalid")]
    ExternalOutcomeReasonCodeInvalid,
    #[error("external outcome Source must not be empty")]
    ExternalOutcomeSourceEmpty,
    #[error("external outcome Source hash does not match its content")]
    ExternalOutcomeSourceHashMismatch,
    #[error("external outcome Source is not valid UTF-8")]
    ExternalOutcomeSourceInvalidUtf8,
    #[error("external outcome Source is too large")]
    ExternalOutcomeSourceTooLarge,
    #[error("external outcome Source payload or lineage reference is invalid")]
    ExternalOutcomeSourceReferenceInvalid,
    #[error("external outcome Run has no protected input payload")]
    ExternalOutcomeRunInputMissing,
    #[error("external outcome Source session does not match the Run session")]
    ExternalOutcomeSessionMismatch,
    #[error("run {0} is not closed with outcome_unknown")]
    ExternalOutcomeRunNotUnknown(RunId),
    #[error("external outcome call {0} does not exist or is not outcome_unknown")]
    UnknownExternalOutcomeCall(CallRef),
    #[error("external outcome call {0} was already handled")]
    ExternalOutcomeAlreadyHandled(CallRef),
    #[error("external outcome call {0} does not support provider status queries")]
    ExternalOutcomeQueryUnsupported(CallRef),
    #[error("external outcome call {0} has no persisted external operation reference")]
    ExternalOutcomeOperationRefMissing(CallRef),
    #[error("external outcome call {0} has inconsistent external operation references")]
    ExternalOutcomeOperationRefMismatch(CallRef),
    #[error("external outcome query attempt count exceeded the public limit")]
    ExternalOutcomeQueryAttemptOverflow,
    #[error("run {0} already has an active external outcome query")]
    ExternalOutcomeQueryAlreadyActive(RunId),
    #[error("external outcome query for call {0} was committed without a terminal result")]
    ExternalOutcomeQueryAttemptIncomplete(CallRef),
    #[error("external outcome query for call {0} was interrupted by runtime restart")]
    ExternalOutcomeQueryAttemptInterrupted(CallRef),
    #[error("external outcome query for call {call_ref} failed ({stable_code}): {safe_summary}")]
    ExternalOutcomeQueryFailed {
        call_ref: CallRef,
        stable_code: String,
        safe_summary: String,
    },
    #[error("external outcome ledger event has no preceding outcome_unknown call")]
    ExternalOutcomeEventWithoutUnknownCall,
    #[error("external outcome ledger contains duplicate outcome_unknown call terminals")]
    DuplicateUnknownExternalOutcome,
    #[error("external outcome query ledger lifecycle or Source linkage is invalid")]
    ExternalOutcomeQueryLedgerInvalid,
    #[error("run {0} was not terminated by runtime recovery")]
    PredecessorIsNotRecoveryEligible(RunId),
    #[error("run {0} has no recoverable user input")]
    ContinuationInputMissing(RunId),
    #[error("run {0} recoverable user input is not valid UTF-8")]
    ContinuationInputInvalidUtf8(RunId),
    #[error("run {0} recoverable user input does not match its committed hash")]
    ContinuationInputHashMismatch(RunId),
    #[error("run {0} recoverable user input has no validated lineage root")]
    ContinuationInputLineageMissing(RunId),
    #[error("run {0} recovery checkpoint lifecycle is invalid")]
    ContinuationCheckpointInvalid(RunId),
    #[error("run {0} recovery checkpoint content is not valid UTF-8")]
    ContinuationCheckpointInvalidUtf8(RunId),
    #[error("run {0} recovery checkpoint content does not match its committed hash or range")]
    ContinuationCheckpointHashMismatch(RunId),
    #[error("run {0} recovery checkpoint has no validated lineage")]
    ContinuationCheckpointLineageMissing(RunId),
    #[error("run {0} is already terminal")]
    RunAlreadyTerminal(RunId),
    #[error("run {0} already has a stop request")]
    StopAlreadyRequested(RunId),
    #[error("run {0} has no cancellable call")]
    RunHasNoCancellableCall(RunId),
    #[error("runtime cancellation control state is corrupt")]
    ControlStateCorrupt,
    #[error("model stream emitted an empty durable delta")]
    EmptyStreamDelta,
    #[error("model stream message state is missing")]
    StreamMessageMissing,
    #[error("model stream recovery checkpoint state is invalid")]
    StreamRecoveryCheckpointStateInvalid,
    #[error("recovery cannot run while this runtime still owns active workers")]
    RecoveryWhileWorkersActive,
    #[error("external outcome query lifecycle is invalid during recovery")]
    RecoveryOutcomeQueryStateInvalid,
    #[error("run {0} already has an active cancellation token")]
    ActiveCancellationAlreadyRegistered(RunId),
    #[error("run {0} has no active cancellation token")]
    ActiveCancellationMissing(RunId),
    #[error("published text is not valid UTF-8")]
    PublishedTextInvalidUtf8,
    #[error("Tool result {0} has no preceding Tool call")]
    ToolResultMissingStart(CallRef),
    #[error("Tool result {0} is not valid UTF-8")]
    ToolResultInvalidUtf8(CallRef),
    #[error("published artifact {0} has no queryable lineage")]
    PublishedArtifactMissingLineage(ArtifactRef),
    #[error("runtime JSON serialization failed: {0}")]
    Serialization(#[source] serde_json::Error),
    #[error("generated identifier is invalid: {0}")]
    InvalidIdentifier(String),
    #[error("DiagnosticContext is invalid: {0}")]
    DiagnosticContextInvalid(String),
    #[error("call {call_ref} has no committed diagnostic terminal event")]
    DiagnosticTerminalMissing { call_ref: CallRef },
    #[error("model attempt {attempt_id} for call {call_ref} has no committed terminal event")]
    DiagnosticAttemptTerminalMissing {
        call_ref: CallRef,
        attempt_id: ModelAttemptId,
    },
    #[error("provenance validation has no committed diagnostic terminal event")]
    ProvenanceDiagnosticTerminalMissing,
    #[error("diagnostic recovery graph contains a parent cycle")]
    DiagnosticRecoveryCycle,
    #[error("diagnostic record is missing its call reference")]
    DiagnosticRecordMissingCallRef,
    #[error("recovery ledger event required to close diagnostics is missing")]
    RecoveryDiagnosticEventMissing,
    #[error("recovery found an invalid open Message stream")]
    RecoveryMessageStateInvalid,
    #[error("recovery found an invalid Tool attempt lifecycle")]
    RecoveryToolAttemptStateInvalid,
    #[error("recovery found an invalid Model attempt lifecycle")]
    RecoveryModelAttemptStateInvalid,
    #[error("diagnostic record {0} is missing")]
    DiagnosticRecordMissing(DiagnosticId),
}

impl EngineError {
    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error)
    }

    fn identifier(error: arcwise_contracts::IdentifierError) -> Self {
        Self::InvalidIdentifier(error.to_string())
    }

    fn model_request(error: ModelRequestValidationError) -> Self {
        Self::ModelRequestInvalid(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_single_tool_intent_payload_decodes_as_a_one_call_batch() {
        let call_ref = match CallRef::parse("call-legacy") {
            Ok(call_ref) => call_ref,
            Err(error) => {
                eprintln!("legacy call ref is invalid: {error}");
                std::process::abort();
            }
        };
        let decoded = match decode_legacy_tool_intent_payload(
            br#"{"text":"legacy"}"#,
            call_ref,
            "legacy-call-call-legacy".to_owned(),
            "write_note".to_owned(),
        ) {
            Ok(decoded) => decoded,
            Err(error) => {
                eprintln!("legacy payload did not decode: {error}");
                std::process::abort();
            }
        };

        assert_eq!(decoded.calls.len(), 1);
        assert_eq!(decoded.calls[0].call_ref.as_str(), "call-legacy");
        assert_eq!(decoded.calls[0].provider_call_id, "legacy-call-call-legacy");
        assert_eq!(decoded.calls[0].tool_name, "write_note");
        assert_eq!(
            decoded.calls[0].arguments,
            serde_json::json!({"text": "legacy"})
        );
    }
}
