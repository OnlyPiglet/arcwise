use arcwise_contracts::{
    ActorRef, CheckpointRef, ContinuationReason, ContinuationRef, EventId,
    ExternalSideEffectStatus, MessageId, RunId, RunSnapshot, RunStatus, RunTermination,
    RunTerminationKind, Sha256Digest, TextRange, ThreadId, Timestamp, TurnId,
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
