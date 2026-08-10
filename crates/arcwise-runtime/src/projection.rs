use std::collections::BTreeMap;

use arcwise_contracts::{
    ArtifactAudience, ArtifactRef, ArtifactRole, CallRef, CheckpointRef, CommitPosition,
    DomainEvent, ErrorCode, EventEnvelope, EventScope, InteractionId, InteractionState,
    InteractionView, LineageNodeId, MessageContentType, MessageId, RunId, RunSnapshot, RunStatus,
    RunTermination, Sha256Digest, ThreadId, TurnId,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ReducerError, RunProjection};

pub const PROJECTION_VERSION: u64 = 4;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionSnapshot {
    pub projection_version: u64,
    pub as_of_commit_position: Option<CommitPosition>,
    pub state_hash: Sha256Digest,
    pub runs: Vec<RunView>,
    pub messages: Vec<MessageView>,
    pub artifacts: Vec<ArtifactView>,
    pub interactions: Vec<InteractionView>,
}

impl ProjectionSnapshot {
    pub fn validate_hash(&self) -> Result<(), ProjectionError> {
        let expected = hash_state(
            self.projection_version,
            self.as_of_commit_position,
            &self.runs,
            &self.messages,
            &self.artifacts,
            &self.interactions,
        )?;
        if expected != self.state_hash {
            return Err(ProjectionError::StateHashMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub run_id: RunId,
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub snapshot_hash: Sha256Digest,
    pub snapshot: Option<RunSnapshot>,
    pub status: RunStatus,
    pub termination: Option<RunTermination>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub message_id: MessageId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub role: MessageRole,
    pub model_call_ref: Option<CallRef>,
    pub snapshot_hash: Option<Sha256Digest>,
    pub stream_generation: Option<u64>,
    pub stream_policy_version: Option<u64>,
    pub content_type: Option<MessageContentType>,
    pub content_hash: Option<Sha256Digest>,
    pub content_code_point_length: Option<u64>,
    pub delta_count: u64,
    pub last_delta_hash: Option<Sha256Digest>,
    pub last_checkpoint_ref: Option<CheckpointRef>,
    pub complete: bool,
    pub aborted_error_code: Option<ErrorCode>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub artifact_ref: ArtifactRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub role: ArtifactRole,
    pub audience: ArtifactAudience,
    pub content_hash: Sha256Digest,
    pub lineage_node_id: LineageNodeId,
    pub validated: bool,
    pub published: bool,
}

pub fn build_projection(events: &[EventEnvelope]) -> Result<ProjectionSnapshot, ProjectionError> {
    validate_global_positions(events)?;
    let mut runs = BTreeMap::<RunId, RunProjection>::new();
    let mut messages = BTreeMap::<MessageId, MessageView>::new();
    let mut artifacts = BTreeMap::<ArtifactRef, ArtifactView>::new();
    let mut interactions = BTreeMap::<InteractionId, InteractionView>::new();

    for envelope in events {
        fold_message(&mut messages, envelope)?;
        fold_artifact(&mut artifacts, envelope)?;
        fold_interaction(&mut interactions, envelope)?;
        let Some(run_id) = envelope.run_id.as_ref() else {
            continue;
        };
        if matches!(
            envelope.event,
            DomainEvent::RunSnapshotResolved { .. } | DomainEvent::RunStarted { .. }
        ) && !runs.contains_key(run_id)
        {
            let thread_id = match &envelope.scope {
                EventScope::Thread(thread_id) => thread_id.clone(),
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                    return Err(ProjectionError::RunOutsideThread(run_id.clone()));
                }
            };
            let turn_id = envelope
                .turn_id
                .clone()
                .ok_or_else(|| ProjectionError::RunMissingTurn(run_id.clone()))?;
            let mut projection = RunProjection::new(run_id.clone(), thread_id, turn_id);
            projection.fold(&envelope.event)?;
            runs.insert(run_id.clone(), projection);
        } else if let Some(projection) = runs.get_mut(run_id) {
            projection.fold(&envelope.event)?;
        }
    }

    let runs: Vec<_> = runs
        .into_values()
        .map(|run| {
            Ok(RunView {
                run_id: run.run_id().clone(),
                thread_id: run.thread_id().clone(),
                turn_id: run.turn_id().clone(),
                snapshot_hash: run
                    .snapshot_hash()
                    .cloned()
                    .ok_or_else(|| ProjectionError::RunMissingSnapshot(run.run_id().clone()))?,
                snapshot: run.snapshot().cloned(),
                status: run.status(),
                termination: run.termination().cloned(),
            })
        })
        .collect::<Result<_, ProjectionError>>()?;
    let messages: Vec<_> = messages.into_values().collect();
    let artifacts: Vec<_> = artifacts.into_values().collect();
    let interactions: Vec<_> = interactions.into_values().collect();
    let as_of_commit_position = events.last().map(|event| event.commit_position);
    let state_hash = hash_state(
        PROJECTION_VERSION,
        as_of_commit_position,
        &runs,
        &messages,
        &artifacts,
        &interactions,
    )?;
    Ok(ProjectionSnapshot {
        projection_version: PROJECTION_VERSION,
        as_of_commit_position,
        state_hash,
        runs,
        messages,
        artifacts,
        interactions,
    })
}

fn fold_message(
    messages: &mut BTreeMap<MessageId, MessageView>,
    envelope: &EventEnvelope,
) -> Result<(), ProjectionError> {
    match &envelope.event {
        DomainEvent::UserMessageRecorded {
            message_id,
            content_hash,
            content_code_point_length,
            ..
        } => {
            let (run_id, turn_id) = run_and_turn(envelope)?;
            if messages
                .insert(
                    message_id.clone(),
                    MessageView {
                        message_id: message_id.clone(),
                        run_id,
                        turn_id,
                        role: MessageRole::User,
                        model_call_ref: None,
                        snapshot_hash: None,
                        stream_generation: None,
                        stream_policy_version: None,
                        content_type: Some(MessageContentType::Text),
                        content_hash: Some(content_hash.clone()),
                        content_code_point_length: Some(*content_code_point_length),
                        delta_count: 0,
                        last_delta_hash: None,
                        last_checkpoint_ref: None,
                        complete: true,
                        aborted_error_code: None,
                    },
                )
                .is_some()
            {
                return Err(ProjectionError::DuplicateMessage(message_id.clone()));
            }
        }
        DomainEvent::MessageStarted {
            message_id,
            model_call_ref,
            snapshot_hash,
            stream_generation,
            stream_policy_version,
            content_type,
        } => {
            if *stream_generation == 0 || *stream_policy_version == 0 {
                return Err(ProjectionError::MessageStreamMetadataInvalid(
                    message_id.clone(),
                ));
            }
            let (run_id, turn_id) = run_and_turn(envelope)?;
            if messages
                .insert(
                    message_id.clone(),
                    MessageView {
                        message_id: message_id.clone(),
                        run_id,
                        turn_id,
                        role: MessageRole::Assistant,
                        model_call_ref: Some(model_call_ref.clone()),
                        snapshot_hash: Some(snapshot_hash.clone()),
                        stream_generation: Some(*stream_generation),
                        stream_policy_version: Some(*stream_policy_version),
                        content_type: Some(*content_type),
                        content_hash: None,
                        content_code_point_length: None,
                        delta_count: 0,
                        last_delta_hash: None,
                        last_checkpoint_ref: None,
                        complete: false,
                        aborted_error_code: None,
                    },
                )
                .is_some()
            {
                return Err(ProjectionError::DuplicateMessage(message_id.clone()));
            }
        }
        DomainEvent::MessageDelta {
            message_id,
            stream_generation,
            delta_index,
            delta_content_hash,
            cumulative_content_hash,
            code_point_start,
            code_point_end,
            previous_delta_hash,
            checkpoint_ref,
            ..
        } => {
            let message = messages
                .get_mut(message_id)
                .ok_or_else(|| ProjectionError::UnknownMessage(message_id.clone()))?;
            ensure_message_open(message)?;
            if message.stream_generation != Some(*stream_generation) {
                return Err(ProjectionError::MessageStreamGeneration {
                    message_id: message_id.clone(),
                    expected: message.stream_generation,
                    actual: *stream_generation,
                });
            }
            if *delta_index != message.delta_count {
                return Err(ProjectionError::MessageDeltaSequence {
                    message_id: message_id.clone(),
                    expected: message.delta_count,
                    actual: *delta_index,
                });
            }
            if previous_delta_hash != &message.last_delta_hash {
                return Err(ProjectionError::MessageDeltaHashChain(message_id.clone()));
            }
            let expected_start = message.content_code_point_length.unwrap_or(0);
            if *code_point_start != expected_start || *code_point_end <= *code_point_start {
                return Err(ProjectionError::MessageDeltaRange {
                    message_id: message_id.clone(),
                    expected_start,
                    actual_start: *code_point_start,
                    actual_end: *code_point_end,
                });
            }
            message.delta_count += 1;
            message.last_delta_hash = Some(delta_content_hash.clone());
            message.last_checkpoint_ref = Some(checkpoint_ref.clone());
            message.content_hash = Some(cumulative_content_hash.clone());
            message.content_code_point_length = Some(*code_point_end);
        }
        DomainEvent::MessageEnded {
            message_id,
            stream_generation,
            content_hash,
            content_code_point_length,
            delta_count,
            last_delta_hash,
            ..
        } => {
            let message = messages
                .get_mut(message_id)
                .ok_or_else(|| ProjectionError::UnknownMessage(message_id.clone()))?;
            ensure_message_open(message)?;
            if message.stream_generation != Some(*stream_generation) {
                return Err(ProjectionError::MessageStreamGeneration {
                    message_id: message_id.clone(),
                    expected: message.stream_generation,
                    actual: *stream_generation,
                });
            }
            if *delta_count != message.delta_count {
                return Err(ProjectionError::MessageDeltaCount {
                    message_id: message_id.clone(),
                    expected: message.delta_count,
                    actual: *delta_count,
                });
            }
            if last_delta_hash != &message.last_delta_hash {
                return Err(ProjectionError::MessageDeltaHashChain(message_id.clone()));
            }
            if message.delta_count > 0
                && (message.content_hash.as_ref() != Some(content_hash)
                    || message.content_code_point_length != Some(*content_code_point_length))
            {
                return Err(ProjectionError::MessageEndContentMismatch(
                    message_id.clone(),
                ));
            }
            message.content_hash = Some(content_hash.clone());
            message.content_code_point_length = Some(*content_code_point_length);
            message.complete = true;
        }
        DomainEvent::MessageAborted {
            message_id,
            stream_generation,
            delta_count,
            last_checkpoint_ref,
            error,
        } => {
            let message = messages
                .get_mut(message_id)
                .ok_or_else(|| ProjectionError::UnknownMessage(message_id.clone()))?;
            ensure_message_open(message)?;
            if message.stream_generation != Some(*stream_generation)
                || message.delta_count != *delta_count
                || &message.last_checkpoint_ref != last_checkpoint_ref
            {
                return Err(ProjectionError::MessageAbortStateMismatch(
                    message_id.clone(),
                ));
            }
            message.complete = false;
            message.aborted_error_code = Some(error.code.clone());
        }
        _ => {}
    }
    Ok(())
}

fn ensure_message_open(message: &MessageView) -> Result<(), ProjectionError> {
    if message.complete || message.aborted_error_code.is_some() {
        return Err(ProjectionError::MessageAlreadyTerminal(
            message.message_id.clone(),
        ));
    }
    Ok(())
}

fn fold_artifact(
    artifacts: &mut BTreeMap<ArtifactRef, ArtifactView>,
    envelope: &EventEnvelope,
) -> Result<(), ProjectionError> {
    match &envelope.event {
        DomainEvent::ArtifactSealed {
            artifact_ref,
            role,
            audience,
            content_hash,
            lineage_node_id,
        } => {
            let (run_id, turn_id) = run_and_turn(envelope)?;
            if artifacts
                .insert(
                    artifact_ref.clone(),
                    ArtifactView {
                        artifact_ref: artifact_ref.clone(),
                        run_id,
                        turn_id,
                        role: *role,
                        audience: *audience,
                        content_hash: content_hash.clone(),
                        lineage_node_id: lineage_node_id.clone(),
                        validated: false,
                        published: false,
                    },
                )
                .is_some()
            {
                return Err(ProjectionError::DuplicateArtifact(artifact_ref.clone()));
            }
        }
        DomainEvent::ArtifactValidated { artifact_ref } => {
            let artifact = artifacts
                .get_mut(artifact_ref)
                .ok_or_else(|| ProjectionError::UnknownArtifact(artifact_ref.clone()))?;
            artifact.validated = true;
        }
        DomainEvent::ArtifactPublished {
            artifact_ref,
            content_hash,
        } => {
            let artifact = artifacts
                .get_mut(artifact_ref)
                .ok_or_else(|| ProjectionError::UnknownArtifact(artifact_ref.clone()))?;
            if !artifact.validated || artifact.content_hash != *content_hash {
                return Err(ProjectionError::ArtifactPublicationInvalid(
                    artifact_ref.clone(),
                ));
            }
            artifact.published = true;
        }
        _ => {}
    }
    Ok(())
}

fn fold_interaction(
    interactions: &mut BTreeMap<InteractionId, InteractionView>,
    envelope: &EventEnvelope,
) -> Result<(), ProjectionError> {
    match &envelope.event {
        DomainEvent::InteractionRequested {
            interaction,
            request_payload_ref,
            request_payload_hash,
        } => {
            let (run_id, turn_id) = run_and_turn(envelope)?;
            let thread_id = match &envelope.scope {
                EventScope::Thread(thread_id) => thread_id,
                EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
                    return Err(ProjectionError::InteractionOutsideThread(
                        interaction.interaction_id.clone(),
                    ));
                }
            };
            if interaction.run_id != run_id
                || interaction.turn_id != turn_id
                || &interaction.thread_id != thread_id
                || interaction.checkpoint_sequence != envelope.scope_sequence
                || interaction.tool_call_refs.is_empty()
                || interaction.tool_call_refs.len() != interaction.permission_scopes.len()
                || interaction
                    .permission_scopes
                    .iter()
                    .any(|scope| scope.tool_name.is_empty())
                || request_payload_hash.as_str().is_empty()
                || !envelope.payload_refs.contains(request_payload_ref)
                || interactions
                    .insert(
                        interaction.interaction_id.clone(),
                        InteractionView {
                            interaction: interaction.clone(),
                            state: InteractionState::Pending,
                        },
                    )
                    .is_some()
            {
                return Err(ProjectionError::InteractionRequestInvalid(
                    interaction.interaction_id.clone(),
                ));
            }
        }
        DomainEvent::InteractionResponded {
            interaction_id,
            request_hash,
            response,
            responder,
            responded_at,
        } => {
            let interaction = interactions
                .get_mut(interaction_id)
                .ok_or_else(|| ProjectionError::UnknownInteraction(interaction_id.clone()))?;
            if !matches!(interaction.state, InteractionState::Pending)
                || interaction.interaction.request_hash != *request_hash
            {
                return Err(ProjectionError::InteractionTerminalInvalid(
                    interaction_id.clone(),
                ));
            }
            interaction.state = InteractionState::Responded {
                response: *response,
                responder: responder.clone(),
                responded_at: *responded_at,
            };
        }
        DomainEvent::InteractionExpired {
            interaction_id,
            request_hash,
            expired_at,
        } => {
            let interaction = interactions
                .get_mut(interaction_id)
                .ok_or_else(|| ProjectionError::UnknownInteraction(interaction_id.clone()))?;
            if !matches!(interaction.state, InteractionState::Pending)
                || interaction.interaction.request_hash != *request_hash
            {
                return Err(ProjectionError::InteractionTerminalInvalid(
                    interaction_id.clone(),
                ));
            }
            interaction.state = InteractionState::Expired {
                expired_at: *expired_at,
            };
        }
        DomainEvent::InteractionCancelled {
            interaction_id,
            request_hash,
            cancelled_by,
            cancelled_at,
        } => {
            let interaction = interactions
                .get_mut(interaction_id)
                .ok_or_else(|| ProjectionError::UnknownInteraction(interaction_id.clone()))?;
            if !matches!(interaction.state, InteractionState::Pending)
                || interaction.interaction.request_hash != *request_hash
            {
                return Err(ProjectionError::InteractionTerminalInvalid(
                    interaction_id.clone(),
                ));
            }
            interaction.state = InteractionState::Cancelled {
                cancelled_by: cancelled_by.clone(),
                cancelled_at: *cancelled_at,
            };
        }
        _ => {}
    }
    Ok(())
}

fn run_and_turn(envelope: &EventEnvelope) -> Result<(RunId, TurnId), ProjectionError> {
    let run_id = envelope
        .run_id
        .clone()
        .ok_or_else(|| ProjectionError::EventMissingRun(envelope.event_id.clone()))?;
    let turn_id = envelope
        .turn_id
        .clone()
        .ok_or_else(|| ProjectionError::EventMissingTurn(envelope.event_id.clone()))?;
    Ok((run_id, turn_id))
}

fn validate_global_positions(events: &[EventEnvelope]) -> Result<(), ProjectionError> {
    let mut expected = 1_u64;
    for event in events {
        if event.commit_position.get() != expected {
            return Err(ProjectionError::CommitPositionGap {
                expected,
                actual: event.commit_position.get(),
            });
        }
        expected = expected
            .checked_add(1)
            .ok_or(ProjectionError::CommitPositionOverflow)?;
    }
    Ok(())
}

fn hash_state(
    projection_version: u64,
    as_of_commit_position: Option<CommitPosition>,
    runs: &[RunView],
    messages: &[MessageView],
    artifacts: &[ArtifactView],
    interactions: &[InteractionView],
) -> Result<Sha256Digest, ProjectionError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct State<'a> {
        projection_version: u64,
        as_of_commit_position: Option<CommitPosition>,
        runs: &'a [RunView],
        messages: &'a [MessageView],
        artifacts: &'a [ArtifactView],
        interactions: &'a [InteractionView],
    }
    let bytes = serde_json::to_vec(&State {
        projection_version,
        as_of_commit_position,
        runs,
        messages,
        artifacts,
        interactions,
    })
    .map_err(ProjectionError::serialization)?;
    Ok(Sha256Digest::hash_bytes(&bytes))
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ProjectionError {
    #[error("projection commit position gap: expected {expected}, got {actual}")]
    CommitPositionGap { expected: u64, actual: u64 },
    #[error("projection commit position overflow")]
    CommitPositionOverflow,
    #[error("run {0} was started more than once")]
    DuplicateRun(RunId),
    #[error("run {0} is outside Thread scope")]
    RunOutsideThread(RunId),
    #[error("run {0} has no Turn")]
    RunMissingTurn(RunId),
    #[error("run {0} has no snapshot hash")]
    RunMissingSnapshot(RunId),
    #[error("message {0} was created more than once")]
    DuplicateMessage(MessageId),
    #[error("message {0} does not exist")]
    UnknownMessage(MessageId),
    #[error("message {message_id} expected delta {expected}, got {actual}")]
    MessageDeltaSequence {
        message_id: MessageId,
        expected: u64,
        actual: u64,
    },
    #[error("message {message_id} expected {expected} deltas, got {actual}")]
    MessageDeltaCount {
        message_id: MessageId,
        expected: u64,
        actual: u64,
    },
    #[error("message {0} has invalid stream metadata")]
    MessageStreamMetadataInvalid(MessageId),
    #[error("message {message_id} expected stream generation {expected:?}, got {actual}")]
    MessageStreamGeneration {
        message_id: MessageId,
        expected: Option<u64>,
        actual: u64,
    },
    #[error("message {0} delta hash chain is invalid")]
    MessageDeltaHashChain(MessageId),
    #[error(
        "message {message_id} expected delta range to start at {expected_start}, got {actual_start}..{actual_end}"
    )]
    MessageDeltaRange {
        message_id: MessageId,
        expected_start: u64,
        actual_start: u64,
        actual_end: u64,
    },
    #[error("message {0} end content does not match its durable deltas")]
    MessageEndContentMismatch(MessageId),
    #[error("message {0} abort state does not match its durable deltas")]
    MessageAbortStateMismatch(MessageId),
    #[error("message {0} already has a terminal event")]
    MessageAlreadyTerminal(MessageId),
    #[error("artifact {0} was sealed more than once")]
    DuplicateArtifact(ArtifactRef),
    #[error("artifact {0} does not exist")]
    UnknownArtifact(ArtifactRef),
    #[error("artifact {0} publication is inconsistent with its sealed state")]
    ArtifactPublicationInvalid(ArtifactRef),
    #[error("interaction {0} is outside Thread scope")]
    InteractionOutsideThread(InteractionId),
    #[error("interaction {0} has an invalid request")]
    InteractionRequestInvalid(InteractionId),
    #[error("interaction {0} does not exist")]
    UnknownInteraction(InteractionId),
    #[error("interaction {0} has an invalid terminal event")]
    InteractionTerminalInvalid(InteractionId),
    #[error("event {0} has no Run")]
    EventMissingRun(arcwise_contracts::EventId),
    #[error("event {0} has no Turn")]
    EventMissingTurn(arcwise_contracts::EventId),
    #[error("projection reducer failed: {0}")]
    Reducer(String),
    #[error("projection serialization failed: {0}")]
    Serialization(String),
    #[error("projection state hash does not match its content")]
    StateHashMismatch,
}

impl From<ReducerError> for ProjectionError {
    fn from(error: ReducerError) -> Self {
        Self::Reducer(error.to_string())
    }
}

impl ProjectionError {
    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}
