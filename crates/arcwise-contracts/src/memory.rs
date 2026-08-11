use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    ActorRef, CallRef, CommitPosition, ContextSegmentId, EventId, LineageNodeId,
    ModelContextSnapshotId, ModelInput, ModelToolRound, PayloadRef, ResourceRef, RunId, SchemaRef,
    SessionId, Sha256Digest, SourceRevisionRef, TextRange, ThreadContextKey, ThreadContextModelUse,
    ThreadContextProposalId, ThreadContextRecallId, ThreadContextRevisionRef,
    ThreadContextSnapshotRef, ThreadContextValue, ThreadContextValueKind, ThreadId, Timestamp,
    TurnId,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextProposalKind {
    ExtractedPut,
    ReflectionMerge,
    ReflectionReplace,
    ReflectionDelete,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextSafetyClassification {
    Safe,
    SecretDetected,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextOriginRef {
    pub source_revision_ref: SourceRevisionRef,
    pub source_content_hash: Sha256Digest,
    pub source_content_code_point_length: u64,
    pub source_range: TextRange,
    pub source_lineage_node_id: LineageNodeId,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextProposal {
    pub proposal_id: ThreadContextProposalId,
    pub kind: ThreadContextProposalKind,
    pub session_id: SessionId,
    pub thread_id: ThreadId,
    pub key: ThreadContextKey,
    pub schema_ref: SchemaRef,
    pub expected_revision: Option<u64>,
    pub value_kind: ThreadContextValueKind,
    pub value_payload_ref: Option<PayloadRef>,
    pub value_hash: Sha256Digest,
    pub value_code_point_length: u64,
    pub model_use: ThreadContextModelUse,
    #[serde(default)]
    pub origins: Vec<ThreadContextOriginRef>,
    #[serde(default)]
    pub evidence_refs: Vec<SourceRevisionRef>,
    pub extractor_resource_ref: ResourceRef,
    pub extractor_resource_hash: Sha256Digest,
    pub input_hash: Sha256Digest,
    pub safety: ThreadContextSafetyClassification,
    pub proposed_by: ActorRef,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateThreadContextProposalCommand {
    pub session_id: SessionId,
    pub kind: ThreadContextProposalKind,
    pub key: ThreadContextKey,
    pub schema_ref: SchemaRef,
    pub expected_revision: Option<u64>,
    pub proposed_value: ThreadContextValue,
    pub model_use: ThreadContextModelUse,
    pub origin_source_revision_ref: SourceRevisionRef,
    pub origin_range: TextRange,
    #[serde(default)]
    pub evidence_refs: Vec<SourceRevisionRef>,
    pub extractor_resource_ref: ResourceRef,
    pub extractor_resource_hash: Sha256Digest,
    pub proposed_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptThreadContextProposalCommand {
    pub session_id: SessionId,
    pub proposal_id: ThreadContextProposalId,
    pub accepted_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectThreadContextProposalCommand {
    pub session_id: SessionId,
    pub proposal_id: ThreadContextProposalId,
    pub reason_code: String,
    pub rejected_by: ActorRef,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextIndexReadiness {
    Ready,
    Lagging,
    Rebuilding,
    Failed,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextIndexStatus {
    pub target_commit_position: Option<CommitPosition>,
    pub applied_commit_position: Option<CommitPosition>,
    pub readiness: ThreadContextIndexReadiness,
    pub complete: bool,
    pub projection_version: u64,
    pub tokenizer_version: u64,
    pub state_hash: Sha256Digest,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextRecallRequirement {
    Required,
    Optional,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextRecallCandidate {
    pub revision_ref: ThreadContextRevisionRef,
    pub value_hash: Sha256Digest,
    pub rank: u64,
    pub score_micros: u64,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ThreadContextRecallDisposition {
    Adopted,
    Omitted { reason_code: String },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextRecallDecision {
    pub candidate: ThreadContextRecallCandidate,
    pub disposition: ThreadContextRecallDisposition,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextRecallRecord {
    pub recall_id: ThreadContextRecallId,
    pub session_id: SessionId,
    pub thread_id: ThreadId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub query_hash: Sha256Digest,
    pub principal: ActorRef,
    pub allowed_namespaces: Vec<String>,
    pub requirement: ThreadContextRecallRequirement,
    pub top_k: u64,
    pub ranking_policy_ref: ResourceRef,
    pub ranking_policy_hash: Sha256Digest,
    pub index_status: ThreadContextIndexStatus,
    pub decisions: Vec<ThreadContextRecallDecision>,
    pub created_at: Timestamp,
    pub record_hash: Sha256Digest,
}

impl ThreadContextRecallRecord {
    pub fn finalize_hash(&mut self) -> Result<(), serde_json::Error> {
        self.record_hash = self.compute_hash()?;
        Ok(())
    }

    pub fn validate_hash(&self) -> Result<(), MemoryContractError> {
        let expected = self
            .compute_hash()
            .map_err(|error| MemoryContractError::Serialization(error.to_string()))?;
        if expected != self.record_hash {
            return Err(MemoryContractError::HashMismatch);
        }
        Ok(())
    }

    fn compute_hash(&self) -> Result<Sha256Digest, serde_json::Error> {
        let mut copy = self.clone();
        copy.record_hash = Sha256Digest::hash_bytes(b"pending");
        serde_json::to_vec(&copy).map(|bytes| Sha256Digest::hash_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallThreadContextCommand {
    pub session_id: SessionId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub query: String,
    pub principal: ActorRef,
    pub allowed_namespaces: Vec<String>,
    pub requirement: ThreadContextRecallRequirement,
    pub top_k: u64,
    pub ranking_policy_ref: ResourceRef,
    pub ranking_policy_hash: Sha256Digest,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextRequirement {
    RequiredExact,
    RequiredCompressible,
    Optional,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContextDisposition {
    IncludedExact,
    IncludedSummary { summary_payload_ref: PayloadRef },
    OmittedOptional { reason_code: String },
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextSegmentKind {
    ThreadContext,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextSegment {
    pub segment_id: ContextSegmentId,
    pub kind: ContextSegmentKind,
    pub requirement: ContextRequirement,
    pub context_revision_ref: ThreadContextRevisionRef,
    pub input_hash: Sha256Digest,
    pub rendered_part_ref: Option<PayloadRef>,
    pub rendered_part_hash: Option<Sha256Digest>,
    pub estimated_tokens: u64,
    pub disposition: ContextDisposition,
    pub lineage_node_id: Option<LineageNodeId>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextSnapshot {
    pub snapshot_id: ModelContextSnapshotId,
    pub model_call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub run_snapshot_hash: Sha256Digest,
    pub thread_context_snapshot_ref: Option<ThreadContextSnapshotRef>,
    pub recall_id: Option<ThreadContextRecallId>,
    pub assembly_policy_ref: ResourceRef,
    pub assembly_policy_hash: Sha256Digest,
    pub token_estimator_ref: ResourceRef,
    pub token_estimator_hash: Sha256Digest,
    pub token_budget: u64,
    pub ordered_segments: Vec<ModelContextSegment>,
    pub included_token_total: u64,
    pub provider_request_hash: Sha256Digest,
    pub snapshot_hash: Sha256Digest,
    pub created_by_event_id: EventId,
}

impl ModelContextSnapshot {
    pub fn finalize_hash(&mut self) -> Result<(), serde_json::Error> {
        self.snapshot_hash = self.compute_hash()?;
        Ok(())
    }

    pub fn validate_hash(&self) -> Result<(), MemoryContractError> {
        let expected = self
            .compute_hash()
            .map_err(|error| MemoryContractError::Serialization(error.to_string()))?;
        if expected != self.snapshot_hash {
            return Err(MemoryContractError::HashMismatch);
        }
        Ok(())
    }

    fn compute_hash(&self) -> Result<Sha256Digest, serde_json::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct StableSegment<'a> {
            kind: ContextSegmentKind,
            requirement: ContextRequirement,
            context_revision_ref: &'a ThreadContextRevisionRef,
            input_hash: &'a Sha256Digest,
            rendered_part_ref: &'a Option<PayloadRef>,
            rendered_part_hash: &'a Option<Sha256Digest>,
            estimated_tokens: u64,
            disposition: &'a ContextDisposition,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct HashInput<'a> {
            model_call_ref: &'a CallRef,
            run_id: &'a RunId,
            turn_id: &'a TurnId,
            run_snapshot_hash: &'a Sha256Digest,
            thread_context_snapshot_ref: &'a Option<ThreadContextSnapshotRef>,
            recall_id: &'a Option<ThreadContextRecallId>,
            assembly_policy_ref: &'a ResourceRef,
            assembly_policy_hash: &'a Sha256Digest,
            token_estimator_ref: &'a ResourceRef,
            token_estimator_hash: &'a Sha256Digest,
            token_budget: u64,
            ordered_segments: Vec<StableSegment<'a>>,
            included_token_total: u64,
            provider_request_hash: &'a Sha256Digest,
        }

        let ordered_segments = self
            .ordered_segments
            .iter()
            .map(|segment| StableSegment {
                kind: segment.kind,
                requirement: segment.requirement,
                context_revision_ref: &segment.context_revision_ref,
                input_hash: &segment.input_hash,
                rendered_part_ref: &segment.rendered_part_ref,
                rendered_part_hash: &segment.rendered_part_hash,
                estimated_tokens: segment.estimated_tokens,
                disposition: &segment.disposition,
            })
            .collect();
        serde_json::to_vec(&HashInput {
            model_call_ref: &self.model_call_ref,
            run_id: &self.run_id,
            turn_id: &self.turn_id,
            run_snapshot_hash: &self.run_snapshot_hash,
            thread_context_snapshot_ref: &self.thread_context_snapshot_ref,
            recall_id: &self.recall_id,
            assembly_policy_ref: &self.assembly_policy_ref,
            assembly_policy_hash: &self.assembly_policy_hash,
            token_estimator_ref: &self.token_estimator_ref,
            token_estimator_hash: &self.token_estimator_hash,
            token_budget: self.token_budget,
            ordered_segments,
            included_token_total: self.included_token_total,
            provider_request_hash: &self.provider_request_hash,
        })
        .map(|bytes| Sha256Digest::hash_bytes(&bytes))
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssembleRecalledModelContextCommand {
    pub session_id: SessionId,
    pub recall_id: ThreadContextRecallId,
    pub model_call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub run_snapshot_hash: Sha256Digest,
    pub assembly_policy_ref: ResourceRef,
    pub assembly_policy_hash: Sha256Digest,
    pub token_estimator_ref: ResourceRef,
    pub token_estimator_hash: Sha256Digest,
    pub token_budget: u64,
    pub inputs: Vec<ModelInput>,
    #[serde(default)]
    pub tool_rounds: Vec<ModelToolRound>,
    pub assembled_by: ActorRef,
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryContractError {
    #[error("memory contract serialization failed: {0}")]
    Serialization(String),
    #[error("memory contract hash does not match its content")]
    HashMismatch,
}
