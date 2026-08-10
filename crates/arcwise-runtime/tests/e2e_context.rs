use std::sync::Arc;

use arcwise_contracts::{
    ActorRef, ClientInstanceId, CommandEnvelope, CommandId, EventScope, IdempotencyKey,
    PayloadPurpose, PutThreadContextCommand, RequestId, SchemaRef, SessionId,
    ThreadContextCapability, ThreadContextKey, ThreadContextModelUse, ThreadContextNamespaceGrant,
    ThreadContextValue, ThreadId,
};
use arcwise_runtime::{
    InMemoryKeyStore, ProtectedPayloadStore, SqliteLedger, ThreadContextAccessPolicy,
    ThreadContextError, ThreadContextRuntime,
};
use serde_json::json;

#[test]
fn context_put_delete_and_replay_are_append_only_and_deterministic() {
    let fixture = Fixture::new();
    let thread_id = ThreadId::parse("thread-context-main").into_valid();
    let key = ThreadContextKey::new("project", "constraints").into_valid();

    let first = fixture
        .runtime
        .put(&put_command(
            "put-1",
            &fixture.session_id,
            &thread_id,
            key.clone(),
            None,
            json!({"platform": "macOS 26+"}),
        ))
        .into_valid();
    assert_eq!(first.entry.revision_ref.revision, 1);
    assert!(first.entry.previous_revision_ref.is_none());
    assert!(!first.entry.tombstone);

    let second = fixture
        .runtime
        .put(&put_command(
            "put-2",
            &fixture.session_id,
            &thread_id,
            key.clone(),
            Some(1),
            json!({"platform": "macOS 26+", "arch": "arm64"}),
        ))
        .into_valid();
    assert_eq!(second.entry.revision_ref.revision, 2);
    assert_eq!(
        second.entry.previous_revision_ref.as_ref(),
        Some(&first.entry.revision_ref)
    );

    let deleted = fixture
        .runtime
        .delete(&delete_command(
            "delete-3",
            &fixture.session_id,
            &thread_id,
            key.clone(),
            2,
        ))
        .into_valid();
    assert_eq!(deleted.entry.revision_ref.revision, 3);
    assert!(deleted.entry.tombstone);
    assert!(deleted.entry.value_payload_ref.is_none());

    let snapshot = fixture.runtime.snapshot(&thread_id).into_valid();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0], deleted.entry);
    snapshot.validate_hash().into_valid();

    let replayed = fixture.runtime.rebuild_snapshot(&thread_id).into_valid();
    assert_eq!(replayed, snapshot);
    assert_eq!(context_mutation_count(&fixture.ledger), 3);

    let history = fixture.runtime.history(&thread_id, &key).into_valid();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].revision_ref.revision, 1);
    assert_eq!(history[1].revision_ref.revision, 2);
    assert_eq!(history[2].revision_ref.revision, 3);
}

#[test]
fn stale_expected_revision_fails_without_committing_or_sealing_a_new_value() {
    let fixture = Fixture::new();
    let thread_id = ThreadId::parse("thread-context-conflict").into_valid();
    let key = ThreadContextKey::new("project", "goal").into_valid();
    let first = fixture
        .runtime
        .put(&put_command(
            "conflict-put-1",
            &fixture.session_id,
            &thread_id,
            key.clone(),
            None,
            json!("ship provenance"),
        ))
        .into_valid();
    fixture
        .runtime
        .put(&put_command(
            "conflict-put-2",
            &fixture.session_id,
            &thread_id,
            key.clone(),
            Some(1),
            json!("ship provenance and memory"),
        ))
        .into_valid();

    let payload_count_before = fixture
        .ledger
        .payload_count_for_purpose(PayloadPurpose::Context)
        .into_valid();
    let result = fixture.runtime.put(&put_command(
        "conflict-put-stale",
        &fixture.session_id,
        &thread_id,
        key,
        Some(1),
        json!("overwrite a newer revision"),
    ));

    assert!(matches!(
        result,
        Err(ThreadContextError::RevisionConflict {
            expected: Some(1),
            current: Some(ref current),
        }) if current.revision == 2 && current.previous_revision_ref.as_ref() == Some(&first.entry.revision_ref)
    ));
    assert_eq!(context_mutation_count(&fixture.ledger), 2);
    assert_eq!(
        fixture
            .ledger
            .payload_count_for_purpose(PayloadPurpose::Context)
            .into_valid(),
        payload_count_before
    );
}

#[test]
fn thread_fork_inherits_exact_snapshot_then_uses_copy_on_write() {
    let fixture = Fixture::new();
    let parent_id = ThreadId::parse("thread-context-parent").into_valid();
    let child_id = ThreadId::parse("thread-context-child").into_valid();
    let key = ThreadContextKey::new("project", "constraint").into_valid();
    let inherited = fixture
        .runtime
        .put(&put_command(
            "fork-parent-put",
            &fixture.session_id,
            &parent_id,
            key.clone(),
            None,
            json!("origin coverage is strict"),
        ))
        .into_valid();

    let forked = fixture
        .runtime
        .fork(&fork_command(
            "fork-child",
            &fixture.session_id,
            &parent_id,
            &child_id,
        ))
        .into_valid();
    assert_eq!(forked.entries.len(), 1);
    assert_eq!(forked.entries[0].revision_ref, inherited.entry.revision_ref);

    fixture
        .runtime
        .put(&put_command(
            "fork-parent-update",
            &fixture.session_id,
            &parent_id,
            key.clone(),
            Some(1),
            json!("parent changed after fork"),
        ))
        .into_valid();
    let child_update = fixture
        .runtime
        .put(&put_command(
            "fork-child-update",
            &fixture.session_id,
            &child_id,
            key.clone(),
            Some(1),
            json!("child changed independently"),
        ))
        .into_valid();

    assert_eq!(child_update.entry.revision_ref.thread_id, child_id);
    assert_eq!(child_update.entry.revision_ref.revision, 2);
    assert_eq!(
        child_update.entry.previous_revision_ref.as_ref(),
        Some(&inherited.entry.revision_ref)
    );
    assert_eq!(
        fixture
            .runtime
            .get(&parent_id, &key)
            .into_valid()
            .into_valid()
            .value,
        Some(ThreadContextValue::Inline(json!(
            "parent changed after fork"
        )))
    );
    assert_eq!(
        fixture
            .runtime
            .get(&child_id, &key)
            .into_valid()
            .into_valid()
            .value,
        Some(ThreadContextValue::Inline(json!(
            "child changed independently"
        )))
    );

    let rebuilt_child = fixture.runtime.rebuild_snapshot(&child_id).into_valid();
    assert_eq!(
        rebuilt_child,
        fixture.runtime.snapshot(&child_id).into_valid()
    );
    rebuilt_child.validate_hash().into_valid();
}

#[test]
fn namespace_secret_and_model_use_rules_fail_closed_before_commit() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let payloads = Arc::new(
        ProtectedPayloadStore::new(
            directory.path(),
            ledger.clone(),
            Arc::new(InMemoryKeyStore::new()),
        )
        .into_valid(),
    );
    let session_id = SessionId::parse("session-context-policy").into_valid();
    let expert = ActorRef::Model {
        resource_ref: "expert-project-planner-v1".to_owned(),
    };
    let policy = ThreadContextAccessPolicy::new(vec![ThreadContextNamespaceGrant {
        session_id: session_id.clone(),
        actor: expert.clone(),
        namespace: "project".to_owned(),
        capabilities: vec![
            ThreadContextCapability::Read,
            ThreadContextCapability::Write,
            ThreadContextCapability::ModelUse,
        ],
    }])
    .into_valid();
    let runtime = ThreadContextRuntime::new_with_policy(ledger.clone(), payloads, policy);
    let thread_id = ThreadId::parse("thread-context-policy").into_valid();

    let denied = runtime.put(&put_command_as(
        "policy-denied",
        &session_id,
        &thread_id,
        ThreadContextKey::new("private", "note").into_valid(),
        None,
        json!("must not be stored"),
        PutCommandOptions {
            actor: expert.clone(),
            model_use: ThreadContextModelUse::Allowed,
        },
    ));
    assert!(matches!(
        denied,
        Err(ThreadContextError::NamespaceDenied { .. })
    ));

    let secret = runtime.put(&put_command_as(
        "policy-secret",
        &session_id,
        &thread_id,
        ThreadContextKey::new("project", "credentials").into_valid(),
        None,
        json!({"api_token": "sk-do-not-persist-this-value"}),
        PutCommandOptions {
            actor: expert.clone(),
            model_use: ThreadContextModelUse::Allowed,
        },
    ));
    assert!(matches!(secret, Err(ThreadContextError::SecretDetected)));
    assert_eq!(ledger.event_count().into_valid(), 0);
    assert_eq!(
        ledger
            .payload_count_for_purpose(PayloadPurpose::Context)
            .into_valid(),
        0
    );

    let secure = runtime
        .put(&CommandEnvelope {
            request_id: RequestId::parse("request-policy-secure").into_valid(),
            command_id: CommandId::parse("command-policy-secure").into_valid(),
            idempotency_key: IdempotencyKey::parse("idempotency-policy-secure").into_valid(),
            client_instance_id: ClientInstanceId::parse("client-context-tests").into_valid(),
            scope: EventScope::Thread(thread_id.clone()),
            expected_scope_sequence: None,
            session_control_lease: None,
            payload: PutThreadContextCommand {
                session_id: session_id.clone(),
                key: ThreadContextKey::new("project", "credential_ref").into_valid(),
                schema_ref: SchemaRef::parse("schema-secure-reference-v1").into_valid(),
                value: ThreadContextValue::SecureReference {
                    secure_ref: "credential://local/project-api".to_owned(),
                },
                expected_revision: None,
                model_use: ThreadContextModelUse::Allowed,
                evidence_refs: Vec::new(),
                written_by: expert.clone(),
            },
        })
        .into_valid();
    assert_eq!(secure.entry.model_use, ThreadContextModelUse::UserExcluded);
    assert!(
        runtime
            .model_entries(&thread_id, &session_id, &expert, &["project".to_owned()])
            .into_valid()
            .is_empty()
    );

    let delete_denied = runtime.delete(&CommandEnvelope {
        request_id: RequestId::parse("request-policy-delete").into_valid(),
        command_id: CommandId::parse("command-policy-delete").into_valid(),
        idempotency_key: IdempotencyKey::parse("idempotency-policy-delete").into_valid(),
        client_instance_id: ClientInstanceId::parse("client-context-tests").into_valid(),
        scope: EventScope::Thread(thread_id),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload: arcwise_contracts::DeleteThreadContextCommand {
            session_id,
            key: ThreadContextKey::new("project", "credential_ref").into_valid(),
            expected_revision: 1,
            deleted_by: expert,
        },
    });
    assert!(matches!(
        delete_denied,
        Err(ThreadContextError::NamespaceDenied { .. })
    ));
    assert_eq!(context_mutation_count(&ledger), 1);
}

struct Fixture {
    ledger: Arc<SqliteLedger>,
    runtime: ThreadContextRuntime<InMemoryKeyStore>,
    session_id: SessionId,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().into_valid().keep();
        let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
        let payloads = Arc::new(
            ProtectedPayloadStore::new(
                directory,
                ledger.clone(),
                Arc::new(InMemoryKeyStore::new()),
            )
            .into_valid(),
        );
        let runtime = ThreadContextRuntime::new(ledger.clone(), payloads);
        Self {
            ledger,
            runtime,
            session_id: SessionId::parse("session-context").into_valid(),
        }
    }
}

fn put_command(
    id: &str,
    session_id: &SessionId,
    thread_id: &ThreadId,
    key: ThreadContextKey,
    expected_revision: Option<u64>,
    value: serde_json::Value,
) -> CommandEnvelope<PutThreadContextCommand> {
    put_command_as(
        id,
        session_id,
        thread_id,
        key,
        expected_revision,
        value,
        PutCommandOptions {
            actor: local_user(),
            model_use: ThreadContextModelUse::Allowed,
        },
    )
}

struct PutCommandOptions {
    actor: ActorRef,
    model_use: ThreadContextModelUse,
}

fn put_command_as(
    id: &str,
    session_id: &SessionId,
    thread_id: &ThreadId,
    key: ThreadContextKey,
    expected_revision: Option<u64>,
    value: serde_json::Value,
    options: PutCommandOptions,
) -> CommandEnvelope<PutThreadContextCommand> {
    command(
        id,
        thread_id,
        PutThreadContextCommand {
            session_id: session_id.clone(),
            key,
            schema_ref: SchemaRef::parse("schema-context-v1").into_valid(),
            value: ThreadContextValue::Inline(value),
            expected_revision,
            model_use: options.model_use,
            evidence_refs: Vec::new(),
            written_by: options.actor,
        },
    )
}

fn delete_command(
    id: &str,
    session_id: &SessionId,
    thread_id: &ThreadId,
    key: ThreadContextKey,
    expected_revision: u64,
) -> CommandEnvelope<arcwise_contracts::DeleteThreadContextCommand> {
    command(
        id,
        thread_id,
        arcwise_contracts::DeleteThreadContextCommand {
            session_id: session_id.clone(),
            key,
            expected_revision,
            deleted_by: local_user(),
        },
    )
}

fn fork_command(
    id: &str,
    session_id: &SessionId,
    parent_thread_id: &ThreadId,
    child_thread_id: &ThreadId,
) -> CommandEnvelope<arcwise_contracts::ForkThreadContextCommand> {
    command(
        id,
        child_thread_id,
        arcwise_contracts::ForkThreadContextCommand {
            session_id: session_id.clone(),
            parent_thread_id: parent_thread_id.clone(),
            forked_by: local_user(),
        },
    )
}

fn command<T>(id: &str, thread_id: &ThreadId, payload: T) -> CommandEnvelope<T> {
    CommandEnvelope {
        request_id: RequestId::parse(format!("request-{id}")).into_valid(),
        command_id: CommandId::parse(format!("command-{id}")).into_valid(),
        idempotency_key: IdempotencyKey::parse(format!("idempotency-{id}")).into_valid(),
        client_instance_id: ClientInstanceId::parse("client-context-tests").into_valid(),
        scope: EventScope::Thread(thread_id.clone()),
        expected_scope_sequence: None,
        session_control_lease: None,
        payload,
    }
}

fn local_user() -> ActorRef {
    ActorRef::User {
        subject_id: "local-user".to_owned(),
    }
}

fn context_mutation_count(ledger: &SqliteLedger) -> usize {
    ledger
        .replay_all()
        .into_valid()
        .iter()
        .filter(|event| {
            matches!(
                event.event,
                arcwise_contracts::DomainEvent::ThreadContextWritten { .. }
                    | arcwise_contracts::DomainEvent::ThreadContextDeleted { .. }
            )
        })
        .count()
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: std::fmt::Debug> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => {
                eprintln!("expected valid result, got {error:?}");
                std::process::abort();
            }
        }
    }
}

impl<T> IntoValid<T> for Option<T> {
    fn into_valid(self) -> T {
        match self {
            Some(value) => value,
            None => {
                eprintln!("expected value");
                std::process::abort();
            }
        }
    }
}
