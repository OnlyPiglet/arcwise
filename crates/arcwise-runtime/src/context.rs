use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use arcwise_contracts::{
    ActorRef, CommandEnvelope, CommitPosition, DeleteThreadContextCommand, DomainEvent,
    EventEnvelope, EventId, EventScope, ForkThreadContextCommand, LineageNode, LineageNodeId,
    LineageNodeKind, PayloadPurpose, PutThreadContextCommand, ResolvedThreadContextEntry,
    SessionId, Sha256Digest, ThreadContextEntry, ThreadContextKey, ThreadContextModelUse,
    ThreadContextMutationReceipt, ThreadContextNamespaceGrant, ThreadContextRevisionRef,
    ThreadContextSnapshot, ThreadContextSnapshotRef, ThreadContextValue, ThreadId, Timestamp,
    TraceRef,
};
use thiserror::Error;

use crate::{
    EventProposal, KeyStore, LedgerError, PayloadStoreError, ProtectedPayloadStore, SqliteLedger,
};

pub(crate) const CONTEXT_MEDIA_TYPE: &str = "application/vnd.arcwise.thread-context+json";

#[derive(Clone, Debug)]
pub struct ThreadContextAccessPolicy {
    grants: Vec<ThreadContextNamespaceGrant>,
}

impl ThreadContextAccessPolicy {
    pub fn new(
        mut grants: Vec<ThreadContextNamespaceGrant>,
    ) -> Result<Self, ThreadContextAccessPolicyError> {
        for grant in &grants {
            grant.validate().map_err(|error| {
                ThreadContextAccessPolicyError::InvalidNamespace(error.to_string())
            })?;
            if grant.capabilities.is_empty() {
                return Err(ThreadContextAccessPolicyError::EmptyCapabilities);
            }
            let mut capabilities = grant.capabilities.clone();
            capabilities.sort_by_key(|capability| *capability as u8);
            capabilities.dedup();
            if capabilities.len() != grant.capabilities.len() {
                return Err(ThreadContextAccessPolicyError::DuplicateCapability);
            }
        }
        grants.sort_by(|left, right| {
            left.session_id
                .cmp(&right.session_id)
                .then_with(|| left.namespace.cmp(&right.namespace))
                .then_with(|| actor_sort_key(&left.actor).cmp(&actor_sort_key(&right.actor)))
        });
        Ok(Self { grants })
    }

    #[must_use]
    pub const fn user_managed() -> Self {
        Self { grants: Vec::new() }
    }

    pub(crate) fn allows(
        &self,
        session_id: &SessionId,
        actor: &ActorRef,
        namespace: &str,
        capability: arcwise_contracts::ThreadContextCapability,
    ) -> bool {
        if matches!(actor, ActorRef::User { .. }) {
            return true;
        }
        self.grants.iter().any(|grant| {
            &grant.session_id == session_id
                && &grant.actor == actor
                && grant.namespace == namespace
                && grant.allows(capability)
        })
    }

    pub(crate) fn require(
        &self,
        session_id: &SessionId,
        actor: &ActorRef,
        namespace: &str,
        capability: arcwise_contracts::ThreadContextCapability,
    ) -> Result<(), ThreadContextError> {
        if self.allows(session_id, actor, namespace, capability) {
            return Ok(());
        }
        Err(ThreadContextError::NamespaceDenied {
            namespace: namespace.to_owned(),
            capability,
        })
    }
}

fn actor_sort_key(actor: &ActorRef) -> String {
    match actor {
        ActorRef::Runtime => "runtime".to_owned(),
        ActorRef::User { subject_id } => format!("user:{subject_id}"),
        ActorRef::Model { resource_ref } => format!("model:{resource_ref}"),
        ActorRef::Tool { resource_ref } => format!("tool:{resource_ref}"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadContextConflictRevision {
    pub revision: u64,
    pub revision_ref: ThreadContextRevisionRef,
    pub previous_revision_ref: Option<ThreadContextRevisionRef>,
}

impl From<&ThreadContextEntry> for ThreadContextConflictRevision {
    fn from(entry: &ThreadContextEntry) -> Self {
        Self {
            revision: entry.revision_ref.revision,
            revision_ref: entry.revision_ref.clone(),
            previous_revision_ref: entry.previous_revision_ref.clone(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ThreadContextState {
    threads: BTreeMap<ThreadId, ContextThreadState>,
    as_of_commit_position: Option<CommitPosition>,
}

#[derive(Clone, Debug, Default)]
struct ContextThreadState {
    session_id: Option<SessionId>,
    snapshot_revision: u64,
    entries: BTreeMap<ThreadContextKey, ThreadContextEntry>,
    history: BTreeMap<ThreadContextKey, Vec<ThreadContextEntry>>,
    initialized: bool,
}

impl ThreadContextState {
    pub(crate) fn apply_events(
        &mut self,
        events: &[EventEnvelope],
    ) -> Result<(), ThreadContextStateError> {
        for envelope in events {
            self.apply_event(envelope)?;
            self.as_of_commit_position = Some(envelope.commit_position);
        }
        Ok(())
    }

    fn apply_event(&mut self, envelope: &EventEnvelope) -> Result<(), ThreadContextStateError> {
        match &envelope.event {
            DomainEvent::ThreadContextWritten { entry } => self.apply_entry(envelope, entry, false),
            DomainEvent::ThreadContextDeleted { entry } => self.apply_entry(envelope, entry, true),
            DomainEvent::ThreadContextForked {
                session_id,
                parent_snapshot_ref,
                ..
            } => self.apply_fork(envelope, session_id, parent_snapshot_ref),
            _ => Ok(()),
        }
    }

    fn apply_entry(
        &mut self,
        envelope: &EventEnvelope,
        entry: &ThreadContextEntry,
        expected_tombstone: bool,
    ) -> Result<(), ThreadContextStateError> {
        let thread_id = event_thread_id(envelope)?;
        if &entry.revision_ref.thread_id != thread_id || entry.write_event_id != envelope.event_id {
            return Err(ThreadContextStateError::EntryEventMismatch(
                envelope.event_id.clone(),
            ));
        }
        entry
            .logical_key()
            .validate()
            .map_err(|error| ThreadContextStateError::InvalidKey(error.to_string()))?;
        if entry.tombstone != expected_tombstone
            || (entry.tombstone && entry.value_payload_ref.is_some())
            || (!entry.tombstone && entry.value_payload_ref.is_none())
        {
            return Err(ThreadContextStateError::InvalidEntryShape(
                entry.revision_ref.clone(),
            ));
        }
        if entry.value_kind == arcwise_contracts::ThreadContextValueKind::SecureReference
            && entry.model_use != ThreadContextModelUse::UserExcluded
        {
            return Err(ThreadContextStateError::SecureReferenceModelUse(
                entry.revision_ref.clone(),
            ));
        }

        let thread = self.threads.entry(thread_id.clone()).or_default();
        if let Some(existing_session_id) = &thread.session_id
            && existing_session_id != &entry.session_id
        {
            return Err(ThreadContextStateError::SessionMismatch(thread_id.clone()));
        }
        let key = entry.logical_key();
        let current = thread.entries.get(&key);
        let expected_revision = current
            .map(|current| current.revision_ref.revision.saturating_add(1))
            .unwrap_or(1);
        let expected_previous = current.map(|current| current.revision_ref.clone());
        if entry.revision_ref.revision != expected_revision
            || entry.previous_revision_ref != expected_previous
        {
            return Err(ThreadContextStateError::RevisionChainInvalid(
                entry.revision_ref.clone(),
            ));
        }

        thread.session_id = Some(entry.session_id.clone());
        thread.snapshot_revision = thread
            .snapshot_revision
            .checked_add(1)
            .ok_or(ThreadContextStateError::RevisionOverflow)?;
        thread.entries.insert(key.clone(), entry.clone());
        thread.history.entry(key).or_default().push(entry.clone());
        thread.initialized = true;
        Ok(())
    }

    fn apply_fork(
        &mut self,
        envelope: &EventEnvelope,
        session_id: &SessionId,
        parent_snapshot_ref: &ThreadContextSnapshotRef,
    ) -> Result<(), ThreadContextStateError> {
        let child_thread_id = event_thread_id(envelope)?.clone();
        if child_thread_id == parent_snapshot_ref.thread_id {
            return Err(ThreadContextStateError::SelfFork(child_thread_id));
        }
        if self
            .threads
            .get(&child_thread_id)
            .is_some_and(|thread| thread.initialized)
        {
            return Err(ThreadContextStateError::ChildAlreadyInitialized(
                child_thread_id,
            ));
        }
        let parent = self.snapshot_at(
            &parent_snapshot_ref.thread_id,
            parent_snapshot_ref.as_of_commit_position,
        )?;
        if parent.as_ref() != *parent_snapshot_ref {
            return Err(ThreadContextStateError::ParentSnapshotMismatch(
                parent_snapshot_ref.thread_id.clone(),
            ));
        }
        if parent
            .entries
            .iter()
            .any(|entry| &entry.session_id != session_id)
        {
            return Err(ThreadContextStateError::SessionMismatch(
                parent_snapshot_ref.thread_id.clone(),
            ));
        }

        let mut child = ContextThreadState {
            session_id: Some(session_id.clone()),
            snapshot_revision: parent.snapshot_revision,
            entries: BTreeMap::new(),
            history: BTreeMap::new(),
            initialized: true,
        };
        for entry in parent.entries {
            let key = entry.logical_key();
            child.entries.insert(key.clone(), entry.clone());
            child.history.insert(key, vec![entry]);
        }
        self.threads.insert(child_thread_id, child);
        Ok(())
    }

    pub(crate) fn snapshot(
        &self,
        thread_id: &ThreadId,
    ) -> Result<ThreadContextSnapshot, ThreadContextStateError> {
        self.snapshot_at(thread_id, self.as_of_commit_position)
    }

    pub(crate) fn snapshot_at(
        &self,
        thread_id: &ThreadId,
        as_of_commit_position: Option<CommitPosition>,
    ) -> Result<ThreadContextSnapshot, ThreadContextStateError> {
        let thread = self.threads.get(thread_id);
        let snapshot_revision = thread.map_or(0, |thread| thread.snapshot_revision);
        let entries = thread
            .map(|thread| thread.entries.values().cloned().collect())
            .unwrap_or_default();
        ThreadContextSnapshot::new(
            thread_id.clone(),
            snapshot_revision,
            entries,
            as_of_commit_position,
        )
        .map_err(|error| ThreadContextStateError::Snapshot(error.to_string()))
    }

    pub(crate) fn current_entry(
        &self,
        thread_id: &ThreadId,
        key: &ThreadContextKey,
    ) -> Option<&ThreadContextEntry> {
        self.threads
            .get(thread_id)
            .and_then(|thread| thread.entries.get(key))
    }

    fn history(&self, thread_id: &ThreadId, key: &ThreadContextKey) -> Vec<ThreadContextEntry> {
        self.threads
            .get(thread_id)
            .and_then(|thread| thread.history.get(key))
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn thread_ids(&self) -> Vec<ThreadId> {
        self.threads.keys().cloned().collect()
    }
}

pub(crate) fn validate_canonical_context(
    existing: &[EventEnvelope],
    staged: &[EventEnvelope],
) -> Result<(), ThreadContextStateError> {
    let mut state = ThreadContextState::default();
    state.apply_events(existing)?;
    state.apply_events(staged)
}

pub struct ThreadContextRuntime<K: KeyStore> {
    pub(crate) ledger: Arc<SqliteLedger>,
    pub(crate) payloads: Arc<ProtectedPayloadStore<K>>,
    pub(crate) access_policy: ThreadContextAccessPolicy,
}

impl<K: KeyStore> ThreadContextRuntime<K> {
    #[must_use]
    pub fn new(ledger: Arc<SqliteLedger>, payloads: Arc<ProtectedPayloadStore<K>>) -> Self {
        Self {
            ledger,
            payloads,
            access_policy: ThreadContextAccessPolicy::user_managed(),
        }
    }

    #[must_use]
    pub fn new_with_policy(
        ledger: Arc<SqliteLedger>,
        payloads: Arc<ProtectedPayloadStore<K>>,
        access_policy: ThreadContextAccessPolicy,
    ) -> Self {
        Self {
            ledger,
            payloads,
            access_policy,
        }
    }

    pub(crate) fn require_access(
        &self,
        session_id: &SessionId,
        actor: &ActorRef,
        namespace: &str,
        capability: arcwise_contracts::ThreadContextCapability,
    ) -> Result<(), ThreadContextError> {
        if self
            .access_policy
            .allows(session_id, actor, namespace, capability)
        {
            return Ok(());
        }
        if capability == arcwise_contracts::ThreadContextCapability::Write
            && self.ledger.replay_all()?.iter().any(|event| {
                matches!(
                    &event.event,
                    DomainEvent::ThreadContextNamespaceAuthorized {
                        session_id: authorized_session,
                        actor: authorized_actor,
                        namespace: authorized_namespace,
                        ..
                    } if authorized_session == session_id
                        && authorized_actor == actor
                        && authorized_namespace == namespace
                )
            })
        {
            return Ok(());
        }
        self.access_policy
            .require(session_id, actor, namespace, capability)
    }

    pub fn put(
        &self,
        command: &CommandEnvelope<PutThreadContextCommand>,
    ) -> Result<ThreadContextMutationReceipt, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        command.payload.key.validate()?;
        self.require_access(
            &command.payload.session_id,
            &command.payload.written_by,
            &command.payload.key.namespace,
            arcwise_contracts::ThreadContextCapability::Write,
        )?;
        if let ThreadContextValue::Inline(value) = &command.payload.value
            && contains_secret(value)
        {
            return Err(ThreadContextError::SecretDetected);
        }
        let principal = actor_principal(&command.payload.written_by)?;
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt("thread_context.put", &principal, command)?
        {
            return self.mutation_receipt_from_existing(thread_id, &receipt.event_ids);
        }

        let state = self.rebuild_state()?;
        let current = state.current_entry(thread_id, &command.payload.key);
        ensure_session(&command.payload.session_id, current)?;
        ensure_expected_revision(command.payload.expected_revision, current)?;

        let value = command.payload.value.clone();
        let model_use = match &value {
            ThreadContextValue::SecureReference { secure_ref } => {
                validate_secure_reference(secure_ref)?;
                ThreadContextModelUse::UserExcluded
            }
            ThreadContextValue::Inline(_) => command.payload.model_use,
        };
        let value_bytes = serde_json::to_vec(&value).map_err(ThreadContextError::serialization)?;
        let descriptor = self.payloads.seal(
            &command.payload.session_id,
            PayloadPurpose::Context,
            CONTEXT_MEDIA_TYPE,
            &value_bytes,
        )?;
        let event_id = EventId::generate();
        let lineage_event_id = EventId::generate();
        let lineage_node_id = LineageNodeId::generate();
        let occurred_at = current_timestamp()?;
        let revision = next_revision(current)?;
        let entry = ThreadContextEntry {
            session_id: command.payload.session_id.clone(),
            revision_ref: ThreadContextRevisionRef {
                thread_id: thread_id.clone(),
                namespace: command.payload.key.namespace.clone(),
                key: command.payload.key.key.clone(),
                revision,
            },
            previous_revision_ref: current.map(|entry| entry.revision_ref.clone()),
            schema_ref: command.payload.schema_ref.clone(),
            value_kind: value.kind(),
            value_payload_ref: Some(descriptor.payload_ref.clone()),
            value_hash: descriptor.content_hash.clone(),
            evidence_refs: command.payload.evidence_refs.clone(),
            written_by: command.payload.written_by.clone(),
            write_event_id: event_id.clone(),
            created_at: occurred_at,
            tombstone: false,
            model_use,
            proposal_id: None,
            lineage_node_id: Some(lineage_node_id.clone()),
        };
        let value_code_point_length = u64::try_from(
            std::str::from_utf8(&value_bytes)
                .map_err(|_| {
                    ThreadContextError::Serialization(
                        "serialized Context value was not UTF-8".to_owned(),
                    )
                })?
                .chars()
                .count(),
        )
        .map_err(|_| ThreadContextError::SourceLengthOverflow)?;
        let lineage_node = LineageNode {
            node_id: lineage_node_id,
            kind: LineageNodeKind::ContextRevision,
            subject_ref: direct_context_trace_ref(&entry.revision_ref)?,
            content_hash: entry.value_hash.clone(),
            content_code_point_length: Some(value_code_point_length),
            schema_ref: Some(entry.schema_ref.clone()),
            producer_trace_event_id: None,
            created_by_event_id: lineage_event_id.clone(),
            created_at: occurred_at,
        };
        self.ledger.commit_command(
            "thread_context.put",
            &principal,
            command,
            vec![
                EventProposal {
                    event_id,
                    scope: command.scope.clone(),
                    run_id: None,
                    turn_id: None,
                    payload_refs: vec![descriptor.payload_ref],
                    event: DomainEvent::ThreadContextWritten {
                        entry: entry.clone(),
                    },
                    occurred_at,
                },
                EventProposal {
                    event_id: lineage_event_id,
                    scope: command.scope.clone(),
                    run_id: None,
                    turn_id: None,
                    payload_refs: Vec::new(),
                    event: DomainEvent::LineageNodeCreated(lineage_node),
                    occurred_at,
                },
            ],
        )?;
        Ok(ThreadContextMutationReceipt {
            entry,
            snapshot: self.rebuild_state()?.snapshot(thread_id)?,
        })
    }

    pub fn delete(
        &self,
        command: &CommandEnvelope<DeleteThreadContextCommand>,
    ) -> Result<ThreadContextMutationReceipt, ThreadContextError> {
        let thread_id = command_thread_id(command)?;
        command.payload.key.validate()?;
        self.require_access(
            &command.payload.session_id,
            &command.payload.deleted_by,
            &command.payload.key.namespace,
            arcwise_contracts::ThreadContextCapability::Delete,
        )?;
        let principal = actor_principal(&command.payload.deleted_by)?;
        if let Some(receipt) =
            self.ledger
                .existing_command_receipt("thread_context.delete", &principal, command)?
        {
            return self.mutation_receipt_from_existing(thread_id, &receipt.event_ids);
        }
        let state = self.rebuild_state()?;
        let current = state.current_entry(thread_id, &command.payload.key);
        ensure_session(&command.payload.session_id, current)?;
        ensure_expected_revision(Some(command.payload.expected_revision), current)?;
        let current = current.ok_or(ThreadContextError::RevisionConflict {
            expected: Some(command.payload.expected_revision),
            current: None,
        })?;
        let event_id = EventId::generate();
        let occurred_at = current_timestamp()?;
        let entry = ThreadContextEntry {
            session_id: command.payload.session_id.clone(),
            revision_ref: ThreadContextRevisionRef {
                thread_id: thread_id.clone(),
                namespace: command.payload.key.namespace.clone(),
                key: command.payload.key.key.clone(),
                revision: next_revision(Some(current))?,
            },
            previous_revision_ref: Some(current.revision_ref.clone()),
            schema_ref: current.schema_ref.clone(),
            value_kind: current.value_kind,
            value_payload_ref: None,
            value_hash: Sha256Digest::hash_bytes(b"thread-context-tombstone-v1"),
            evidence_refs: current.evidence_refs.clone(),
            written_by: command.payload.deleted_by.clone(),
            write_event_id: event_id.clone(),
            created_at: occurred_at,
            tombstone: true,
            model_use: ThreadContextModelUse::UserExcluded,
            proposal_id: None,
            lineage_node_id: None,
        };
        self.ledger.commit_command(
            "thread_context.delete",
            &principal,
            command,
            vec![EventProposal {
                event_id,
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextDeleted {
                    entry: entry.clone(),
                },
                occurred_at,
            }],
        )?;
        Ok(ThreadContextMutationReceipt {
            entry,
            snapshot: self.rebuild_state()?.snapshot(thread_id)?,
        })
    }

    pub fn fork(
        &self,
        command: &CommandEnvelope<ForkThreadContextCommand>,
    ) -> Result<ThreadContextSnapshot, ThreadContextError> {
        let child_thread_id = command_thread_id(command)?;
        if child_thread_id == &command.payload.parent_thread_id {
            return Err(ThreadContextError::SelfFork(child_thread_id.clone()));
        }
        let principal = actor_principal(&command.payload.forked_by)?;
        if self
            .ledger
            .existing_command_receipt("thread_context.fork", &principal, command)?
            .is_some()
        {
            return self.snapshot(child_thread_id);
        }
        let state = self.rebuild_state()?;
        if state
            .threads
            .get(child_thread_id)
            .is_some_and(|thread| thread.initialized)
        {
            return Err(ThreadContextError::ChildAlreadyInitialized(
                child_thread_id.clone(),
            ));
        }
        let parent_snapshot = state.snapshot(&command.payload.parent_thread_id)?;
        if parent_snapshot
            .entries
            .iter()
            .any(|entry| entry.session_id != command.payload.session_id)
        {
            return Err(ThreadContextError::SessionMismatch);
        }
        let occurred_at = current_timestamp()?;
        self.ledger.commit_command(
            "thread_context.fork",
            &principal,
            command,
            vec![EventProposal {
                event_id: EventId::generate(),
                scope: command.scope.clone(),
                run_id: None,
                turn_id: None,
                payload_refs: Vec::new(),
                event: DomainEvent::ThreadContextForked {
                    session_id: command.payload.session_id.clone(),
                    parent_snapshot_ref: parent_snapshot.as_ref(),
                    forked_by: command.payload.forked_by.clone(),
                },
                occurred_at,
            }],
        )?;
        self.snapshot(child_thread_id)
    }

    pub fn get(
        &self,
        thread_id: &ThreadId,
        key: &ThreadContextKey,
    ) -> Result<Option<ResolvedThreadContextEntry>, ThreadContextError> {
        key.validate()?;
        let state = self.rebuild_state()?;
        state
            .current_entry(thread_id, key)
            .map(|entry| self.resolve_entry(entry))
            .transpose()
    }

    pub fn history(
        &self,
        thread_id: &ThreadId,
        key: &ThreadContextKey,
    ) -> Result<Vec<ThreadContextEntry>, ThreadContextError> {
        key.validate()?;
        Ok(self.rebuild_state()?.history(thread_id, key))
    }

    pub fn snapshot(
        &self,
        thread_id: &ThreadId,
    ) -> Result<ThreadContextSnapshot, ThreadContextError> {
        Ok(self.rebuild_state()?.snapshot(thread_id)?)
    }

    pub fn model_entries(
        &self,
        thread_id: &ThreadId,
        session_id: &SessionId,
        actor: &ActorRef,
        namespaces: &[String],
    ) -> Result<Vec<ResolvedThreadContextEntry>, ThreadContextError> {
        let state = self.rebuild_state()?;
        let snapshot = state.snapshot(thread_id)?;
        let mut resolved = Vec::new();
        for entry in snapshot.entries {
            if entry.tombstone
                || entry.model_use != ThreadContextModelUse::Allowed
                || !namespaces.contains(&entry.revision_ref.namespace)
            {
                continue;
            }
            self.require_access(
                session_id,
                actor,
                &entry.revision_ref.namespace,
                arcwise_contracts::ThreadContextCapability::Read,
            )?;
            self.require_access(
                session_id,
                actor,
                &entry.revision_ref.namespace,
                arcwise_contracts::ThreadContextCapability::ModelUse,
            )?;
            resolved.push(self.resolve_entry(&entry)?);
        }
        Ok(resolved)
    }

    pub fn rebuild_snapshot(
        &self,
        thread_id: &ThreadId,
    ) -> Result<ThreadContextSnapshot, ThreadContextError> {
        self.snapshot(thread_id)
    }

    pub(crate) fn rebuild_state(&self) -> Result<ThreadContextState, ThreadContextError> {
        let mut state = ThreadContextState::default();
        state.apply_events(&self.ledger.replay_all()?)?;
        Ok(state)
    }

    pub(crate) fn rebuild_state_at(
        &self,
        as_of_commit_position: Option<CommitPosition>,
    ) -> Result<ThreadContextState, ThreadContextError> {
        let events = self.ledger.replay_all()?;
        let end = match as_of_commit_position {
            None => 0,
            Some(position) => {
                let end = events.partition_point(|event| event.commit_position <= position);
                if end == 0 || events[end - 1].commit_position != position {
                    return Err(ThreadContextError::CommitPositionUnknown(position));
                }
                end
            }
        };
        let mut state = ThreadContextState::default();
        state.apply_events(&events[..end])?;
        Ok(state)
    }

    pub(crate) fn resolve_entry(
        &self,
        entry: &ThreadContextEntry,
    ) -> Result<ResolvedThreadContextEntry, ThreadContextError> {
        let value = entry
            .value_payload_ref
            .as_ref()
            .map(|payload_ref| {
                let bytes =
                    self.payloads
                        .open(payload_ref, &entry.session_id, PayloadPurpose::Context)?;
                if Sha256Digest::hash_bytes(&bytes) != entry.value_hash {
                    return Err(ThreadContextError::ValueHashMismatch(
                        entry.revision_ref.clone(),
                    ));
                }
                serde_json::from_slice(&bytes).map_err(ThreadContextError::serialization)
            })
            .transpose()?;
        Ok(ResolvedThreadContextEntry {
            entry: entry.clone(),
            value,
        })
    }

    pub(crate) fn mutation_receipt_from_existing(
        &self,
        thread_id: &ThreadId,
        event_ids: &[EventId],
    ) -> Result<ThreadContextMutationReceipt, ThreadContextError> {
        let events = self.ledger.replay_all()?;
        let entry = events
            .iter()
            .filter(|event| event_ids.contains(&event.event_id))
            .find_map(|event| match &event.event {
                DomainEvent::ThreadContextWritten { entry }
                | DomainEvent::ThreadContextDeleted { entry } => Some(entry.clone()),
                _ => None,
            })
            .ok_or(ThreadContextError::CommittedEventMissing)?;
        let mut state = ThreadContextState::default();
        state.apply_events(&events)?;
        Ok(ThreadContextMutationReceipt {
            entry,
            snapshot: state.snapshot(thread_id)?,
        })
    }
}

pub(crate) fn command_thread_id<T>(
    command: &CommandEnvelope<T>,
) -> Result<&ThreadId, ThreadContextError> {
    match &command.scope {
        EventScope::Thread(thread_id) => Ok(thread_id),
        _ => Err(ThreadContextError::ThreadScopeRequired),
    }
}

fn event_thread_id(envelope: &EventEnvelope) -> Result<&ThreadId, ThreadContextStateError> {
    match &envelope.scope {
        EventScope::Thread(thread_id) => Ok(thread_id),
        _ => Err(ThreadContextStateError::ThreadScopeRequired(
            envelope.event_id.clone(),
        )),
    }
}

pub(crate) fn ensure_expected_revision(
    expected: Option<u64>,
    current: Option<&ThreadContextEntry>,
) -> Result<(), ThreadContextError> {
    let matches = match (expected, current) {
        (None, None) => true,
        (Some(expected), Some(current)) => expected == current.revision_ref.revision,
        _ => false,
    };
    if matches {
        return Ok(());
    }
    Err(ThreadContextError::RevisionConflict {
        expected,
        current: current.map(|entry| Box::new(ThreadContextConflictRevision::from(entry))),
    })
}

fn ensure_session(
    expected: &SessionId,
    current: Option<&ThreadContextEntry>,
) -> Result<(), ThreadContextError> {
    if current.is_some_and(|entry| &entry.session_id != expected) {
        return Err(ThreadContextError::SessionMismatch);
    }
    Ok(())
}

pub(crate) fn next_revision(
    current: Option<&ThreadContextEntry>,
) -> Result<u64, ThreadContextError> {
    current.map_or(Ok(1), |entry| {
        entry
            .revision_ref
            .revision
            .checked_add(1)
            .ok_or(ThreadContextError::RevisionOverflow)
    })
}

pub(crate) fn actor_principal(actor: &ActorRef) -> Result<String, ThreadContextError> {
    serde_json::to_string(actor).map_err(ThreadContextError::serialization)
}

fn direct_context_trace_ref(
    revision_ref: &ThreadContextRevisionRef,
) -> Result<TraceRef, ThreadContextError> {
    TraceRef::parse(format!(
        "context:{}:{}/{}:{}",
        revision_ref.thread_id, revision_ref.namespace, revision_ref.key, revision_ref.revision
    ))
    .map_err(|error| ThreadContextError::Serialization(error.to_string()))
}

pub(crate) fn validate_secure_reference(value: &str) -> Result<(), ThreadContextError> {
    let identifier = value.strip_prefix("credential://");
    if identifier.is_none()
        || value.len() > 512
        || value.chars().any(|character| character.is_control())
        || identifier.is_some_and(|identifier| {
            identifier.is_empty()
                || identifier.chars().any(|character| {
                    !(character.is_ascii_alphanumeric()
                        || matches!(character, '.' | '/' | '_' | '-'))
                })
        })
    {
        return Err(ThreadContextError::InvalidSecureReference);
    }
    Ok(())
}

pub(crate) fn contains_secret(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => object.iter().any(|(key, value)| {
            let normalized = key
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>();
            matches!(
                normalized.as_str(),
                "password"
                    | "passwd"
                    | "apikey"
                    | "apitoken"
                    | "accesstoken"
                    | "refreshtoken"
                    | "clientsecret"
                    | "privatekey"
                    | "secretkey"
                    | "credential"
                    | "credentials"
            ) || contains_secret(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(contains_secret),
        serde_json::Value::String(value) => looks_like_secret_string(value),
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
            false
        }
    }
}

fn looks_like_secret_string(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.contains("-----BEGIN PRIVATE KEY-----")
        || trimmed.contains("-----BEGIN RSA PRIVATE KEY-----")
        || trimmed.starts_with("Bearer ")
        || (trimmed.starts_with("sk-") && trimmed.len() >= 12)
        || trimmed.starts_with("ghp_")
        || trimmed.starts_with("github_pat_")
        || trimmed.starts_with("xoxb-")
        || (trimmed.starts_with("AKIA") && trimmed.len() == 20)
}

pub(crate) fn current_timestamp() -> Result<Timestamp, ThreadContextError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| ThreadContextError::Clock(error.to_string()))?;
    let millis =
        i64::try_from(elapsed.as_millis()).map_err(|_| ThreadContextError::ClockOverflow)?;
    Ok(Timestamp::from_unix_millis(millis))
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ThreadContextStateError {
    #[error("Thread Context event {0} must use Thread scope")]
    ThreadScopeRequired(EventId),
    #[error("Thread Context entry does not match event {0}")]
    EntryEventMismatch(EventId),
    #[error("Thread Context key is invalid: {0}")]
    InvalidKey(String),
    #[error("Thread Context entry {0:?} has an invalid payload or tombstone shape")]
    InvalidEntryShape(ThreadContextRevisionRef),
    #[error("secure Context reference {0:?} must be excluded from Model Context")]
    SecureReferenceModelUse(ThreadContextRevisionRef),
    #[error("Thread Context session does not match Thread {0}")]
    SessionMismatch(ThreadId),
    #[error("Thread Context revision chain is invalid at {0:?}")]
    RevisionChainInvalid(ThreadContextRevisionRef),
    #[error("Thread Context revision overflowed")]
    RevisionOverflow,
    #[error("Thread {0} cannot fork itself")]
    SelfFork(ThreadId),
    #[error("child Thread {0} already has Context state")]
    ChildAlreadyInitialized(ThreadId),
    #[error("parent Thread {0} snapshot does not match the fork record")]
    ParentSnapshotMismatch(ThreadId),
    #[error("Thread Context snapshot failed: {0}")]
    Snapshot(String),
}

#[derive(Debug, Error)]
pub enum ThreadContextError {
    #[error("Thread Context commands require Thread scope")]
    ThreadScopeRequired,
    #[error("Thread Context revision conflict: expected {expected:?}, current {current:?}")]
    RevisionConflict {
        expected: Option<u64>,
        current: Option<Box<ThreadContextConflictRevision>>,
    },
    #[error("Thread Context revision overflowed")]
    RevisionOverflow,
    #[error("Thread {0} cannot fork itself")]
    SelfFork(ThreadId),
    #[error("child Thread {0} already has Context state")]
    ChildAlreadyInitialized(ThreadId),
    #[error("Thread Context session does not match")]
    SessionMismatch,
    #[error("Thread Context namespace {namespace} does not allow {capability:?}")]
    NamespaceDenied {
        namespace: String,
        capability: arcwise_contracts::ThreadContextCapability,
    },
    #[error("secret content cannot be stored in Thread Context")]
    SecretDetected,
    #[error("secure Context reference is invalid")]
    InvalidSecureReference,
    #[error("Thread Context value hash does not match revision {0:?}")]
    ValueHashMismatch(ThreadContextRevisionRef),
    #[error("committed Thread Context event is missing")]
    CommittedEventMissing,
    #[error("Thread Context commit position {0:?} is unknown")]
    CommitPositionUnknown(CommitPosition),
    #[error("Source {0} is unknown")]
    SourceUnknown(arcwise_contracts::SourceRevisionRef),
    #[error("Source belongs to another Thread")]
    SourceScopeMismatch,
    #[error("Source payload {0} is unknown")]
    SourcePayloadUnknown(arcwise_contracts::PayloadRef),
    #[error("Source payload descriptor does not match its committed revision")]
    SourceDescriptorMismatch,
    #[error("Source media type {0} cannot be used for text extraction")]
    SourceMediaTypeUnsupported(String),
    #[error("Source text is not valid UTF-8")]
    SourceTextInvalid,
    #[error("Source text length overflowed")]
    SourceLengthOverflow,
    #[error("Source text length does not match its committed revision")]
    SourceLengthMismatch,
    #[error("Thread Context origin range is invalid: {0}")]
    OriginRange(String),
    #[error("Source {0} has no matching committed lineage node")]
    SourceLineageMissing(arcwise_contracts::SourceRevisionRef),
    #[error("Thread Context proposal {0} is unknown")]
    ProposalUnknown(arcwise_contracts::ThreadContextProposalId),
    #[error("Thread Context proposal {0} is already accepted or rejected")]
    ProposalAlreadyTerminal(arcwise_contracts::ThreadContextProposalId),
    #[error("Thread Context proposal belongs to another Session or Thread")]
    ProposalContextMismatch,
    #[error("Thread Context proposal has no protected value payload")]
    ProposalPayloadMissing,
    #[error("only a user can reject a Thread Context proposal")]
    ProposalRejectionDenied,
    #[error("Thread Context proposal rejection reason is invalid")]
    ProposalRejectionReasonInvalid,
    #[error("Thread Context proposal kind {0:?} is not supported by this acceptance path")]
    UnsupportedProposalKind(arcwise_contracts::ThreadContextProposalKind),
    #[error("Thread Context recall query is invalid")]
    RecallQueryInvalid,
    #[error("Thread Context recall top_k is invalid")]
    RecallTopKInvalid,
    #[error("Thread Context recall repeats a namespace")]
    RecallNamespaceDuplicate,
    #[error("required Thread Context recall is incomplete: {status:?}")]
    RecallIncomplete {
        status: arcwise_contracts::ThreadContextIndexStatus,
    },
    #[error("Thread Context recall {0} is unknown")]
    RecallUnknown(arcwise_contracts::ThreadContextRecallId),
    #[error("Thread Context recall belongs to another execution context")]
    RecallContextMismatch,
    #[error("adopted Thread Context revision {0:?} is no longer current")]
    AdoptedRevisionStale(ThreadContextRevisionRef),
    #[error("Thread Context revision {0:?} has no value payload")]
    ValuePayloadMissing(ThreadContextRevisionRef),
    #[error("Thread Context revision {0:?} has no complete lineage")]
    ContextLineageMissing(ThreadContextRevisionRef),
    #[error("Model Context token accounting overflowed")]
    TokenBudgetOverflow,
    #[error("Model Context needs {required} tokens but budget is {budget}")]
    TokenBudgetExceeded { required: u64, budget: u64 },
    #[error("Model Context snapshot {0} is unknown")]
    ModelContextUnknown(arcwise_contracts::ModelContextSnapshotId),
    #[error("Model Context snapshot is invalid: {0}")]
    ModelContextInvalid(String),
    #[error("Model Context segment has no rendered payload")]
    ModelContextPayloadMissing,
    #[error("system clock failed: {0}")]
    Clock(String),
    #[error("system clock value is outside the supported range")]
    ClockOverflow,
    #[error("Thread Context serialization failed: {0}")]
    Serialization(String),
    #[error(transparent)]
    Key(#[from] arcwise_contracts::ThreadContextKeyError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Payload(#[from] PayloadStoreError),
    #[error(transparent)]
    State(#[from] ThreadContextStateError),
    #[error(transparent)]
    Index(#[from] crate::ThreadContextIndexError),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ThreadContextAccessPolicyError {
    #[error("Thread Context grant namespace is invalid: {0}")]
    InvalidNamespace(String),
    #[error("Thread Context grant must include at least one capability")]
    EmptyCapabilities,
    #[error("Thread Context grant repeats a capability")]
    DuplicateCapability,
}

impl ThreadContextError {
    pub(crate) fn serialization(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}
