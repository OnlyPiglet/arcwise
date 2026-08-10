use std::{fs, sync::Arc};

use arcwise_contracts::{PayloadPurpose, SessionId};
use arcwise_runtime::{
    InMemoryKeyStore, KeyDestructionBoundary, KeyDestructionFault, KeyDestructionStage, KeyStore,
    KeyStoreError, PersistentKeyStore, ProtectedPayloadStore, SqliteLedger, XChaChaKeyWrapper,
};

#[path = "support/evidence.rs"]
mod evidence_support;

#[test]
fn payloads_are_encrypted_and_bound_to_session_and_purpose() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let store = ProtectedPayloadStore::new(directory.path(), ledger, keys).into_valid();
    let session = SessionId::parse("session-1").into_valid();
    let plaintext = b"private message body";

    let descriptor = store
        .seal(&session, PayloadPurpose::Message, "text/plain", plaintext)
        .into_valid();
    assert_eq!(
        store
            .open(&descriptor.payload_ref, &session, PayloadPurpose::Message)
            .into_valid(),
        plaintext
    );

    let other_session = SessionId::parse("session-2").into_valid();
    assert!(
        store
            .open(
                &descriptor.payload_ref,
                &other_session,
                PayloadPurpose::Message
            )
            .is_err()
    );
    assert!(
        store
            .open(
                &descriptor.payload_ref,
                &session,
                PayloadPurpose::ToolResult
            )
            .is_err()
    );

    let stored_bytes = read_all_files(directory.path());
    assert!(!contains_bytes(&stored_bytes, plaintext));
}

#[test]
fn locked_or_destroyed_keys_fail_without_generating_replacements() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let store = ProtectedPayloadStore::new(directory.path(), ledger, keys.clone()).into_valid();
    let session = SessionId::parse("session-1").into_valid();
    let descriptor = store
        .seal(&session, PayloadPurpose::UserInput, "text/plain", b"secret")
        .into_valid();

    keys.set_locked(true).into_valid();
    assert!(
        store
            .open(&descriptor.payload_ref, &session, PayloadPurpose::UserInput)
            .is_err()
    );
    assert!(
        store
            .seal(
                &session,
                PayloadPurpose::Message,
                "text/plain",
                b"new secret"
            )
            .is_err()
    );

    keys.set_locked(false).into_valid();
    keys.destroy_session(&session).into_valid();
    assert!(
        store
            .open(&descriptor.payload_ref, &session, PayloadPurpose::UserInput)
            .is_err()
    );
    assert!(
        store
            .seal(
                &session,
                PayloadPurpose::Message,
                "text/plain",
                b"replacement"
            )
            .is_err()
    );
}

#[test]
fn phase_zero_payload_matrix_is_encrypted_and_destroyed_as_one_session() {
    let directory = tempfile::tempdir().into_valid();
    let ledger_path = directory.path().join("ledger.sqlite");
    let blob_path = directory.path().join("blobs");
    let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let store = ProtectedPayloadStore::new(&blob_path, ledger.clone(), keys.clone()).into_valid();
    let session = SessionId::parse("session-matrix").into_valid();
    let fixtures = [
        (PayloadPurpose::UserInput, b"matrix-user-input".as_slice()),
        (PayloadPurpose::Message, b"matrix-agent-message".as_slice()),
        (PayloadPurpose::ToolResult, b"matrix-tool-result".as_slice()),
        (PayloadPurpose::ToolIntent, b"matrix-tool-intent".as_slice()),
        (PayloadPurpose::Artifact, b"matrix-artifact".as_slice()),
    ];
    let mut descriptors = Vec::new();

    for (purpose, plaintext) in fixtures {
        let descriptor = store
            .seal(&session, purpose, "text/plain", plaintext)
            .into_valid();
        assert_eq!(
            store
                .open(&descriptor.payload_ref, &session, purpose)
                .into_valid(),
            plaintext
        );
        let wrong_purpose = match purpose {
            PayloadPurpose::UserInput => PayloadPurpose::Message,
            PayloadPurpose::Message
            | PayloadPurpose::ToolResult
            | PayloadPurpose::ToolIntent
            | PayloadPurpose::Artifact => PayloadPurpose::UserInput,
            PayloadPurpose::Source
            | PayloadPurpose::Context
            | PayloadPurpose::Voice
            | PayloadPurpose::Diagnostic => {
                eprintln!("fixture contains a payload purpose not activated in the current slice");
                std::process::abort();
            }
        };
        assert!(
            store
                .open(&descriptor.payload_ref, &session, wrong_purpose)
                .is_err()
        );
        descriptors.push((purpose, plaintext.to_vec(), descriptor));
    }

    let other_session = SessionId::parse("session-matrix-other").into_valid();
    for (purpose, _, descriptor) in &descriptors {
        assert!(
            store
                .open(&descriptor.payload_ref, &other_session, *purpose)
                .is_err()
        );
    }
    let stored_bytes = read_all_files(directory.path());
    for (_, plaintext, _) in &descriptors {
        assert!(!contains_bytes(&stored_bytes, plaintext));
    }

    let first_receipt = keys.destroy_session(&session).into_valid();
    let repeated_receipt = keys.destroy_session(&session).into_valid();
    assert_eq!(first_receipt, repeated_receipt);
    assert_eq!(
        first_receipt.destroyed_key_count,
        u64::try_from(descriptors.len()).into_valid()
    );
    for (purpose, _, descriptor) in &descriptors {
        assert!(
            store
                .open(&descriptor.payload_ref, &session, *purpose)
                .is_err()
        );
    }
    assert!(
        store
            .seal(
                &session,
                PayloadPurpose::ToolResult,
                "text/plain",
                b"must not get a replacement key",
            )
            .is_err()
    );
    evidence_support::write_non_run_validation_evidence(
        &["E2E-KEY-001"],
        &ledger.replay(None, 100).into_valid(),
        &[
            evidence_support::ValidationEvidenceRecord {
                check_id: "phase_zero_payload_matrix".to_owned(),
                stable_code: "KEY_PAYLOAD_MATRIX_ENCRYPTED".to_owned(),
                before_event_count: 0,
                after_event_count: ledger.event_count().into_valid(),
            },
            evidence_support::ValidationEvidenceRecord {
                check_id: "session_and_purpose_binding".to_owned(),
                stable_code: "KEY_SCOPE_MISMATCH_REJECTED".to_owned(),
                before_event_count: 0,
                after_event_count: ledger.event_count().into_valid(),
            },
            evidence_support::ValidationEvidenceRecord {
                check_id: "idempotent_session_destruction".to_owned(),
                stable_code: "KEY_SESSION_DESTROYED".to_owned(),
                before_event_count: 0,
                after_event_count: ledger.event_count().into_valid(),
            },
        ],
    )
    .into_valid();
}

#[test]
fn wrapped_payload_keys_survive_restart_and_session_destruction_does_not() {
    let directory = tempfile::tempdir().into_valid();
    let ledger_path = directory.path().join("ledger.sqlite");
    let blob_path = directory.path().join("blobs");
    let key_state_path = directory.path().join("wrapped-keys.json");
    let wrapping_key = [0x42_u8; 32];
    let wrapper = Arc::new(XChaChaKeyWrapper::new(wrapping_key));
    let session = SessionId::parse("session-persistent-keys").into_valid();

    let (first, second) = {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys =
            Arc::new(PersistentKeyStore::open(&key_state_path, wrapper.clone()).into_valid());
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys).into_valid();
        let first = store
            .seal(
                &session,
                PayloadPurpose::Message,
                "text/plain",
                b"persistent secret one",
            )
            .into_valid();
        let second = store
            .seal(
                &session,
                PayloadPurpose::Message,
                "text/plain",
                b"persistent secret two",
            )
            .into_valid();
        assert_ne!(first.key_ref, second.key_ref);
        (first, second)
    };

    {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys =
            Arc::new(PersistentKeyStore::open(&key_state_path, wrapper.clone()).into_valid());
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys.clone()).into_valid();
        assert_eq!(
            store
                .open(&first.payload_ref, &session, PayloadPurpose::Message)
                .into_valid(),
            b"persistent secret one"
        );
        assert_eq!(
            store
                .open(&second.payload_ref, &session, PayloadPurpose::Message)
                .into_valid(),
            b"persistent secret two"
        );
        keys.destroy_session(&session).into_valid();
    }

    let stored_bytes = read_all_files(directory.path());
    assert!(!contains_bytes(&stored_bytes, b"persistent secret one"));
    assert!(!contains_bytes(&stored_bytes, b"persistent secret two"));
    assert!(!contains_bytes(&stored_bytes, &wrapping_key));

    {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys =
            Arc::new(PersistentKeyStore::open(&key_state_path, wrapper.clone()).into_valid());
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys).into_valid();
        assert!(
            store
                .open(&first.payload_ref, &session, PayloadPurpose::Message)
                .is_err()
        );
        assert!(
            store
                .seal(
                    &session,
                    PayloadPurpose::Message,
                    "text/plain",
                    b"must not return",
                )
                .is_err()
        );
    }

    fs::write(&key_state_path, b"corrupt key state").into_valid();
    assert!(PersistentKeyStore::open(&key_state_path, wrapper).is_err());
    assert_eq!(fs::read(&key_state_path).into_valid(), b"corrupt key state");
}

#[test]
fn persistent_key_destruction_converges_across_commit_and_receipt_crashes() {
    let directory = tempfile::tempdir().into_valid();
    let ledger_path = directory.path().join("ledger.sqlite");
    let blob_path = directory.path().join("blobs");
    let key_state_path = directory.path().join("wrapped-keys.json");
    let wrapper = Arc::new(XChaChaKeyWrapper::new([0x53_u8; 32]));
    let session = SessionId::parse("session-destruction-crash").into_valid();

    let descriptor = {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys = Arc::new(
            PersistentKeyStore::open_with_boundary(
                &key_state_path,
                wrapper.clone(),
                Arc::new(RejectKeyDestructionStage(KeyDestructionStage::BeforeCommit)),
            )
            .into_valid(),
        );
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys.clone()).into_valid();
        let descriptor = store
            .seal(
                &session,
                PayloadPurpose::Message,
                "text/plain",
                b"survives-before-commit",
            )
            .into_valid();
        let failure = keys.destroy_session(&session);
        assert!(matches!(
            failure,
            Err(KeyStoreError::DestructionFaultInjected {
                stage: KeyDestructionStage::BeforeCommit,
                ..
            })
        ));
        descriptor
    };

    {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys =
            Arc::new(PersistentKeyStore::open(&key_state_path, wrapper.clone()).into_valid());
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys).into_valid();
        assert_eq!(
            store
                .open(&descriptor.payload_ref, &session, PayloadPurpose::Message)
                .into_valid(),
            b"survives-before-commit"
        );
    }

    {
        let keys = PersistentKeyStore::open_with_boundary(
            &key_state_path,
            wrapper.clone(),
            Arc::new(RejectKeyDestructionStage(KeyDestructionStage::AfterCommit)),
        )
        .into_valid();
        let failure = keys.destroy_session(&session);
        assert!(matches!(
            failure,
            Err(KeyStoreError::DestructionFaultInjected {
                stage: KeyDestructionStage::AfterCommit,
                ..
            })
        ));
    }

    let committed_receipt = {
        let ledger = Arc::new(SqliteLedger::open(&ledger_path).into_valid());
        let keys =
            Arc::new(PersistentKeyStore::open(&key_state_path, wrapper.clone()).into_valid());
        let store = ProtectedPayloadStore::new(&blob_path, ledger, keys.clone()).into_valid();
        assert!(matches!(
            store.open(&descriptor.payload_ref, &session, PayloadPurpose::Message),
            Err(arcwise_runtime::PayloadStoreError::KeyStore(
                KeyStoreError::SessionDestroyed(ref destroyed)
            )) if destroyed == &session
        ));
        keys.destroy_session(&session).into_valid()
    };
    assert_eq!(committed_receipt.session_id, session);
    assert_eq!(committed_receipt.destroyed_key_count, 1);

    let replayed_receipt = PersistentKeyStore::open(&key_state_path, wrapper)
        .into_valid()
        .destroy_session(&session)
        .into_valid();
    assert_eq!(replayed_receipt, committed_receipt);
}

#[derive(Debug)]
struct RejectKeyDestructionStage(KeyDestructionStage);

impl KeyDestructionBoundary for RejectKeyDestructionStage {
    fn checkpoint(&self, stage: KeyDestructionStage) -> Result<(), KeyDestructionFault> {
        if stage == self.0 {
            return Err(KeyDestructionFault {
                stable_code: "TEST_KEY_DESTRUCTION_CRASH".to_owned(),
                safe_summary: "simulated process loss at key destruction boundary".to_owned(),
            });
        }
        Ok(())
    }
}

fn read_all_files(root: &std::path::Path) -> Vec<Vec<u8>> {
    let mut result = Vec::new();
    let entries = fs::read_dir(root).into_valid();
    for entry in entries {
        let path = entry.into_valid().path();
        if path.is_dir() {
            result.extend(read_all_files(&path));
        } else if path.is_file() {
            result.push(fs::read(path).into_valid());
        }
    }
    result
}

fn contains_bytes(haystacks: &[Vec<u8>], needle: &[u8]) -> bool {
    haystacks.iter().any(|haystack| {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    })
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
