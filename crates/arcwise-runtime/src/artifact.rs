use std::collections::BTreeMap;

use arcwise_contracts::{
    ArtifactAudience, ArtifactRef, ArtifactRole, ArtifactStatus, DomainEvent, EventEnvelope,
    EventScope, LineageNodeId, PayloadRef, RunId, SerializedError, Sha256Digest, TraceEventId,
    TurnId,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRejection {
    pub candidate_hash: Sha256Digest,
    pub error: SerializedError,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub artifact_ref: ArtifactRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub role: ArtifactRole,
    pub audience: ArtifactAudience,
    pub payload_ref: Option<PayloadRef>,
    pub media_type: Option<String>,
    pub byte_length: Option<u64>,
    pub content_hash: Sha256Digest,
    pub lineage_node_id: LineageNodeId,
    pub producer_trace_event_id: Option<TraceEventId>,
    pub status: ArtifactStatus,
    pub rejection: Option<ArtifactRejection>,
    pub superseded_by: Option<ArtifactRef>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ArtifactState {
    artifacts: BTreeMap<ArtifactRef, ArtifactView>,
}

impl ArtifactState {
    pub(crate) fn apply_event_batch(
        &mut self,
        events: &[EventEnvelope],
        allow_legacy_events: bool,
    ) -> Result<(), ArtifactError> {
        let mut staged = self.clone();
        for event in events {
            staged.fold(event, allow_legacy_events)?;
        }
        *self = staged;
        Ok(())
    }

    pub(crate) fn into_views(self) -> Vec<ArtifactView> {
        self.artifacts.into_values().collect()
    }

    fn fold(
        &mut self,
        envelope: &EventEnvelope,
        allow_legacy_events: bool,
    ) -> Result<(), ArtifactError> {
        match &envelope.event {
            DomainEvent::ArtifactSealed {
                artifact_ref,
                role,
                audience,
                payload_ref,
                media_type,
                byte_length,
                content_hash,
                lineage_node_id,
                producer_trace_event_id,
            } => {
                let (run_id, turn_id) = artifact_run_and_turn(envelope, artifact_ref)?;
                validate_sealed_metadata(
                    envelope,
                    artifact_ref,
                    payload_ref.as_ref(),
                    media_type.as_deref(),
                    *byte_length,
                    producer_trace_event_id.as_ref(),
                    allow_legacy_events,
                )?;
                if self
                    .artifacts
                    .insert(
                        artifact_ref.clone(),
                        ArtifactView {
                            artifact_ref: artifact_ref.clone(),
                            run_id,
                            turn_id,
                            role: *role,
                            audience: *audience,
                            payload_ref: payload_ref.clone(),
                            media_type: media_type.clone(),
                            byte_length: *byte_length,
                            content_hash: content_hash.clone(),
                            lineage_node_id: lineage_node_id.clone(),
                            producer_trace_event_id: producer_trace_event_id.clone(),
                            status: ArtifactStatus::Sealed,
                            rejection: None,
                            superseded_by: None,
                        },
                    )
                    .is_some()
                {
                    return Err(ArtifactError::DuplicateArtifact(artifact_ref.clone()));
                }
            }
            DomainEvent::ArtifactValidationStarted { artifact_ref } => {
                let artifact = self.artifact_for_event(envelope, artifact_ref)?;
                transition(artifact, ArtifactStatus::Sealed, ArtifactStatus::Validating)?;
            }
            DomainEvent::ArtifactValidated { artifact_ref } => {
                let artifact = self.artifact_for_event(envelope, artifact_ref)?;
                let expected = if artifact.payload_ref.is_none() {
                    ArtifactStatus::Sealed
                } else {
                    ArtifactStatus::Validating
                };
                transition(artifact, expected, ArtifactStatus::Validated)?;
            }
            DomainEvent::ArtifactPublished {
                artifact_ref,
                content_hash,
            } => {
                let artifact = self.artifact_for_event(envelope, artifact_ref)?;
                if artifact.status != ArtifactStatus::Validated {
                    return Err(ArtifactError::InvalidTransition {
                        artifact_ref: artifact_ref.clone(),
                        from: artifact.status,
                        to: ArtifactStatus::Published,
                    });
                }
                if artifact.role != ArtifactRole::Deliverable {
                    return Err(ArtifactError::PublicationRequiresDeliverable(
                        artifact_ref.clone(),
                    ));
                }
                if artifact.audience != ArtifactAudience::User {
                    return Err(ArtifactError::PublicationRequiresUserAudience(
                        artifact_ref.clone(),
                    ));
                }
                if &artifact.content_hash != content_hash {
                    return Err(ArtifactError::ContentHashMismatch(artifact_ref.clone()));
                }
                artifact.status = ArtifactStatus::Published;
            }
            DomainEvent::ArtifactRejected {
                artifact_ref,
                candidate_hash,
                error,
            } => {
                let artifact = self.artifact_for_event(envelope, artifact_ref)?;
                if artifact.status != ArtifactStatus::Validating {
                    return Err(ArtifactError::InvalidTransition {
                        artifact_ref: artifact_ref.clone(),
                        from: artifact.status,
                        to: ArtifactStatus::Rejected,
                    });
                }
                if &artifact.content_hash != candidate_hash {
                    return Err(ArtifactError::ContentHashMismatch(artifact_ref.clone()));
                }
                artifact.status = ArtifactStatus::Rejected;
                artifact.rejection = Some(ArtifactRejection {
                    candidate_hash: candidate_hash.clone(),
                    error: error.clone(),
                });
            }
            DomainEvent::ArtifactSuperseded {
                artifact_ref,
                superseded_by,
            } => {
                if artifact_ref == superseded_by {
                    return Err(ArtifactError::SelfSupersession(artifact_ref.clone()));
                }
                let replacement = self
                    .artifacts
                    .get(superseded_by)
                    .ok_or_else(|| ArtifactError::UnknownArtifact(superseded_by.clone()))?;
                if replacement.status != ArtifactStatus::Published {
                    return Err(ArtifactError::SupersedingArtifactNotPublished(
                        superseded_by.clone(),
                    ));
                }
                let artifact = self.artifact_for_event(envelope, artifact_ref)?;
                transition(
                    artifact,
                    ArtifactStatus::Published,
                    ArtifactStatus::Superseded,
                )?;
                artifact.superseded_by = Some(superseded_by.clone());
            }
            _ => {}
        }
        Ok(())
    }

    fn artifact_for_event(
        &mut self,
        envelope: &EventEnvelope,
        artifact_ref: &ArtifactRef,
    ) -> Result<&mut ArtifactView, ArtifactError> {
        let (run_id, turn_id) = artifact_run_and_turn(envelope, artifact_ref)?;
        let artifact = self
            .artifacts
            .get_mut(artifact_ref)
            .ok_or_else(|| ArtifactError::UnknownArtifact(artifact_ref.clone()))?;
        if artifact.run_id != run_id || artifact.turn_id != turn_id {
            return Err(ArtifactError::OwnerMismatch(artifact_ref.clone()));
        }
        Ok(artifact)
    }
}

fn artifact_run_and_turn(
    envelope: &EventEnvelope,
    artifact_ref: &ArtifactRef,
) -> Result<(RunId, TurnId), ArtifactError> {
    if !matches!(envelope.scope, EventScope::Thread(_)) {
        return Err(ArtifactError::OutsideThread(artifact_ref.clone()));
    }
    let run_id = envelope
        .run_id
        .clone()
        .ok_or_else(|| ArtifactError::MissingRun(artifact_ref.clone()))?;
    let turn_id = envelope
        .turn_id
        .clone()
        .ok_or_else(|| ArtifactError::MissingTurn(artifact_ref.clone()))?;
    Ok((run_id, turn_id))
}

fn validate_sealed_metadata(
    envelope: &EventEnvelope,
    artifact_ref: &ArtifactRef,
    payload_ref: Option<&PayloadRef>,
    media_type: Option<&str>,
    byte_length: Option<u64>,
    producer_trace_event_id: Option<&TraceEventId>,
    allow_legacy_events: bool,
) -> Result<(), ArtifactError> {
    let legacy = payload_ref.is_none()
        && media_type.is_none()
        && byte_length.is_none()
        && producer_trace_event_id.is_none();
    if legacy {
        return if allow_legacy_events {
            Ok(())
        } else {
            Err(ArtifactError::LegacyEventNotAllowed(artifact_ref.clone()))
        };
    }
    let (Some(payload_ref), Some(media_type), Some(byte_length), Some(_)) = (
        payload_ref,
        media_type,
        byte_length,
        producer_trace_event_id,
    ) else {
        return Err(ArtifactError::SealedMetadataIncomplete(
            artifact_ref.clone(),
        ));
    };
    if media_type.is_empty() || byte_length == 0 {
        return Err(ArtifactError::SealedMetadataInvalid(artifact_ref.clone()));
    }
    if envelope
        .payload_refs
        .iter()
        .filter(|candidate| *candidate == payload_ref)
        .count()
        != 1
    {
        return Err(ArtifactError::PayloadReferenceMissing(artifact_ref.clone()));
    }
    Ok(())
}

fn transition(
    artifact: &mut ArtifactView,
    expected: ArtifactStatus,
    next: ArtifactStatus,
) -> Result<(), ArtifactError> {
    if artifact.status != expected {
        return Err(ArtifactError::InvalidTransition {
            artifact_ref: artifact.artifact_ref.clone(),
            from: artifact.status,
            to: next,
        });
    }
    artifact.status = next;
    Ok(())
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ArtifactError {
    #[error("artifact {0} was sealed more than once")]
    DuplicateArtifact(ArtifactRef),
    #[error("artifact {0} does not exist")]
    UnknownArtifact(ArtifactRef),
    #[error("artifact {0} is outside Thread scope")]
    OutsideThread(ArtifactRef),
    #[error("artifact {0} has no Run")]
    MissingRun(ArtifactRef),
    #[error("artifact {0} has no Turn")]
    MissingTurn(ArtifactRef),
    #[error("artifact {0} lifecycle event changed its owning Run or Turn")]
    OwnerMismatch(ArtifactRef),
    #[error("artifact {0} sealed metadata is incomplete")]
    SealedMetadataIncomplete(ArtifactRef),
    #[error("artifact {0} cannot use the Phase 0 compatibility format in a new commit")]
    LegacyEventNotAllowed(ArtifactRef),
    #[error("artifact {0} sealed metadata is invalid")]
    SealedMetadataInvalid(ArtifactRef),
    #[error("artifact {0} sealed payload is not referenced exactly once by its event")]
    PayloadReferenceMissing(ArtifactRef),
    #[error("artifact {artifact_ref} references unknown payload {payload_ref}")]
    PayloadDescriptorUnknown {
        artifact_ref: ArtifactRef,
        payload_ref: PayloadRef,
    },
    #[error("artifact {artifact_ref} payload {payload_ref} is not registered for Artifact use")]
    PayloadPurposeMismatch {
        artifact_ref: ArtifactRef,
        payload_ref: PayloadRef,
    },
    #[error("artifact {artifact_ref} metadata does not match payload {payload_ref}")]
    PayloadDescriptorMismatch {
        artifact_ref: ArtifactRef,
        payload_ref: PayloadRef,
    },
    #[error("artifact {artifact_ref} cannot transition from {from:?} to {to:?}")]
    InvalidTransition {
        artifact_ref: ArtifactRef,
        from: ArtifactStatus,
        to: ArtifactStatus,
    },
    #[error("artifact {0} must be a deliverable before publication")]
    PublicationRequiresDeliverable(ArtifactRef),
    #[error("artifact {0} must have user audience before publication")]
    PublicationRequiresUserAudience(ArtifactRef),
    #[error("artifact {0} lifecycle content hash does not match its sealed revision")]
    ContentHashMismatch(ArtifactRef),
    #[error("artifact {0} cannot supersede itself")]
    SelfSupersession(ArtifactRef),
    #[error("replacement artifact {0} is not published")]
    SupersedingArtifactNotPublished(ArtifactRef),
}
