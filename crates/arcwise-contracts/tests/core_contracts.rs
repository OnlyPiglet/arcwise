use arcwise_contracts::{
    ActorRef, CallRef, CheckpointRef, ContinuationReason, ContinuationRef, DomainEvent, EventId,
    ExternalSideEffectStatus, InteractionId, InteractionKind, MessageId, ModelUsage,
    PendingInteraction, ResolvedRunBudgets, RunId, RunSnapshot, RunStatus, RunTermination,
    RunTerminationKind, Sha256Digest, TextRange, ThreadId, Timestamp, ToolEffectClass,
    ToolPermissionScope, TurnId,
};

#[test]
fn identifiers_reject_empty_or_whitespace_values() {
    assert!(RunId::parse("").is_err());
    assert!(RunId::parse("   ").is_err());
    assert!(RunId::parse("run-01").is_ok());
}

#[test]
fn text_ranges_use_half_open_unicode_code_point_offsets() {
    let text = "A中🧑‍💻";
    let range = TextRange::new(2, 5, text.chars().count() as u64);

    assert_eq!(
        range,
        Ok(TextRange {
            start_code_point: 2,
            end_code_point: 5
        })
    );
    assert!(TextRange::new(2, 2, 5).is_err());
    assert!(TextRange::new(4, 6, 5).is_err());
}

#[test]
fn run_termination_kind_must_match_terminal_status() {
    let valid = RunTermination {
        kind: RunTerminationKind::NormalCompletion,
        terminal_status: RunStatus::Completed,
        initiator: ActorRef::Runtime,
        requested_at: None,
        effective_at: Timestamp::from_unix_millis(2),
        last_committed_event_id: EventId::parse("event-02").into_valid(),
        last_checkpoint_ref: None,
        error_ref: None,
        affected_call_refs: Vec::new(),
        partial_artifact_refs: Vec::new(),
        external_side_effect_status: ExternalSideEffectStatus::none(Timestamp::from_unix_millis(2)),
    };
    assert!(valid.validate().is_ok());

    let invalid = RunTermination {
        terminal_status: RunStatus::Failed,
        ..valid
    };
    assert!(invalid.validate().is_err());
}

#[test]
fn public_contracts_use_stable_camel_case_fields() {
    let range = TextRange::new(1, 3, 3).into_valid();
    let json = serde_json::to_value(range);
    assert!(json.is_ok());
    let value = json.into_valid();

    assert_eq!(value["startCodePoint"], 1);
    assert_eq!(value["endCodePoint"], 3);
}

#[test]
fn pending_interaction_accepts_the_legacy_single_permission_scope_field() {
    let scope = ToolPermissionScope {
        tool_name: "write_note".to_owned(),
        effect_class: ToolEffectClass::LocalMutation,
        argument_hash: Sha256Digest::hash_bytes(br#"{"text":"legacy"}"#),
        targets: Vec::new(),
    };
    let current = PendingInteraction {
        interaction_id: InteractionId::parse("interaction-legacy").into_valid(),
        thread_id: ThreadId::parse("thread-legacy").into_valid(),
        run_id: RunId::parse("run-legacy").into_valid(),
        turn_id: TurnId::parse("turn-legacy").into_valid(),
        checkpoint_ref: CheckpointRef::parse("checkpoint-legacy").into_valid(),
        checkpoint_sequence: 7,
        kind: InteractionKind::ToolPermission,
        tool_call_refs: vec![CallRef::parse("call-legacy").into_valid()],
        permission_scopes: vec![scope.clone()],
        requested_from: ActorRef::User {
            subject_id: "local-user".to_owned(),
        },
        expires_at: None,
        request_hash: Sha256Digest::hash_bytes(b"legacy-request"),
    };
    let mut legacy = serde_json::to_value(current).into_valid();
    let object = legacy
        .as_object_mut()
        .ok_or("PendingInteraction must serialize as an object")
        .into_valid();
    object.remove("permissionScopes");
    object.insert(
        "permissionScope".to_owned(),
        serde_json::to_value(&scope).into_valid(),
    );

    let decoded: PendingInteraction = serde_json::from_value(legacy).into_valid();

    assert_eq!(decoded.permission_scopes, vec![scope]);
    assert_eq!(decoded.tool_call_refs[0].as_str(), "call-legacy");
}

#[test]
fn artifact_sealed_accepts_phase_zero_events_without_payload_metadata() {
    let event: DomainEvent = serde_json::from_value(serde_json::json!({
        "type": "artifact_sealed",
        "data": {
            "artifact_ref": "artifact-legacy",
            "role": "deliverable",
            "audience": "user",
            "content_hash": Sha256Digest::hash_bytes(b"legacy"),
            "lineage_node_id": "lineage-legacy"
        }
    }))
    .into_valid();

    let DomainEvent::ArtifactSealed {
        payload_ref,
        media_type,
        byte_length,
        producer_trace_event_id,
        ..
    } = event
    else {
        eprintln!("legacy event decoded to the wrong variant");
        std::process::abort();
    };
    assert!(payload_ref.is_none());
    assert!(media_type.is_none());
    assert!(byte_length.is_none());
    assert!(producer_trace_event_id.is_none());
}

#[test]
fn typed_ids_remain_distinct_at_compile_time_and_serialize_transparently() {
    let thread = ThreadId::parse("thread-01").into_valid();
    let turn = TurnId::parse("turn-01").into_valid();

    assert_eq!(serde_json::to_string(&thread).into_valid(), "\"thread-01\"");
    assert_eq!(serde_json::to_string(&turn).into_valid(), "\"turn-01\"");
}

#[test]
fn run_snapshot_digest_covers_the_recovery_predecessor_and_checkpoint() {
    let snapshot = RunSnapshot {
        snapshot_version: 1,
        base_agent_policy_hash: Sha256Digest::hash_bytes(b"policy"),
        input_message_id: MessageId::parse("message-original-input").into_valid(),
        input_content_hash: Sha256Digest::hash_bytes(b"question"),
        budgets: ResolvedRunBudgets::unlimited(),
        retry_policy: arcwise_contracts::ResolvedRetryPolicy::no_retries(),
        continuation: Some(ContinuationRef {
            reason: ContinuationReason::RuntimeRecovery,
            predecessor_run_id: RunId::parse("run-interrupted").into_valid(),
            adopted_checkpoint_ref: Some(CheckpointRef::parse("checkpoint-durable").into_valid()),
            adopted_message_ids: vec![MessageId::parse("message-original-input").into_valid()],
            adopted_source_revision_refs: Vec::new(),
            adopted_call_refs: Vec::new(),
            created_by: ActorRef::User {
                subject_id: "local-user".to_owned(),
            },
        }),
    };

    let digest = snapshot.digest().into_valid();
    assert_eq!(digest, snapshot.digest().into_valid());
    let mut changed = snapshot.clone();
    changed
        .continuation
        .as_mut()
        .into_present()
        .predecessor_run_id = RunId::parse("run-other").into_valid();
    assert_ne!(digest, changed.digest().into_valid());
}

#[test]
fn retry_policy_is_bounded_and_canonicalizes_error_codes() {
    let policy = arcwise_contracts::ResolvedRetryPolicy::new(
        3,
        vec!["TEMPORARY_B".to_owned(), "TEMPORARY_A".to_owned()],
        vec![10, 20],
    )
    .into_valid();
    assert_eq!(
        policy.retryable_tool_error_codes,
        vec!["TEMPORARY_A", "TEMPORARY_B"]
    );
    assert!(policy.allows_tool_retry("TEMPORARY_A", 1));
    assert!(!policy.allows_tool_retry("TEMPORARY_A", 3));
    assert!(arcwise_contracts::ResolvedRetryPolicy::new(0, Vec::new(), Vec::new()).is_err());
    assert!(
        arcwise_contracts::ResolvedRetryPolicy::new(2, vec!["TEMPORARY".to_owned()], Vec::new(),)
            .is_err()
    );

    let policy = policy
        .with_model_retries(
            2,
            vec![
                "MODEL_TEMPORARY_B".to_owned(),
                "MODEL_TEMPORARY_A".to_owned(),
            ],
            vec![25],
        )
        .into_valid();
    assert_eq!(
        policy.retryable_model_error_codes,
        vec!["MODEL_TEMPORARY_A", "MODEL_TEMPORARY_B"]
    );
    assert!(policy.allows_model_retry("MODEL_TEMPORARY_A", 1));
    assert!(!policy.allows_model_retry("MODEL_TEMPORARY_A", 2));
    assert_eq!(policy.model_backoff_after(1), Some(25));
}

#[test]
fn run_budgets_reserve_token_and_cost_capacity_for_a_retry() {
    let budgets = ResolvedRunBudgets::new(
        Some(100),
        Some(1_000),
        Some(5_000),
        ModelUsage::known(10, 20, 100),
    )
    .into_valid();

    assert_eq!(budgets.max_model_tokens, Some(100));
    assert_eq!(budgets.max_model_cost_microunits, Some(1_000));
    assert_eq!(budgets.max_elapsed_millis, Some(5_000));
    assert_eq!(budgets.model_retry_reservation.total_tokens(), Some(30));
    assert!(ResolvedRunBudgets::new(Some(20), None, None, ModelUsage::known(10, 11, 0),).is_err());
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
                eprintln!("expected a value");
                std::process::abort();
            }
        }
    }
}
