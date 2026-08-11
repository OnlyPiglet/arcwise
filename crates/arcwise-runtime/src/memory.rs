use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{Arc, Mutex},
};

use arcwise_contracts::{
    AcceptThreadContextProposalCommand, AssembleRecalledModelContextCommand, CommandEnvelope,
    CommitPosition, ContextDisposition, ContextRequirement, ContextSegmentId, ContextSegmentKind,
    CreateThreadContextProposalCommand, DerivationEdge, DerivationEdgeId, DerivationRelation,
    DomainEvent, EventId, EventScope, LineageMapping, LineageNode, LineageNodeId, LineageNodeKind,
    LineageSelector, ModelContextSegment, ModelContextSnapshot, ModelContextSnapshotId, ModelInput,
    ModelInputRole, ModelRequest, ModelToolRound, PayloadPurpose, RecallThreadContextCommand,
    RejectThreadContextProposalCommand, ResourceRef, Sha256Digest, SourceRevisionRef, TextRange,
    ThreadContextCapability, ThreadContextEntry, ThreadContextIndexReadiness,
    ThreadContextIndexStatus, ThreadContextModelUse, ThreadContextMutationReceipt,
    ThreadContextOriginRef, ThreadContextProposal, ThreadContextProposalId,
    ThreadContextProposalKind, ThreadContextRecallCandidate, ThreadContextRecallDecision,
    ThreadContextRecallDisposition, ThreadContextRecallRecord, ThreadContextRecallRequirement,
    ThreadContextRevisionRef, ThreadContextSafetyClassification, ThreadContextValue,
    ThreadContextValueKind, ThreadId, TraceEventId, TraceRef,
};
use serde::Serialize;
use thiserror::Error;

use crate::{
    CONTEXT_MEDIA_TYPE, EventProposal, KeyStore, PayloadStoreError, ProtectedPayloadStore,
    SqliteLedger, ThreadContextError, ThreadContextRuntime, actor_principal, command_thread_id,
    contains_secret, current_timestamp, ensure_expected_revision, next_revision,
    validate_secure_reference,
};

const CONTEXT_INDEX_PROJECTION_VERSION: u64 = 1;
const CONTEXT_INDEX_TOKENIZER_VERSION: u64 = 1;

#[derive(Clone)]
pub struct ThreadContextIndexKey([u8; 32]);

impl ThreadContextIndexKey {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

#[derive(Clone, Debug, Default)]
struct CanonicalMemoryState {
    sources: BTreeMap<SourceRevisionRef, (Sha256Digest, u64)>,
    source_nodes: BTreeMap<SourceRevisionRef, LineageNodeId>,
    proposals: BTreeMap<ThreadContextProposalId, ThreadContextProposal>,
    proposal_terminals: BTreeSet<ThreadContextProposalId>,
    namespace_authorizations: BTreeSet<(arcwise_contracts::SessionId, String, String)>,
    context_revisions: BTreeMap<ThreadContextRevisionRef, ThreadContextEntry>,
    accepted_proposals: BTreeMap<ThreadContextProposalId, ThreadContextRevisionRef>,
    recalls: BTreeMap<arcwise_contracts::ThreadContextRecallId, ThreadContextRecallRecord>,
    failed_recalls: BTreeSet<arcwise_contracts::ThreadContextRecallId>,
    model_contexts: BTreeMap<ModelContextSnapshotId, ModelContextSnapshot>,
    started_model_contexts: BTreeSet<ModelContextSnapshotId>,
    lineage_nodes: BTreeSet<LineageNodeId>,
}

#[derive(Clone, Debug)]
struct MemoryBoundary {
    sources: BTreeSet<SourceRevisionRef>,
    source_nodes: BTreeSet<LineageNodeId>,
    proposals: BTreeSet<ThreadContextProposalId>,
    context_revisions: BTreeSet<ThreadContextRevisionRef>,
    recalls: BTreeSet<arcwise_contracts::ThreadContextRecallId>,
}

impl CanonicalMemoryState {
    fn boundary(&self) -> MemoryBoundary {
        MemoryBoundary {
            sources: self.sources.keys().cloned().collect(),
            source_nodes: self.lineage_nodes.clone(),
            proposals: self.proposals.keys().cloned().collect(),
            context_revisions: self.context_revisions.keys().cloned().collect(),
            recalls: self.recalls.keys().cloned().collect(),
        }
    }

    fn apply(
        &mut self,
        envelope: &arcwise_contracts::EventEnvelope,
        boundary: Option<&MemoryBoundary>,
    ) -> Result<(), MemoryValidationError> {
        match &envelope.event {
            DomainEvent::SourceCaptured {
                source_revision_ref,
                content_hash,
                content_code_point_length,
                ..
            } => {
                if self
                    .sources
                    .insert(
                        source_revision_ref.clone(),
                        (content_hash.clone(), *content_code_point_length),
                    )
                    .is_some()
                {
                    return Err(MemoryValidationError::SourceDuplicate(
                        source_revision_ref.clone(),
                    ));
                }
            }
            DomainEvent::LineageNodeCreated(node) => {
                self.lineage_nodes.insert(node.node_id.clone());
                if node.kind == LineageNodeKind::CapturedSource {
                    let source_ref = SourceRevisionRef::parse(node.subject_ref.as_str())
                        .map_err(|_| MemoryValidationError::SourceNodeSubjectInvalid)?;
                    self.source_nodes.insert(source_ref, node.node_id.clone());
                }
            }
            DomainEvent::ThreadContextProposalCreated { proposal } => {
                let thread_id = memory_thread_scope(envelope)?;
                if &proposal.thread_id != thread_id
                    || proposal.origins.is_empty()
                    || proposal.safety != ThreadContextSafetyClassification::Safe
                    || proposal.value_payload_ref.is_none()
                {
                    return Err(MemoryValidationError::ProposalInvalid(
                        proposal.proposal_id.clone(),
                    ));
                }
                proposal.key.validate().map_err(|_| {
                    MemoryValidationError::ProposalInvalid(proposal.proposal_id.clone())
                })?;
                for origin in &proposal.origins {
                    origin
                        .source_range
                        .validate(origin.source_content_code_point_length)
                        .map_err(|_| {
                            MemoryValidationError::ProposalOriginInvalid(
                                proposal.proposal_id.clone(),
                            )
                        })?;
                    let source =
                        self.sources
                            .get(&origin.source_revision_ref)
                            .ok_or_else(|| {
                                MemoryValidationError::ProposalOriginUnknown(
                                    proposal.proposal_id.clone(),
                                )
                            })?;
                    if source
                        != &(
                            origin.source_content_hash.clone(),
                            origin.source_content_code_point_length,
                        )
                        || self.source_nodes.get(&origin.source_revision_ref)
                            != Some(&origin.source_lineage_node_id)
                    {
                        return Err(MemoryValidationError::ProposalOriginInvalid(
                            proposal.proposal_id.clone(),
                        ));
                    }
                    if let Some(boundary) = boundary
                        && (!boundary.sources.contains(&origin.source_revision_ref)
                            || !boundary
                                .source_nodes
                                .contains(&origin.source_lineage_node_id))
                    {
                        return Err(MemoryValidationError::ProposalOriginNotCommitted(
                            proposal.proposal_id.clone(),
                        ));
                    }
                }
                if self
                    .proposals
                    .insert(proposal.proposal_id.clone(), proposal.clone())
                    .is_some()
                {
                    return Err(MemoryValidationError::ProposalDuplicate(
                        proposal.proposal_id.clone(),
                    ));
                }
            }
            DomainEvent::ThreadContextWritten { entry } => {
                if let Some(proposal_id) = &entry.proposal_id {
                    let proposal = self.proposals.get(proposal_id).ok_or_else(|| {
                        MemoryValidationError::ProposalUnknown(proposal_id.clone())
                    })?;
                    if let Some(boundary) = boundary
                        && !boundary.proposals.contains(proposal_id)
                    {
                        return Err(MemoryValidationError::ProposalNotCommitted(
                            proposal_id.clone(),
                        ));
                    }
                    if proposal.session_id != entry.session_id
                        || proposal.key != entry.logical_key()
                        || proposal.schema_ref != entry.schema_ref
                        || proposal.value_kind != entry.value_kind
                        || proposal.value_payload_ref != entry.value_payload_ref
                        || proposal.value_hash != entry.value_hash
                        || proposal.model_use != entry.model_use
                        || proposal.evidence_refs != entry.evidence_refs
                        || entry.lineage_node_id.is_none()
                    {
                        return Err(MemoryValidationError::ProposalRevisionMismatch(
                            proposal_id.clone(),
                        ));
                    }
                }
                if self
                    .context_revisions
                    .insert(entry.revision_ref.clone(), entry.clone())
                    .is_some()
                {
                    return Err(MemoryValidationError::ContextRevisionDuplicate(
                        entry.revision_ref.clone(),
                    ));
                }
            }
            DomainEvent::ThreadContextProposalAccepted {
                proposal_id,
                revision_ref,
                ..
            } => {
                if !self.proposals.contains_key(proposal_id)
                    || !self.context_revisions.contains_key(revision_ref)
                    || self.proposal_terminals.contains(proposal_id)
                    || self
                        .context_revisions
                        .get(revision_ref)
                        .and_then(|entry| entry.proposal_id.as_ref())
                        != Some(proposal_id)
                {
                    return Err(MemoryValidationError::ProposalAcceptanceInvalid(
                        proposal_id.clone(),
                    ));
                }
                if let Some(boundary) = boundary
                    && !boundary.proposals.contains(proposal_id)
                {
                    return Err(MemoryValidationError::ProposalNotCommitted(
                        proposal_id.clone(),
                    ));
                }
                self.proposal_terminals.insert(proposal_id.clone());
                self.accepted_proposals
                    .insert(proposal_id.clone(), revision_ref.clone());
            }
            DomainEvent::ThreadContextProposalRejected { proposal_id, .. } => {
                if !self.proposals.contains_key(proposal_id)
                    || self.proposal_terminals.contains(proposal_id)
                {
                    return Err(MemoryValidationError::ProposalRejectionInvalid(
                        proposal_id.clone(),
                    ));
                }
                if let Some(boundary) = boundary
                    && !boundary.proposals.contains(proposal_id)
                {
                    return Err(MemoryValidationError::ProposalNotCommitted(
                        proposal_id.clone(),
                    ));
                }
                self.proposal_terminals.insert(proposal_id.clone());
            }
            DomainEvent::ThreadContextNamespaceAuthorized {
                session_id,
                actor,
                namespace,
                proposal_id,
                authorized_by,
            } => {
                let proposal = self
                    .proposals
                    .get(proposal_id)
                    .ok_or_else(|| MemoryValidationError::ProposalUnknown(proposal_id.clone()))?;
                if !matches!(authorized_by, arcwise_contracts::ActorRef::User { .. })
                    || !self.accepted_proposals.contains_key(proposal_id)
                    || &proposal.session_id != session_id
                    || &proposal.proposed_by != actor
                    || &proposal.key.namespace != namespace
                {
                    return Err(MemoryValidationError::NamespaceAuthorizationInvalid(
                        proposal_id.clone(),
                    ));
                }
                let actor_key = serde_json::to_string(actor).map_err(|_| {
                    MemoryValidationError::NamespaceAuthorizationInvalid(proposal_id.clone())
                })?;
                self.namespace_authorizations.insert((
                    session_id.clone(),
                    actor_key,
                    namespace.clone(),
                ));
            }
            DomainEvent::ThreadContextRecallCompleted { record } => {
                let thread_id = memory_thread_scope(envelope)?;
                record.validate_hash().map_err(|_| {
                    MemoryValidationError::RecallHashInvalid(record.recall_id.clone())
                })?;
                if &record.thread_id != thread_id
                    || envelope.run_id.as_ref() != Some(&record.run_id)
                    || envelope.turn_id.as_ref() != Some(&record.turn_id)
                    || record.top_k == 0
                {
                    return Err(MemoryValidationError::RecallInvalid(
                        record.recall_id.clone(),
                    ));
                }
                let mut revisions = BTreeSet::new();
                for (index, decision) in record.decisions.iter().enumerate() {
                    let expected_rank = u64::try_from(index)
                        .map_err(|_| {
                            MemoryValidationError::RecallInvalid(record.recall_id.clone())
                        })?
                        .saturating_add(1);
                    if decision.candidate.rank != expected_rank
                        || !revisions.insert(decision.candidate.revision_ref.clone())
                        || !self
                            .context_revisions
                            .contains_key(&decision.candidate.revision_ref)
                    {
                        return Err(MemoryValidationError::RecallCandidateInvalid(
                            record.recall_id.clone(),
                        ));
                    }
                    if let Some(boundary) = boundary
                        && !boundary
                            .context_revisions
                            .contains(&decision.candidate.revision_ref)
                    {
                        return Err(MemoryValidationError::RecallCandidateNotCommitted(
                            record.recall_id.clone(),
                        ));
                    }
                    if matches!(
                        decision.disposition,
                        ThreadContextRecallDisposition::Adopted
                    ) && !record.index_status.complete
                    {
                        return Err(MemoryValidationError::IncompleteRecallAdopted(
                            record.recall_id.clone(),
                        ));
                    }
                }
                if self
                    .recalls
                    .insert(record.recall_id.clone(), record.clone())
                    .is_some()
                {
                    return Err(MemoryValidationError::RecallDuplicate(
                        record.recall_id.clone(),
                    ));
                }
            }
            DomainEvent::ThreadContextRecallFailed { recall_id, .. } => {
                if !self.recalls.contains_key(recall_id)
                    || !self.failed_recalls.insert(recall_id.clone())
                {
                    return Err(MemoryValidationError::RecallFailureInvalid(
                        recall_id.clone(),
                    ));
                }
            }
            DomainEvent::ModelContextAssembled { snapshot } => {
                let thread_id = memory_thread_scope(envelope)?;
                snapshot.validate_hash().map_err(|_| {
                    MemoryValidationError::ModelContextHashInvalid(snapshot.snapshot_id.clone())
                })?;
                if envelope.run_id.as_ref() != Some(&snapshot.run_id)
                    || envelope.turn_id.as_ref() != Some(&snapshot.turn_id)
                    || snapshot.created_by_event_id != envelope.event_id
                {
                    return Err(MemoryValidationError::ModelContextInvalid(
                        snapshot.snapshot_id.clone(),
                    ));
                }
                let adopted = match (
                    snapshot.recall_id.as_ref(),
                    snapshot.thread_context_snapshot_ref.as_ref(),
                ) {
                    (Some(recall_id), Some(context_snapshot_ref)) => {
                        let recall = self.recalls.get(recall_id).ok_or_else(|| {
                            MemoryValidationError::RecallUnknown(recall_id.clone())
                        })?;
                        if let Some(boundary) = boundary
                            && !boundary.recalls.contains(recall_id)
                        {
                            return Err(MemoryValidationError::RecallNotCommitted(
                                recall_id.clone(),
                            ));
                        }
                        if self.failed_recalls.contains(recall_id)
                            || &context_snapshot_ref.thread_id != thread_id
                            || snapshot.run_id != recall.run_id
                            || snapshot.turn_id != recall.turn_id
                        {
                            return Err(MemoryValidationError::ModelContextInvalid(
                                snapshot.snapshot_id.clone(),
                            ));
                        }
                        recall
                            .decisions
                            .iter()
                            .filter(|decision| {
                                matches!(
                                    decision.disposition,
                                    ThreadContextRecallDisposition::Adopted
                                )
                            })
                            .map(|decision| decision.candidate.revision_ref.clone())
                            .collect::<Vec<_>>()
                    }
                    (None, None) if snapshot.ordered_segments.is_empty() => Vec::new(),
                    _ => {
                        return Err(MemoryValidationError::ModelContextInvalid(
                            snapshot.snapshot_id.clone(),
                        ));
                    }
                };
                let segment_revisions = snapshot
                    .ordered_segments
                    .iter()
                    .map(|segment| segment.context_revision_ref.clone())
                    .collect::<Vec<_>>();
                let token_total = snapshot
                    .ordered_segments
                    .iter()
                    .try_fold(0_u64, |total, segment| {
                        total.checked_add(segment.estimated_tokens)
                    })
                    .ok_or_else(|| {
                        MemoryValidationError::ModelContextInvalid(snapshot.snapshot_id.clone())
                    })?;
                if adopted != segment_revisions
                    || token_total != snapshot.included_token_total
                    || token_total > snapshot.token_budget
                    || snapshot.ordered_segments.iter().any(|segment| {
                        !matches!(segment.disposition, ContextDisposition::IncludedExact)
                            || segment.rendered_part_ref.is_none()
                            || segment.rendered_part_hash.as_ref() != Some(&segment.input_hash)
                            || segment
                                .lineage_node_id
                                .as_ref()
                                .is_none_or(|node_id| !self.lineage_nodes.contains(node_id))
                    })
                {
                    return Err(MemoryValidationError::ModelContextInvalid(
                        snapshot.snapshot_id.clone(),
                    ));
                }
                if self
                    .model_contexts
                    .insert(snapshot.snapshot_id.clone(), snapshot.clone())
                    .is_some()
                {
                    return Err(MemoryValidationError::ModelContextDuplicate(
                        snapshot.snapshot_id.clone(),
                    ));
                }
            }
            DomainEvent::ModelCallStarted {
                call_ref,
                model_context_snapshot_id,
                model_context_snapshot_hash,
            } => {
                let snapshot = self
                    .model_contexts
                    .get(model_context_snapshot_id)
                    .ok_or_else(|| {
                        MemoryValidationError::ModelCallSnapshotUnknown(
                            model_context_snapshot_id.clone(),
                        )
                    })?;
                if &snapshot.model_call_ref != call_ref
                    || &snapshot.snapshot_hash != model_context_snapshot_hash
                    || envelope.run_id.as_ref() != Some(&snapshot.run_id)
                    || envelope.turn_id.as_ref() != Some(&snapshot.turn_id)
                {
                    return Err(MemoryValidationError::ModelCallSnapshotInvalid(
                        model_context_snapshot_id.clone(),
                    ));
                }
                if !self
                    .started_model_contexts
                    .insert(model_context_snapshot_id.clone())
                {
                    return Err(MemoryValidationError::ModelCallSnapshotAlreadyUsed(
                        model_context_snapshot_id.clone(),
                    ));
                }
            }
            DomainEvent::ModelContextAssemblyFailed { recall_id, .. }
                if !self.recalls.contains_key(recall_id) =>
            {
                return Err(MemoryValidationError::RecallUnknown(recall_id.clone()));
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_final(&self) -> Result<(), MemoryValidationError> {
        for (proposal_id, revision_ref) in &self.accepted_proposals {
            let entry = self.context_revisions.get(revision_ref).ok_or_else(|| {
                MemoryValidationError::ProposalAcceptanceInvalid(proposal_id.clone())
            })?;
            if entry
                .lineage_node_id
                .as_ref()
                .is_none_or(|node_id| !self.lineage_nodes.contains(node_id))
            {
                return Err(MemoryValidationError::ProposalLineageMissing(
                    proposal_id.clone(),
                ));
            }
        }
        for (recall_id, recall) in &self.recalls {
            let required_failure = recall.requirement == ThreadContextRecallRequirement::Required
                && (!recall.index_status.complete
                    || recall.decisions.iter().any(|decision| {
                        matches!(
                            decision.disposition,
                            ThreadContextRecallDisposition::Omitted { .. }
                        )
                    }));
            if required_failure != self.failed_recalls.contains(recall_id) {
                return Err(MemoryValidationError::RecallFailureMismatch(
                    recall_id.clone(),
                ));
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_canonical_memory(
    existing: &[arcwise_contracts::EventEnvelope],
    staged: &[arcwise_contracts::EventEnvelope],
) -> Result<(), MemoryValidationError> {
    let mut state = CanonicalMemoryState::default();
    for event in existing {
        state.apply(event, None)?;
    }
    let boundary = state.boundary();
    for event in staged {
        state.apply(event, Some(&boundary))?;
    }
    state.validate_final()
}

fn memory_thread_scope(
    envelope: &arcwise_contracts::EventEnvelope,
) -> Result<&ThreadId, MemoryValidationError> {
    match &envelope.scope {
        EventScope::Thread(thread_id) => Ok(thread_id),
        _ => Err(MemoryValidationError::ThreadScopeRequired(
            envelope.event_id.clone(),
        )),
    }
}

impl fmt::Debug for ThreadContextIndexKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ThreadContextIndexKey(<redacted>)")
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexedContextEntry {
    session_id: arcwise_contracts::SessionId,
    visible_thread_id: ThreadId,
    revision_ref: ThreadContextRevisionRef,
    value_payload_ref: arcwise_contracts::PayloadRef,
    value_hash: Sha256Digest,
    token_fingerprints: BTreeSet<Sha256Digest>,
}

#[derive(Clone, Debug)]
struct ContextIndexState {
    built: bool,
    applied_commit_position: Option<CommitPosition>,
    entries: Vec<IndexedContextEntry>,
    state_hash: Sha256Digest,
}

impl Default for ContextIndexState {
    fn default() -> Self {
        Self {
            built: false,
            applied_commit_position: None,
            entries: Vec::new(),
            state_hash: Sha256Digest::hash_bytes(b"arcwise-context-index-empty-v1"),
        }
    }
}

pub struct ThreadContextSearchIndex<K: KeyStore> {
    ledger: Arc<SqliteLedger>,
    payloads: Arc<ProtectedPayloadStore<K>>,
    key: ThreadContextIndexKey,
    state: Mutex<ContextIndexState>,
}

impl<K: KeyStore> ThreadContextSearchIndex<K> {
    #[must_use]
    pub fn new(
        ledger: Arc<SqliteLedger>,
        payloads: Arc<ProtectedPayloadStore<K>>,
        key: ThreadContextIndexKey,
    ) -> Self {
        Self {
            ledger,
            payloads,
            key,
            state: Mutex::new(ContextIndexState::default()),
        }
    }

    pub fn rebuild(&self) -> Result<ThreadContextIndexStatus, ThreadContextIndexError> {
        let events = self.ledger.replay_all()?;
        let target_commit_position = events.last().map(|event| event.commit_position);
        let mut context_state = crate::ThreadContextState::default();
        context_state.apply_events(&events)?;
        let mut entries = Vec::new();
        for thread_id in context_state.thread_ids() {
            let snapshot = context_state.snapshot(&thread_id)?;
            for entry in snapshot.entries {
                if entry.tombstone
                    || entry.model_use != ThreadContextModelUse::Allowed
                    || entry.value_kind != ThreadContextValueKind::Inline
                {
                    continue;
                }
                let payload_ref = entry.value_payload_ref.clone().ok_or_else(|| {
                    ThreadContextIndexError::EntryPayloadMissing(entry.revision_ref.clone())
                })?;
                let bytes =
                    self.payloads
                        .open(&payload_ref, &entry.session_id, PayloadPurpose::Context)?;
                if Sha256Digest::hash_bytes(&bytes) != entry.value_hash {
                    return Err(ThreadContextIndexError::EntryHashMismatch(
                        entry.revision_ref,
                    ));
                }
                let value: ThreadContextValue = serde_json::from_slice(&bytes)
                    .map_err(ThreadContextIndexError::serialization)?;
                let ThreadContextValue::Inline(value) = value else {
                    return Err(ThreadContextIndexError::EntryValueKindMismatch(
                        entry.revision_ref,
                    ));
                };
                let searchable = serde_json::to_string(&value)
                    .map_err(ThreadContextIndexError::serialization)?;
                entries.push(IndexedContextEntry {
                    session_id: entry.session_id,
                    visible_thread_id: thread_id.clone(),
                    revision_ref: entry.revision_ref,
                    value_payload_ref: payload_ref,
                    value_hash: entry.value_hash,
                    token_fingerprints: self.fingerprint_tokens(&searchable),
                });
            }
        }
        entries.sort_by(|left, right| left.revision_ref.cmp(&right.revision_ref));
        let state_hash = context_index_hash(target_commit_position, &entries)?;
        let next = ContextIndexState {
            built: true,
            applied_commit_position: target_commit_position,
            entries,
            state_hash,
        };
        let status = index_status(target_commit_position, &next);
        let mut state = self
            .state
            .lock()
            .map_err(|_| ThreadContextIndexError::LockPoisoned)?;
        *state = next;
        Ok(status)
    }

    pub fn status(&self) -> Result<ThreadContextIndexStatus, ThreadContextIndexError> {
        let events = self.ledger.replay_all()?;
        let target = events.last().map(|event| event.commit_position);
        let state = self
            .state
            .lock()
            .map_err(|_| ThreadContextIndexError::LockPoisoned)?;
        Ok(index_status(target, &state))
    }

    fn search(
        &self,
        thread_id: &ThreadId,
        query: &str,
        top_k: usize,
    ) -> Result<ContextIndexSearchResult, ThreadContextIndexError> {
        if query.trim().is_empty() {
            return Err(ThreadContextIndexError::EmptyQuery);
        }
        if top_k == 0 {
            return Err(ThreadContextIndexError::InvalidTopK);
        }
        let query_tokens = self.fingerprint_tokens(query);
        let events = self.ledger.replay_all()?;
        let target = events.last().map(|event| event.commit_position);
        let state = self
            .state
            .lock()
            .map_err(|_| ThreadContextIndexError::LockPoisoned)?;
        let status = index_status(target, &state);
        let query_count = u64::try_from(query_tokens.len())
            .map_err(|_| ThreadContextIndexError::TokenCountOverflow)?;
        let mut candidates = state
            .entries
            .iter()
            .filter(|entry| &entry.visible_thread_id == thread_id)
            .filter_map(|entry| {
                let matched = entry.token_fingerprints.intersection(&query_tokens).count();
                (matched > 0).then(|| {
                    let matched = u64::try_from(matched).unwrap_or(u64::MAX);
                    let score_micros = matched
                        .saturating_mul(1_000_000)
                        .checked_div(query_count.max(1))
                        .unwrap_or(0);
                    (entry.clone(), score_micros)
                })
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|(left, left_score), (right, right_score)| {
            right_score
                .cmp(left_score)
                .then_with(|| left.revision_ref.cmp(&right.revision_ref))
        });
        candidates.truncate(top_k);
        Ok(ContextIndexSearchResult { status, candidates })
    }

    fn fingerprint_tokens(&self, content: &str) -> BTreeSet<Sha256Digest> {
        tokenize(content)
            .into_iter()
            .map(|token| {
                let mut bytes = Vec::with_capacity(self.key.0.len() + token.len() + 1);
                bytes.extend_from_slice(&self.key.0);
                bytes.push(0);
                bytes.extend_from_slice(token.as_bytes());
                Sha256Digest::hash_bytes(&bytes)
            })
            .collect()
    }
}

struct ContextIndexSearchResult {
    status: ThreadContextIndexStatus,
    candidates: Vec<(IndexedContextEntry, u64)>,
}

fn tokenize(content: &str) -> BTreeSet<String> {
    let lowered = content.to_lowercase();
    let characters = lowered
        .chars()
        .filter(|character| !character.is_whitespace() && !character.is_control())
        .collect::<Vec<_>>();
    let mut tokens = lowered
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    for width in 1..=3 {
        for window in characters.windows(width) {
            tokens.insert(window.iter().collect());
        }
    }
    tokens
}

fn context_index_hash(
    applied_commit_position: Option<CommitPosition>,
    entries: &[IndexedContextEntry],
) -> Result<Sha256Digest, ThreadContextIndexError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct HashInput<'a> {
        projection_version: u64,
        tokenizer_version: u64,
        applied_commit_position: Option<CommitPosition>,
        entries: &'a [IndexedContextEntry],
    }
    serde_json::to_vec(&HashInput {
        projection_version: CONTEXT_INDEX_PROJECTION_VERSION,
        tokenizer_version: CONTEXT_INDEX_TOKENIZER_VERSION,
        applied_commit_position,
        entries,
    })
    .map(|bytes| Sha256Digest::hash_bytes(&bytes))
    .map_err(ThreadContextIndexError::serialization)
}

fn index_status(
    target_commit_position: Option<CommitPosition>,
    state: &ContextIndexState,
) -> ThreadContextIndexStatus {
    let complete = state.built && state.applied_commit_position == target_commit_position;
    let readiness = if complete {
        ThreadContextIndexReadiness::Ready
    } else if state.built {
        ThreadContextIndexReadiness::Lagging
    } else {
        ThreadContextIndexReadiness::Rebuilding
    };
    ThreadContextIndexStatus {
        target_commit_position,
        applied_commit_position: state.applied_commit_position,
        readiness,
        complete,
        projection_version: CONTEXT_INDEX_PROJECTION_VERSION,
        tokenizer_version: CONTEXT_INDEX_TOKENIZER_VERSION,
        state_hash: state.state_hash.clone(),
    }
}

impl<K: KeyStore> ThreadContextRuntime<K> {
    pub fn propose(
        &self,
        command: &CommandEnvelope<CreateThreadContextProposalCommand>,
    ) -> Result<ThreadContextProposal, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        command.payload.key.validate()?;
        self.require_access(
            &command.payload.session_id,
            &command.payload.proposed_by,
            &command.payload.key.namespace,
            ThreadContextCapability::Extract,
        )?;
        if let ThreadContextValue::Inline(value) = &command.payload.proposed_value
            && contains_secret(value)
        {
            return Err(ThreadContextError::SecretDetected);
        }
        let principal = actor_principal(&command.payload.proposed_by)?;
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt("thread_context.propose", &principal, command)?
        {
            return find_proposal_by_events(&self.ledger.replay_all()?, &receipt.event_ids)
                .ok_or(ThreadContextError::CommittedEventMissing);
        }

        let events = self.ledger.replay_all()?;
        let source = find_source(
            &events,
            thread_id,
            &command.payload.session_id,
            &command.payload.origin_source_revision_ref,
            &self.ledger,
        )?;
        let source_bytes = self.payloads.open(
            &source.payload_ref,
            &command.payload.session_id,
            PayloadPurpose::Source,
        )?;
        let source_text = std::str::from_utf8(&source_bytes)
            .map_err(|_| ThreadContextError::SourceTextInvalid)?;
        let actual_length = u64::try_from(source_text.chars().count())
            .map_err(|_| ThreadContextError::SourceLengthOverflow)?;
        if actual_length != source.content_code_point_length {
            return Err(ThreadContextError::SourceLengthMismatch);
        }
        command
            .payload
            .origin_range
            .validate(actual_length)
            .map_err(|error| ThreadContextError::OriginRange(error.to_string()))?;
        let selected = select_code_points(source_text, command.payload.origin_range)?;
        let source_lineage_node_id = find_source_lineage_node(
            &events,
            &source.source_revision_ref,
            &source.content_hash,
            source.content_code_point_length,
        )?;
        let state = self.rebuild_state()?;
        let current = state.current_entry(thread_id, &command.payload.key);
        ensure_expected_revision(command.payload.expected_revision, current)?;

        let model_use = match &command.payload.proposed_value {
            ThreadContextValue::SecureReference { secure_ref } => {
                validate_secure_reference(secure_ref)?;
                ThreadContextModelUse::UserExcluded
            }
            ThreadContextValue::Inline(_) => command.payload.model_use,
        };
        let value_bytes = serde_json::to_vec(&command.payload.proposed_value)
            .map_err(ThreadContextError::serialization)?;
        let value_descriptor = self.payloads.seal(
            &command.payload.session_id,
            PayloadPurpose::Context,
            CONTEXT_MEDIA_TYPE,
            &value_bytes,
        )?;
        let input_hash = proposal_input_hash(
            &source,
            command.payload.origin_range,
            selected.as_bytes(),
            &command.payload.extractor_resource_ref,
            &command.payload.extractor_resource_hash,
        )?;
        let created_at = current_timestamp()?;
        let proposal = ThreadContextProposal {
            proposal_id: ThreadContextProposalId::generate(),
            kind: command.payload.kind,
            session_id: command.payload.session_id.clone(),
            thread_id: thread_id.clone(),
            key: command.payload.key.clone(),
            schema_ref: command.payload.schema_ref.clone(),
            expected_revision: command.payload.expected_revision,
            value_kind: command.payload.proposed_value.kind(),
            value_payload_ref: Some(value_descriptor.payload_ref.clone()),
            value_hash: value_descriptor.content_hash,
            value_code_point_length: u64::try_from(
                std::str::from_utf8(&value_bytes)
                    .map_err(|_| {
                        ThreadContextError::Serialization(
                            "serialized Context value was not UTF-8".to_owned(),
                        )
                    })?
                    .chars()
                    .count(),
            )
            .map_err(|_| ThreadContextError::SourceLengthOverflow)?,
            model_use,
            origins: vec![ThreadContextOriginRef {
                source_revision_ref: source.source_revision_ref,
                source_content_hash: source.content_hash,
                source_content_code_point_length: source.content_code_point_length,
                source_range: command.payload.origin_range,
                source_lineage_node_id,
            }],
            evidence_refs: command.payload.evidence_refs.clone(),
            extractor_resource_ref: command.payload.extractor_resource_ref.clone(),
            extractor_resource_hash: command.payload.extractor_resource_hash.clone(),
            input_hash,
            safety: ThreadContextSafetyClassification::Safe,
            proposed_by: command.payload.proposed_by.clone(),
            created_at,
        };
        self.ledger.commit_command(
            "thread_context.propose",
            &principal,
            command,
            vec![EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: vec![value_descriptor.payload_ref],
                event: DomainEvent::ThreadContextProposalCreated {
                    proposal: proposal.clone(),
                },
                occurred_at: created_at,
            }],
        )?;
        Ok(proposal)
    }

    pub fn accept_proposal(
        &self,
        command: &CommandEnvelope<AcceptThreadContextProposalCommand>,
    ) -> Result<ThreadContextMutationReceipt, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        let principal = actor_principal(&command.payload.accepted_by)?;
        if let Some(receipt) = self.ledger.existing_command_receipt(
            "thread_context.accept_proposal",
            &principal,
            command,
        )? {
            return self.mutation_receipt_from_existing(thread_id, &receipt.event_ids);
        }
        let events = self.ledger.replay_all()?;
        let proposal = find_active_proposal(&events, &command.payload.proposal_id)?;
        if &proposal.thread_id != thread_id || proposal.session_id != command.payload.session_id {
            return Err(ThreadContextError::ProposalContextMismatch);
        }
        if !matches!(
            proposal.kind,
            ThreadContextProposalKind::ExtractedPut
                | ThreadContextProposalKind::ReflectionMerge
                | ThreadContextProposalKind::ReflectionReplace
        ) {
            return Err(ThreadContextError::UnsupportedProposalKind(proposal.kind));
        }
        self.require_access(
            &proposal.session_id,
            &command.payload.accepted_by,
            &proposal.key.namespace,
            ThreadContextCapability::Write,
        )?;
        let authorize_namespace = matches!(
            command.payload.accepted_by,
            arcwise_contracts::ActorRef::User { .. }
        ) && !matches!(
            proposal.proposed_by,
            arcwise_contracts::ActorRef::User { .. }
        ) && !events.iter().any(|event| {
            matches!(
                &event.event,
                DomainEvent::ThreadContextNamespaceAuthorized {
                    session_id,
                    actor,
                    namespace,
                    ..
                } if session_id == &proposal.session_id
                    && actor == &proposal.proposed_by
                    && namespace == &proposal.key.namespace
            )
        });
        let state = self.rebuild_state()?;
        let current = state.current_entry(thread_id, &proposal.key);
        ensure_expected_revision(proposal.expected_revision, current)?;
        let payload_ref = proposal
            .value_payload_ref
            .clone()
            .ok_or(ThreadContextError::ProposalPayloadMissing)?;
        let revision_ref = ThreadContextRevisionRef {
            thread_id: thread_id.clone(),
            namespace: proposal.key.namespace.clone(),
            key: proposal.key.key.clone(),
            revision: next_revision(current)?,
        };
        let context_node_id = LineageNodeId::generate();
        let context_event_id = EventId::generate();
        let node_event_id = EventId::generate();
        let accepted_event_id = EventId::generate();
        let occurred_at = current_timestamp()?;
        let entry = ThreadContextEntry {
            session_id: proposal.session_id.clone(),
            revision_ref: revision_ref.clone(),
            previous_revision_ref: current.map(|entry| entry.revision_ref.clone()),
            schema_ref: proposal.schema_ref.clone(),
            value_kind: proposal.value_kind,
            value_payload_ref: Some(payload_ref.clone()),
            value_hash: proposal.value_hash.clone(),
            evidence_refs: proposal.evidence_refs.clone(),
            written_by: command.payload.accepted_by.clone(),
            write_event_id: context_event_id.clone(),
            created_at: occurred_at,
            tombstone: false,
            model_use: proposal.model_use,
            proposal_id: Some(proposal.proposal_id.clone()),
            lineage_node_id: Some(context_node_id.clone()),
        };
        let context_node = LineageNode {
            node_id: context_node_id.clone(),
            kind: LineageNodeKind::ContextRevision,
            subject_ref: context_revision_trace_ref(&revision_ref)?,
            content_hash: proposal.value_hash.clone(),
            content_code_point_length: Some(proposal.value_code_point_length),
            schema_ref: Some(proposal.schema_ref.clone()),
            producer_trace_event_id: None,
            created_by_event_id: node_event_id.clone(),
            created_at: occurred_at,
        };
        let mut proposals = vec![
            EventProposal {
                event_id: context_event_id,
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: vec![payload_ref],
                event: DomainEvent::ThreadContextWritten {
                    entry: entry.clone(),
                },
                occurred_at,
            },
            EventProposal {
                event_id: accepted_event_id,
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextProposalAccepted {
                    proposal_id: proposal.proposal_id.clone(),
                    revision_ref,
                    accepted_by: command.payload.accepted_by.clone(),
                },
                occurred_at,
            },
            EventProposal {
                event_id: node_event_id,
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::LineageNodeCreated(context_node),
                occurred_at,
            },
        ];
        if authorize_namespace {
            proposals.push(EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextNamespaceAuthorized {
                    session_id: proposal.session_id.clone(),
                    actor: proposal.proposed_by.clone(),
                    namespace: proposal.key.namespace.clone(),
                    proposal_id: proposal.proposal_id.clone(),
                    authorized_by: command.payload.accepted_by.clone(),
                },
                occurred_at,
            });
        }
        for origin in proposal.origins {
            let edge_event_id = EventId::generate();
            proposals.push(EventProposal {
                event_id: edge_event_id.clone(),
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::DerivationEdgeCreated(DerivationEdge {
                    edge_id: DerivationEdgeId::generate(),
                    child_node_id: context_node_id.clone(),
                    parent_node_id: origin.source_lineage_node_id,
                    relation: DerivationRelation::ExtractedFrom,
                    mappings: vec![LineageMapping {
                        child_selector: LineageSelector::Whole,
                        parent_selector: LineageSelector::Text(origin.source_range),
                    }],
                    producer_trace_event_id: TraceEventId::generate(),
                    created_by_event_id: edge_event_id,
                }),
                occurred_at,
            });
        }
        self.ledger.commit_command(
            "thread_context.accept_proposal",
            &principal,
            command,
            proposals,
        )?;
        Ok(ThreadContextMutationReceipt {
            entry,
            snapshot: self.rebuild_state()?.snapshot(thread_id)?,
        })
    }

    pub fn reject_proposal(
        &self,
        command: &CommandEnvelope<RejectThreadContextProposalCommand>,
    ) -> Result<ThreadContextProposal, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        if !matches!(
            command.payload.rejected_by,
            arcwise_contracts::ActorRef::User { .. }
        ) {
            return Err(ThreadContextError::ProposalRejectionDenied);
        }
        if command.payload.reason_code.is_empty()
            || command.payload.reason_code.len() > 128
            || command
                .payload
                .reason_code
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(ThreadContextError::ProposalRejectionReasonInvalid);
        }
        let principal = actor_principal(&command.payload.rejected_by)?;
        if let Some(receipt) = self.ledger.existing_command_receipt(
            "thread_context.reject_proposal",
            &principal,
            command,
        )? {
            let events = self.ledger.replay_all()?;
            let rejected_id = events
                .iter()
                .filter(|event| receipt.event_ids.contains(&event.event_id))
                .find_map(|event| match &event.event {
                    DomainEvent::ThreadContextProposalRejected { proposal_id, .. } => {
                        Some(proposal_id.clone())
                    }
                    _ => None,
                })
                .ok_or(ThreadContextError::CommittedEventMissing)?;
            return events
                .iter()
                .find_map(|event| match &event.event {
                    DomainEvent::ThreadContextProposalCreated { proposal }
                        if proposal.proposal_id == rejected_id =>
                    {
                        Some(proposal.clone())
                    }
                    _ => None,
                })
                .ok_or(ThreadContextError::CommittedEventMissing);
        }
        let events = self.ledger.replay_all()?;
        let proposal = find_active_proposal(&events, &command.payload.proposal_id)?;
        if &proposal.thread_id != thread_id || proposal.session_id != command.payload.session_id {
            return Err(ThreadContextError::ProposalContextMismatch);
        }
        let occurred_at = current_timestamp()?;
        self.ledger.commit_command(
            "thread_context.reject_proposal",
            &principal,
            command,
            vec![EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextProposalRejected {
                    proposal_id: proposal.proposal_id.clone(),
                    reason_code: command.payload.reason_code.clone(),
                    rejected_by: command.payload.rejected_by.clone(),
                },
                occurred_at,
            }],
        )?;
        Ok(proposal)
    }

    pub fn recall(
        &self,
        index: &ThreadContextSearchIndex<K>,
        command: &CommandEnvelope<RecallThreadContextCommand>,
    ) -> Result<ThreadContextRecallRecord, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        validate_recall_command(&command.payload)?;
        for namespace in &command.payload.allowed_namespaces {
            self.require_access(
                &command.payload.session_id,
                &command.payload.principal,
                namespace,
                ThreadContextCapability::Read,
            )?;
            self.require_access(
                &command.payload.session_id,
                &command.payload.principal,
                namespace,
                ThreadContextCapability::ModelUse,
            )?;
        }
        let principal = actor_principal(&command.payload.principal)?;
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt("thread_context.recall", &principal, command)?
        {
            let events = self.ledger.replay_all()?;
            let record = find_recall_by_events(&events, &receipt.event_ids)
                .ok_or(ThreadContextError::CommittedEventMissing)?;
            let failed = events.iter().any(|event| {
                receipt.event_ids.contains(&event.event_id)
                    && matches!(
                        &event.event,
                        DomainEvent::ThreadContextRecallFailed { recall_id, .. }
                            if recall_id == &record.recall_id
                    )
            });
            if failed {
                return Err(ThreadContextError::RecallIncomplete {
                    status: record.index_status,
                });
            }
            return Ok(record);
        }

        let top_k = usize::try_from(command.payload.top_k)
            .map_err(|_| ThreadContextError::RecallTopKInvalid)?;
        let search = index.search(thread_id, &command.payload.query, top_k)?;
        let state = self.rebuild_state()?;
        let mut decisions = Vec::new();
        let mut validation_omission = false;
        for (indexed, score_micros) in search.candidates {
            if !command
                .payload
                .allowed_namespaces
                .contains(&indexed.revision_ref.namespace)
            {
                continue;
            }
            let key = indexed.revision_ref.logical_key();
            let current = state.current_entry(thread_id, &key);
            let reason = if current.is_none_or(|entry| {
                entry.revision_ref != indexed.revision_ref || entry.value_hash != indexed.value_hash
            }) {
                Some("stale_revision")
            } else if current.is_some_and(|entry| entry.tombstone) {
                Some("deleted")
            } else if current.is_some_and(|entry| {
                entry.model_use != ThreadContextModelUse::Allowed
                    || entry.value_kind != ThreadContextValueKind::Inline
            }) {
                Some("model_use_excluded")
            } else if !search.status.complete {
                Some("index_incomplete")
            } else {
                None
            };
            let disposition = if let Some(reason_code) = reason {
                validation_omission = true;
                ThreadContextRecallDisposition::Omitted {
                    reason_code: reason_code.to_owned(),
                }
            } else {
                ThreadContextRecallDisposition::Adopted
            };
            let rank = u64::try_from(decisions.len())
                .map_err(|_| ThreadContextError::RecallTopKInvalid)?
                .saturating_add(1);
            decisions.push(ThreadContextRecallDecision {
                candidate: ThreadContextRecallCandidate {
                    revision_ref: indexed.revision_ref,
                    value_hash: indexed.value_hash,
                    rank,
                    score_micros,
                },
                disposition,
            });
        }
        let created_at = current_timestamp()?;
        let mut record = ThreadContextRecallRecord {
            recall_id: arcwise_contracts::ThreadContextRecallId::generate(),
            session_id: command.payload.session_id.clone(),
            thread_id: thread_id.clone(),
            run_id: command.payload.run_id.clone(),
            turn_id: command.payload.turn_id.clone(),
            query_hash: Sha256Digest::hash_bytes(command.payload.query.as_bytes()),
            principal: command.payload.principal.clone(),
            allowed_namespaces: command.payload.allowed_namespaces.clone(),
            requirement: command.payload.requirement,
            top_k: command.payload.top_k,
            ranking_policy_ref: command.payload.ranking_policy_ref.clone(),
            ranking_policy_hash: command.payload.ranking_policy_hash.clone(),
            index_status: search.status,
            decisions,
            created_at,
            record_hash: Sha256Digest::hash_bytes(b"pending"),
        };
        record
            .finalize_hash()
            .map_err(ThreadContextError::serialization)?;
        let required_failure = command.payload.requirement
            == ThreadContextRecallRequirement::Required
            && (!record.index_status.complete || validation_omission);
        let mut proposals = vec![EventProposal {
            event_id: EventId::generate(),
            scope: command.scope.clone(),
            run_id: Some(command.payload.run_id.clone()),
            turn_id: Some(command.payload.turn_id.clone()),
            payload_refs: Vec::new(),
            event: DomainEvent::ThreadContextRecallCompleted {
                record: record.clone(),
            },
            occurred_at: created_at,
        }];
        if required_failure {
            proposals.push(EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: Some(command.payload.run_id.clone()),
                turn_id: Some(command.payload.turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextRecallFailed {
                    recall_id: record.recall_id.clone(),
                    reason_code: "required_recall_incomplete".to_owned(),
                },
                occurred_at: created_at,
            });
        }
        self.ledger
            .commit_command("thread_context.recall", &principal, command, proposals)?;
        if required_failure {
            return Err(ThreadContextError::RecallIncomplete {
                status: record.index_status,
            });
        }
        Ok(record)
    }

    pub fn assemble_recalled_model_context(
        &self,
        command: &CommandEnvelope<AssembleRecalledModelContextCommand>,
    ) -> Result<ModelContextSnapshot, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        let principal = actor_principal(&command.payload.assembled_by)?;
        if let Some(receipt) = self.ledger.existing_command_receipt(
            "model_context.assemble_recall",
            &principal,
            command,
        )? {
            return find_model_context_by_events(&self.ledger.replay_all()?, &receipt.event_ids)
                .ok_or(ThreadContextError::CommittedEventMissing);
        }
        let events = self.ledger.replay_all()?;
        let recall = find_recall(&events, &command.payload.recall_id)?;
        if recall.thread_id != *thread_id
            || recall.session_id != command.payload.session_id
            || recall.run_id != command.payload.run_id
            || recall.turn_id != command.payload.turn_id
            || recall.principal != command.payload.assembled_by
        {
            return Err(ThreadContextError::RecallContextMismatch);
        }
        if events.iter().any(|event| {
            matches!(
                &event.event,
                DomainEvent::ThreadContextRecallFailed { recall_id, .. }
                    if recall_id == &recall.recall_id
            )
        }) {
            return Err(ThreadContextError::RecallIncomplete {
                status: recall.index_status,
            });
        }
        let recalled_context_snapshot = self
            .rebuild_state_at(recall.index_status.target_commit_position)?
            .snapshot(thread_id)?;
        let state = self.rebuild_state()?;
        let mut prepared = Vec::new();
        let mut included_token_total = 0_u64;
        for decision in &recall.decisions {
            if !matches!(
                decision.disposition,
                ThreadContextRecallDisposition::Adopted
            ) {
                continue;
            }
            let key = decision.candidate.revision_ref.logical_key();
            let entry = state.current_entry(thread_id, &key).ok_or_else(|| {
                ThreadContextError::AdoptedRevisionStale(decision.candidate.revision_ref.clone())
            })?;
            if entry.revision_ref != decision.candidate.revision_ref
                || entry.value_hash != decision.candidate.value_hash
                || entry.tombstone
                || entry.model_use != ThreadContextModelUse::Allowed
                || entry.value_kind != ThreadContextValueKind::Inline
            {
                return Err(ThreadContextError::AdoptedRevisionStale(
                    decision.candidate.revision_ref.clone(),
                ));
            }
            self.require_access(
                &command.payload.session_id,
                &command.payload.assembled_by,
                &entry.revision_ref.namespace,
                ThreadContextCapability::Read,
            )?;
            self.require_access(
                &command.payload.session_id,
                &command.payload.assembled_by,
                &entry.revision_ref.namespace,
                ThreadContextCapability::ModelUse,
            )?;
            let payload_ref = entry.value_payload_ref.clone().ok_or_else(|| {
                ThreadContextError::ValuePayloadMissing(entry.revision_ref.clone())
            })?;
            let bytes =
                self.payloads
                    .open(&payload_ref, &entry.session_id, PayloadPurpose::Context)?;
            if Sha256Digest::hash_bytes(&bytes) != entry.value_hash {
                return Err(ThreadContextError::ValueHashMismatch(
                    entry.revision_ref.clone(),
                ));
            }
            let rendered_content = std::str::from_utf8(&bytes)
                .map_err(|_| {
                    ThreadContextError::Serialization("Context payload was not UTF-8".to_owned())
                })?
                .to_owned();
            let code_points = u64::try_from(rendered_content.chars().count())
                .map_err(|_| ThreadContextError::SourceLengthOverflow)?;
            let estimated_tokens = code_points
                .saturating_add(3)
                .checked_div(4)
                .unwrap_or(0)
                .max(1);
            included_token_total = included_token_total
                .checked_add(estimated_tokens)
                .ok_or(ThreadContextError::TokenBudgetOverflow)?;
            let context_lineage_node_id = entry.lineage_node_id.clone().ok_or_else(|| {
                ThreadContextError::ContextLineageMissing(entry.revision_ref.clone())
            })?;
            prepared.push((
                entry.clone(),
                payload_ref,
                code_points,
                estimated_tokens,
                context_lineage_node_id,
                rendered_content,
            ));
        }
        if included_token_total > command.payload.token_budget {
            let occurred_at = current_timestamp()?;
            self.ledger.commit_command(
                "model_context.assemble_recall",
                &principal,
                command,
                vec![EventProposal {
                    event_id: EventId::generate(),
                    scope: command.scope.clone(),
                    run_id: Some(command.payload.run_id.clone()),
                    turn_id: Some(command.payload.turn_id.clone()),
                    payload_refs: Vec::new(),
                    event: DomainEvent::ModelContextAssemblyFailed {
                        model_call_ref: command.payload.model_call_ref.clone(),
                        recall_id: command.payload.recall_id.clone(),
                        reason_code: "required_context_over_budget".to_owned(),
                    },
                    occurred_at,
                }],
            )?;
            return Err(ThreadContextError::TokenBudgetExceeded {
                required: included_token_total,
                budget: command.payload.token_budget,
            });
        }

        let occurred_at = current_timestamp()?;
        let mut segments = Vec::new();
        let mut context_inputs = Vec::new();
        let mut event_proposals = Vec::new();
        let requirement = match recall.requirement {
            ThreadContextRecallRequirement::Required => ContextRequirement::RequiredExact,
            ThreadContextRecallRequirement::Optional => ContextRequirement::Optional,
        };
        for (
            entry,
            payload_ref,
            code_points,
            estimated_tokens,
            context_node_id,
            rendered_content,
        ) in prepared
        {
            let value_hash = entry.value_hash.clone();
            let segment_id = ContextSegmentId::generate();
            let segment_node_id = LineageNodeId::generate();
            let node_event_id = EventId::generate();
            let edge_event_id = EventId::generate();
            event_proposals.push(EventProposal {
                event_id: node_event_id.clone(),
                scope: command.scope.clone(),
                run_id: Some(command.payload.run_id.clone()),
                turn_id: Some(command.payload.turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::LineageNodeCreated(LineageNode {
                    node_id: segment_node_id.clone(),
                    kind: LineageNodeKind::ComputationResult,
                    subject_ref: TraceRef::parse(segment_id.as_str())
                        .map_err(|error| ThreadContextError::Serialization(error.to_string()))?,
                    content_hash: entry.value_hash.clone(),
                    content_code_point_length: Some(code_points),
                    schema_ref: Some(entry.schema_ref.clone()),
                    producer_trace_event_id: None,
                    created_by_event_id: node_event_id,
                    created_at: occurred_at,
                }),
                occurred_at,
            });
            event_proposals.push(EventProposal {
                event_id: edge_event_id.clone(),
                scope: command.scope.clone(),
                run_id: Some(command.payload.run_id.clone()),
                turn_id: Some(command.payload.turn_id.clone()),
                payload_refs: Vec::new(),
                event: DomainEvent::DerivationEdgeCreated(DerivationEdge {
                    edge_id: DerivationEdgeId::generate(),
                    child_node_id: segment_node_id.clone(),
                    parent_node_id: context_node_id,
                    relation: DerivationRelation::DerivedFrom,
                    mappings: vec![LineageMapping {
                        child_selector: LineageSelector::Whole,
                        parent_selector: LineageSelector::Whole,
                    }],
                    producer_trace_event_id: TraceEventId::generate(),
                    created_by_event_id: edge_event_id,
                }),
                occurred_at,
            });
            segments.push(ModelContextSegment {
                segment_id,
                kind: ContextSegmentKind::ThreadContext,
                requirement,
                context_revision_ref: entry.revision_ref,
                input_hash: value_hash.clone(),
                rendered_part_ref: Some(payload_ref),
                rendered_part_hash: Some(value_hash.clone()),
                estimated_tokens,
                disposition: ContextDisposition::IncludedExact,
                lineage_node_id: Some(segment_node_id),
            });
            context_inputs.push(ModelInput {
                role: ModelInputRole::System,
                content: rendered_content,
                content_hash: value_hash,
            });
        }
        let snapshot_event_id = EventId::generate();
        let snapshot_id = ModelContextSnapshotId::generate();
        let pending_hash = Sha256Digest::hash_bytes(b"pending-model-context-snapshot");
        context_inputs.extend(command.payload.inputs.clone());
        let mut request = ModelRequest {
            call_ref: command.payload.model_call_ref.clone(),
            run_id: command.payload.run_id.clone(),
            turn_id: command.payload.turn_id.clone(),
            run_snapshot_hash: command.payload.run_snapshot_hash.clone(),
            model_context_snapshot_id: snapshot_id.clone(),
            model_context_snapshot_hash: pending_hash.clone(),
            inputs: context_inputs,
            tool_rounds: command.payload.tool_rounds.clone(),
        };
        let provider_request_hash = request
            .provider_request_hash()
            .map_err(|error| ThreadContextError::ModelContextInvalid(error.to_string()))?;
        let mut snapshot = ModelContextSnapshot {
            snapshot_id,
            model_call_ref: command.payload.model_call_ref.clone(),
            run_id: command.payload.run_id.clone(),
            turn_id: command.payload.turn_id.clone(),
            run_snapshot_hash: command.payload.run_snapshot_hash.clone(),
            thread_context_snapshot_ref: Some(recalled_context_snapshot.as_ref()),
            recall_id: Some(recall.recall_id),
            assembly_policy_ref: command.payload.assembly_policy_ref.clone(),
            assembly_policy_hash: command.payload.assembly_policy_hash.clone(),
            token_estimator_ref: command.payload.token_estimator_ref.clone(),
            token_estimator_hash: command.payload.token_estimator_hash.clone(),
            token_budget: command.payload.token_budget,
            ordered_segments: segments,
            included_token_total,
            provider_request_hash,
            snapshot_hash: pending_hash,
            created_by_event_id: snapshot_event_id.clone(),
        };
        snapshot
            .finalize_hash()
            .map_err(ThreadContextError::serialization)?;
        request.model_context_snapshot_hash = snapshot.snapshot_hash.clone();
        request
            .validate_for_snapshot(&snapshot)
            .map_err(|error| ThreadContextError::ModelContextInvalid(error.to_string()))?;
        let payload_refs = snapshot
            .ordered_segments
            .iter()
            .filter_map(|segment| segment.rendered_part_ref.clone())
            .collect();
        event_proposals.push(EventProposal {
            event_id: snapshot_event_id,
            scope: command.scope.clone(),
            run_id: Some(command.payload.run_id.clone()),
            turn_id: Some(command.payload.turn_id.clone()),
            payload_refs,
            event: DomainEvent::ModelContextAssembled {
                snapshot: snapshot.clone(),
            },
            occurred_at,
        });
        self.ledger.commit_command(
            "model_context.assemble_recall",
            &principal,
            command,
            event_proposals,
        )?;
        Ok(snapshot)
    }

    pub fn open_committed_model_context(
        &self,
        snapshot_id: &ModelContextSnapshotId,
        session_id: &arcwise_contracts::SessionId,
    ) -> Result<Vec<CommittedModelContextPart>, ThreadContextError> {
        let events = self.ledger.replay_all()?;
        let snapshot = events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ModelContextAssembled { snapshot }
                    if &snapshot.snapshot_id == snapshot_id =>
                {
                    Some(snapshot.clone())
                }
                _ => None,
            })
            .ok_or_else(|| ThreadContextError::ModelContextUnknown(snapshot_id.clone()))?;
        snapshot
            .validate_hash()
            .map_err(|error| ThreadContextError::ModelContextInvalid(error.to_string()))?;
        let mut parts = Vec::new();
        for segment in snapshot.ordered_segments {
            if !matches!(segment.disposition, ContextDisposition::IncludedExact) {
                continue;
            }
            let payload_ref = segment
                .rendered_part_ref
                .ok_or(ThreadContextError::ModelContextPayloadMissing)?;
            let bytes = self
                .payloads
                .open(&payload_ref, session_id, PayloadPurpose::Context)?;
            let hash = Sha256Digest::hash_bytes(&bytes);
            if segment.rendered_part_hash.as_ref() != Some(&hash) || segment.input_hash != hash {
                return Err(ThreadContextError::ModelContextInvalid(
                    "rendered Context payload hash does not match".to_owned(),
                ));
            }
            let value =
                serde_json::from_slice(&bytes).map_err(ThreadContextError::serialization)?;
            parts.push(CommittedModelContextPart {
                context_revision_ref: segment.context_revision_ref,
                value,
                content_hash: hash,
            });
        }
        Ok(parts)
    }

    pub fn open_committed_model_request(
        &self,
        snapshot_id: &ModelContextSnapshotId,
        session_id: &arcwise_contracts::SessionId,
        inputs: Vec<ModelInput>,
        tool_rounds: Vec<ModelToolRound>,
    ) -> Result<ModelRequest, ThreadContextError> {
        let events = self.ledger.replay_all()?;
        let snapshot = events
            .iter()
            .find_map(|event| match &event.event {
                DomainEvent::ModelContextAssembled { snapshot }
                    if &snapshot.snapshot_id == snapshot_id =>
                {
                    Some(snapshot.clone())
                }
                _ => None,
            })
            .ok_or_else(|| ThreadContextError::ModelContextUnknown(snapshot_id.clone()))?;
        let mut provider_inputs = Vec::new();
        for segment in &snapshot.ordered_segments {
            if !matches!(segment.disposition, ContextDisposition::IncludedExact) {
                continue;
            }
            let payload_ref = segment
                .rendered_part_ref
                .as_ref()
                .ok_or(ThreadContextError::ModelContextPayloadMissing)?;
            let bytes = self
                .payloads
                .open(payload_ref, session_id, PayloadPurpose::Context)?;
            let content_hash = Sha256Digest::hash_bytes(&bytes);
            if segment.rendered_part_hash.as_ref() != Some(&content_hash)
                || segment.input_hash != content_hash
            {
                return Err(ThreadContextError::ModelContextInvalid(
                    "rendered Context payload hash does not match".to_owned(),
                ));
            }
            let content = String::from_utf8(bytes).map_err(|_| {
                ThreadContextError::ModelContextInvalid(
                    "rendered Context payload is not UTF-8".to_owned(),
                )
            })?;
            provider_inputs.push(ModelInput {
                role: ModelInputRole::System,
                content,
                content_hash,
            });
        }
        provider_inputs.extend(inputs);
        let request = ModelRequest {
            call_ref: snapshot.model_call_ref.clone(),
            run_id: snapshot.run_id.clone(),
            turn_id: snapshot.turn_id.clone(),
            run_snapshot_hash: snapshot.run_snapshot_hash.clone(),
            model_context_snapshot_id: snapshot.snapshot_id.clone(),
            model_context_snapshot_hash: snapshot.snapshot_hash.clone(),
            inputs: provider_inputs,
            tool_rounds,
        };
        request
            .validate_for_snapshot(&snapshot)
            .map_err(|error| ThreadContextError::ModelContextInvalid(error.to_string()))?;
        Ok(request)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommittedModelContextPart {
    pub context_revision_ref: ThreadContextRevisionRef,
    pub value: ThreadContextValue,
    pub content_hash: Sha256Digest,
}

#[derive(Clone)]
struct CapturedSourceRecord {
    source_revision_ref: SourceRevisionRef,
    payload_ref: arcwise_contracts::PayloadRef,
    content_hash: Sha256Digest,
    content_code_point_length: u64,
}

fn find_source(
    events: &[arcwise_contracts::EventEnvelope],
    thread_id: &ThreadId,
    session_id: &arcwise_contracts::SessionId,
    source_revision_ref: &SourceRevisionRef,
    ledger: &SqliteLedger,
) -> Result<CapturedSourceRecord, ThreadContextError> {
    let (event, payload_ref, content_hash, content_code_point_length, media_type) = events
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::SourceCaptured {
                source_revision_ref: candidate,
                payload_ref,
                media_type,
                content_hash,
                content_code_point_length,
                ..
            } if candidate == source_revision_ref => Some((
                event,
                payload_ref,
                content_hash,
                *content_code_point_length,
                media_type,
            )),
            _ => None,
        })
        .ok_or_else(|| ThreadContextError::SourceUnknown(source_revision_ref.clone()))?;
    if event.scope != EventScope::Thread(thread_id.clone()) {
        return Err(ThreadContextError::SourceScopeMismatch);
    }
    if !media_type.starts_with("text/") && media_type != "application/json" {
        return Err(ThreadContextError::SourceMediaTypeUnsupported(
            media_type.clone(),
        ));
    }
    let descriptor = ledger
        .payload_descriptor(payload_ref)?
        .ok_or_else(|| ThreadContextError::SourcePayloadUnknown(payload_ref.clone()))?;
    if &descriptor.owner_session_id != session_id
        || descriptor.purpose != PayloadPurpose::Source
        || descriptor.content_hash != *content_hash
        || descriptor.media_type != *media_type
        || !event.payload_refs.contains(payload_ref)
    {
        return Err(ThreadContextError::SourceDescriptorMismatch);
    }
    Ok(CapturedSourceRecord {
        source_revision_ref: source_revision_ref.clone(),
        payload_ref: payload_ref.clone(),
        content_hash: content_hash.clone(),
        content_code_point_length,
    })
}

fn find_source_lineage_node(
    events: &[arcwise_contracts::EventEnvelope],
    source_revision_ref: &SourceRevisionRef,
    content_hash: &Sha256Digest,
    content_code_point_length: u64,
) -> Result<LineageNodeId, ThreadContextError> {
    let subject_ref = TraceRef::parse(source_revision_ref.as_str())
        .map_err(|error| ThreadContextError::Serialization(error.to_string()))?;
    events
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::LineageNodeCreated(node)
                if node.kind == LineageNodeKind::CapturedSource
                    && node.subject_ref == subject_ref
                    && &node.content_hash == content_hash
                    && node.content_code_point_length == Some(content_code_point_length) =>
            {
                Some(node.node_id.clone())
            }
            _ => None,
        })
        .ok_or_else(|| ThreadContextError::SourceLineageMissing(source_revision_ref.clone()))
}

fn select_code_points(content: &str, range: TextRange) -> Result<String, ThreadContextError> {
    let start = usize::try_from(range.start_code_point)
        .map_err(|_| ThreadContextError::OriginRange("start is too large".to_owned()))?;
    let length = usize::try_from(range.end_code_point.saturating_sub(range.start_code_point))
        .map_err(|_| ThreadContextError::OriginRange("length is too large".to_owned()))?;
    Ok(content.chars().skip(start).take(length).collect())
}

fn proposal_input_hash(
    source: &CapturedSourceRecord,
    range: TextRange,
    selected: &[u8],
    extractor_resource_ref: &ResourceRef,
    extractor_resource_hash: &Sha256Digest,
) -> Result<Sha256Digest, ThreadContextError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        source_revision_ref: &'a SourceRevisionRef,
        source_content_hash: &'a Sha256Digest,
        source_content_code_point_length: u64,
        range: TextRange,
        selected_hash: Sha256Digest,
        extractor_resource_ref: &'a ResourceRef,
        extractor_resource_hash: &'a Sha256Digest,
    }
    serde_json::to_vec(&Input {
        source_revision_ref: &source.source_revision_ref,
        source_content_hash: &source.content_hash,
        source_content_code_point_length: source.content_code_point_length,
        range,
        selected_hash: Sha256Digest::hash_bytes(selected),
        extractor_resource_ref,
        extractor_resource_hash,
    })
    .map(|bytes| Sha256Digest::hash_bytes(&bytes))
    .map_err(ThreadContextError::serialization)
}

fn find_proposal_by_events(
    events: &[arcwise_contracts::EventEnvelope],
    event_ids: &[EventId],
) -> Option<ThreadContextProposal> {
    events.iter().find_map(|event| {
        if !event_ids.contains(&event.event_id) {
            return None;
        }
        match &event.event {
            DomainEvent::ThreadContextProposalCreated { proposal } => Some(proposal.clone()),
            _ => None,
        }
    })
}

fn find_active_proposal(
    events: &[arcwise_contracts::EventEnvelope],
    proposal_id: &ThreadContextProposalId,
) -> Result<ThreadContextProposal, ThreadContextError> {
    let proposal = events
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::ThreadContextProposalCreated { proposal }
                if &proposal.proposal_id == proposal_id =>
            {
                Some(proposal.clone())
            }
            _ => None,
        })
        .ok_or_else(|| ThreadContextError::ProposalUnknown(proposal_id.clone()))?;
    if events.iter().any(|event| match &event.event {
        DomainEvent::ThreadContextProposalAccepted {
            proposal_id: terminal,
            ..
        }
        | DomainEvent::ThreadContextProposalRejected {
            proposal_id: terminal,
            ..
        } => terminal == proposal_id,
        _ => false,
    }) {
        return Err(ThreadContextError::ProposalAlreadyTerminal(
            proposal_id.clone(),
        ));
    }
    Ok(proposal)
}

fn validate_recall_command(command: &RecallThreadContextCommand) -> Result<(), ThreadContextError> {
    if command.query.trim().is_empty() || command.query.len() > 16_384 {
        return Err(ThreadContextError::RecallQueryInvalid);
    }
    if command.top_k == 0 || command.top_k > 1_000 || command.allowed_namespaces.is_empty() {
        return Err(ThreadContextError::RecallTopKInvalid);
    }
    let mut namespaces = BTreeSet::new();
    for namespace in &command.allowed_namespaces {
        arcwise_contracts::ThreadContextKey::new(namespace.clone(), "validation")?;
        if !namespaces.insert(namespace) {
            return Err(ThreadContextError::RecallNamespaceDuplicate);
        }
    }
    Ok(())
}

fn find_recall_by_events(
    events: &[arcwise_contracts::EventEnvelope],
    event_ids: &[EventId],
) -> Option<ThreadContextRecallRecord> {
    events.iter().find_map(|event| {
        if !event_ids.contains(&event.event_id) {
            return None;
        }
        match &event.event {
            DomainEvent::ThreadContextRecallCompleted { record } => Some(record.clone()),
            _ => None,
        }
    })
}

fn find_recall(
    events: &[arcwise_contracts::EventEnvelope],
    recall_id: &arcwise_contracts::ThreadContextRecallId,
) -> Result<ThreadContextRecallRecord, ThreadContextError> {
    events
        .iter()
        .find_map(|event| match &event.event {
            DomainEvent::ThreadContextRecallCompleted { record }
                if &record.recall_id == recall_id =>
            {
                Some(record.clone())
            }
            _ => None,
        })
        .ok_or_else(|| ThreadContextError::RecallUnknown(recall_id.clone()))
}

fn find_model_context_by_events(
    events: &[arcwise_contracts::EventEnvelope],
    event_ids: &[EventId],
) -> Option<ModelContextSnapshot> {
    events.iter().find_map(|event| {
        if !event_ids.contains(&event.event_id) {
            return None;
        }
        match &event.event {
            DomainEvent::ModelContextAssembled { snapshot } => Some(snapshot.clone()),
            _ => None,
        }
    })
}

fn context_revision_trace_ref(
    revision_ref: &ThreadContextRevisionRef,
) -> Result<TraceRef, ThreadContextError> {
    TraceRef::parse(format!(
        "context:{}:{}/{}:{}",
        revision_ref.thread_id, revision_ref.namespace, revision_ref.key, revision_ref.revision
    ))
    .map_err(|error| ThreadContextError::Serialization(error.to_string()))
}

#[derive(Debug, Error)]
pub enum ThreadContextIndexError {
    #[error("Thread Context index lock is poisoned")]
    LockPoisoned,
    #[error("Thread Context index query must not be empty")]
    EmptyQuery,
    #[error("Thread Context index top_k is invalid")]
    InvalidTopK,
    #[error("Thread Context index token count overflowed")]
    TokenCountOverflow,
    #[error("Thread Context index entry {0:?} has no payload")]
    EntryPayloadMissing(ThreadContextRevisionRef),
    #[error("Thread Context index entry {0:?} payload hash does not match")]
    EntryHashMismatch(ThreadContextRevisionRef),
    #[error("Thread Context index entry {0:?} value kind does not match")]
    EntryValueKindMismatch(ThreadContextRevisionRef),
    #[error("Thread Context index serialization failed: {0}")]
    Serialization(String),
    #[error(transparent)]
    Ledger(#[from] crate::LedgerError),
    #[error(transparent)]
    Payload(#[from] PayloadStoreError),
    #[error(transparent)]
    ContextState(#[from] crate::ThreadContextStateError),
}

impl ThreadContextIndexError {
    fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum MemoryValidationError {
    #[error("memory event {0} must use Thread scope")]
    ThreadScopeRequired(EventId),
    #[error("Source {0} was created more than once")]
    SourceDuplicate(SourceRevisionRef),
    #[error("captured Source lineage subject is not a valid Source revision reference")]
    SourceNodeSubjectInvalid,
    #[error("Thread Context proposal {0} is invalid")]
    ProposalInvalid(ThreadContextProposalId),
    #[error("Thread Context proposal {0} origin is unknown")]
    ProposalOriginUnknown(ThreadContextProposalId),
    #[error("Thread Context proposal {0} origin does not match its Source revision")]
    ProposalOriginInvalid(ThreadContextProposalId),
    #[error("Thread Context proposal {0} origin was not committed before extraction")]
    ProposalOriginNotCommitted(ThreadContextProposalId),
    #[error("Thread Context proposal {0} was created more than once")]
    ProposalDuplicate(ThreadContextProposalId),
    #[error("Thread Context proposal {0} is unknown")]
    ProposalUnknown(ThreadContextProposalId),
    #[error("Thread Context proposal {0} was not committed before acceptance")]
    ProposalNotCommitted(ThreadContextProposalId),
    #[error("Thread Context proposal {0} does not match its Context revision")]
    ProposalRevisionMismatch(ThreadContextProposalId),
    #[error("Thread Context revision {0:?} was created more than once")]
    ContextRevisionDuplicate(ThreadContextRevisionRef),
    #[error("Thread Context proposal {0} acceptance is invalid")]
    ProposalAcceptanceInvalid(ThreadContextProposalId),
    #[error("Thread Context proposal {0} rejection is invalid")]
    ProposalRejectionInvalid(ThreadContextProposalId),
    #[error("Thread Context proposal {0} accepted revision has no committed lineage node")]
    ProposalLineageMissing(ThreadContextProposalId),
    #[error("Thread Context proposal {0} namespace authorization is invalid")]
    NamespaceAuthorizationInvalid(ThreadContextProposalId),
    #[error("Thread Context recall {0} record hash is invalid")]
    RecallHashInvalid(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} is invalid")]
    RecallInvalid(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} candidate is invalid")]
    RecallCandidateInvalid(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} candidate was not committed before recall")]
    RecallCandidateNotCommitted(arcwise_contracts::ThreadContextRecallId),
    #[error("incomplete Thread Context recall {0} cannot adopt a candidate")]
    IncompleteRecallAdopted(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} was created more than once")]
    RecallDuplicate(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} failure record is invalid")]
    RecallFailureInvalid(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} failure status does not match its result")]
    RecallFailureMismatch(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} is unknown")]
    RecallUnknown(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall {0} was not committed before Model Context assembly")]
    RecallNotCommitted(arcwise_contracts::ThreadContextRecallId),
    #[error("Model Context snapshot {0} hash is invalid")]
    ModelContextHashInvalid(ModelContextSnapshotId),
    #[error("Model Context snapshot {0} is invalid")]
    ModelContextInvalid(ModelContextSnapshotId),
    #[error("Model Context snapshot {0} was created more than once")]
    ModelContextDuplicate(ModelContextSnapshotId),
    #[error("model call references unknown Model Context snapshot {0}")]
    ModelCallSnapshotUnknown(ModelContextSnapshotId),
    #[error("model call does not match Model Context snapshot {0}")]
    ModelCallSnapshotInvalid(ModelContextSnapshotId),
    #[error("Model Context snapshot {0} was used by more than one model call")]
    ModelCallSnapshotAlreadyUsed(ModelContextSnapshotId),
}
