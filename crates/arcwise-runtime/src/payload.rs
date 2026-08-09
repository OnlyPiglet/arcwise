use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use arcwise_contracts::{
    KeyRef, PayloadDescriptor, PayloadPurpose, PayloadRef, SessionId, Sha256Digest,
};
use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use rand_core::{OsRng, RngCore};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::{LedgerError, SqliteLedger};

type SessionPurpose = (SessionId, PayloadPurpose);
type StoredPayloadKey = (KeyRef, Zeroizing<[u8; 32]>);

pub struct ResolvedPayloadKey {
    key_ref: KeyRef,
    bytes: Zeroizing<[u8; 32]>,
}

impl ResolvedPayloadKey {
    #[must_use]
    pub fn from_bytes(key_ref: KeyRef, bytes: [u8; 32]) -> Self {
        Self {
            key_ref,
            bytes: Zeroizing::new(bytes),
        }
    }

    #[must_use]
    pub fn key_ref(&self) -> &KeyRef {
        &self.key_ref
    }

    fn bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl fmt::Debug for ResolvedPayloadKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResolvedPayloadKey")
            .field("key_ref", &self.key_ref)
            .field("bytes", &"<redacted>")
            .finish()
    }
}

pub trait KeyStore: Send + Sync {
    fn key_for_seal(
        &self,
        session_id: &SessionId,
        purpose: PayloadPurpose,
    ) -> Result<ResolvedPayloadKey, KeyStoreError>;

    fn resolve_key(
        &self,
        key_ref: &KeyRef,
        session_id: &SessionId,
        purpose: PayloadPurpose,
    ) -> Result<ResolvedPayloadKey, KeyStoreError>;

    fn destroy_session(&self, session_id: &SessionId) -> Result<(), KeyStoreError>;
}

#[derive(Default)]
struct KeyState {
    keys: BTreeMap<SessionPurpose, StoredPayloadKey>,
    destroyed_sessions: BTreeSet<SessionId>,
}

#[derive(Default)]
pub struct InMemoryKeyStore {
    state: Mutex<KeyState>,
    locked: AtomicBool,
}

impl fmt::Debug for InMemoryKeyStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InMemoryKeyStore")
            .field("locked", &self.locked.load(Ordering::SeqCst))
            .field("keys", &"<redacted>")
            .finish()
    }
}

impl InMemoryKeyStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_locked(&self, locked: bool) -> Result<(), KeyStoreError> {
        self.locked.store(locked, Ordering::SeqCst);
        Ok(())
    }
}

impl KeyStore for InMemoryKeyStore {
    fn key_for_seal(
        &self,
        session_id: &SessionId,
        purpose: PayloadPurpose,
    ) -> Result<ResolvedPayloadKey, KeyStoreError> {
        self.ensure_unlocked()?;
        let mut state = self.state.lock().map_err(|_| KeyStoreError::StateCorrupt)?;
        if state.destroyed_sessions.contains(session_id) {
            return Err(KeyStoreError::SessionDestroyed(session_id.clone()));
        }
        let map_key = (session_id.clone(), purpose);
        if let Some((key_ref, bytes)) = state.keys.get(&map_key) {
            return Ok(ResolvedPayloadKey::from_bytes(key_ref.clone(), **bytes));
        }
        let mut bytes = [0_u8; 32];
        OsRng.fill_bytes(&mut bytes);
        let key_ref = KeyRef::generate();
        state
            .keys
            .insert(map_key, (key_ref.clone(), Zeroizing::new(bytes)));
        Ok(ResolvedPayloadKey::from_bytes(key_ref, bytes))
    }

    fn resolve_key(
        &self,
        key_ref: &KeyRef,
        session_id: &SessionId,
        purpose: PayloadPurpose,
    ) -> Result<ResolvedPayloadKey, KeyStoreError> {
        self.ensure_unlocked()?;
        let state = self.state.lock().map_err(|_| KeyStoreError::StateCorrupt)?;
        if state.destroyed_sessions.contains(session_id) {
            return Err(KeyStoreError::SessionDestroyed(session_id.clone()));
        }
        let (stored_ref, bytes) = state
            .keys
            .get(&(session_id.clone(), purpose))
            .ok_or_else(|| KeyStoreError::KeyUnavailable(key_ref.clone()))?;
        if stored_ref != key_ref {
            return Err(KeyStoreError::KeyUnavailable(key_ref.clone()));
        }
        Ok(ResolvedPayloadKey::from_bytes(stored_ref.clone(), **bytes))
    }

    fn destroy_session(&self, session_id: &SessionId) -> Result<(), KeyStoreError> {
        self.ensure_unlocked()?;
        let mut state = self.state.lock().map_err(|_| KeyStoreError::StateCorrupt)?;
        state.keys.retain(|(owner, _), _| owner != session_id);
        state.destroyed_sessions.insert(session_id.clone());
        Ok(())
    }
}

impl InMemoryKeyStore {
    fn ensure_unlocked(&self) -> Result<(), KeyStoreError> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(KeyStoreError::Locked);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct ProtectedPayloadStore<K: KeyStore> {
    root: PathBuf,
    ledger: Arc<SqliteLedger>,
    key_store: Arc<K>,
}

impl<K: KeyStore> ProtectedPayloadStore<K> {
    pub fn new(
        root: impl AsRef<Path>,
        ledger: Arc<SqliteLedger>,
        key_store: Arc<K>,
    ) -> Result<Self, PayloadStoreError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(PayloadStoreError::io)?;
        Ok(Self {
            root,
            ledger,
            key_store,
        })
    }

    pub fn seal(
        &self,
        session_id: &SessionId,
        purpose: PayloadPurpose,
        media_type: &str,
        plaintext: &[u8],
    ) -> Result<PayloadDescriptor, PayloadStoreError> {
        validate_media_type(media_type)?;
        let key = self.key_store.key_for_seal(session_id, purpose)?;
        let payload_ref = PayloadRef::generate();
        let content_hash = Sha256Digest::hash_bytes(plaintext);
        let mut nonce = [0_u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let aad = associated_data(&payload_ref, session_id, purpose, &content_hash);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(key.bytes()));
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| PayloadStoreError::EncryptionFailed)?;
        let ciphertext_hash = Sha256Digest::hash_bytes(&ciphertext);
        self.write_ciphertext(&payload_ref, &ciphertext_hash, &ciphertext)?;

        let descriptor = PayloadDescriptor {
            payload_ref,
            owner_session_id: session_id.clone(),
            purpose,
            key_ref: key.key_ref().clone(),
            media_type: media_type.to_owned(),
            byte_length: u64::try_from(plaintext.len())
                .map_err(|_| PayloadStoreError::PayloadTooLarge)?,
            content_hash,
            ciphertext_hash,
            nonce,
        };
        self.ledger.register_payload(&descriptor)?;
        Ok(descriptor)
    }

    pub fn open(
        &self,
        payload_ref: &PayloadRef,
        session_id: &SessionId,
        purpose: PayloadPurpose,
    ) -> Result<Vec<u8>, PayloadStoreError> {
        let descriptor = self
            .ledger
            .payload_descriptor(payload_ref)?
            .ok_or_else(|| PayloadStoreError::UnknownPayload(payload_ref.clone()))?;
        if &descriptor.owner_session_id != session_id || descriptor.purpose != purpose {
            return Err(PayloadStoreError::AccessDenied(payload_ref.clone()));
        }
        let key = self.key_store.resolve_key(
            &descriptor.key_ref,
            &descriptor.owner_session_id,
            descriptor.purpose,
        )?;
        let ciphertext =
            fs::read(self.blob_path(&descriptor.ciphertext_hash)).map_err(PayloadStoreError::io)?;
        if Sha256Digest::hash_bytes(&ciphertext) != descriptor.ciphertext_hash {
            return Err(PayloadStoreError::CiphertextHashMismatch(
                payload_ref.clone(),
            ));
        }
        let aad = associated_data(
            &descriptor.payload_ref,
            &descriptor.owner_session_id,
            descriptor.purpose,
            &descriptor.content_hash,
        );
        let cipher = XChaCha20Poly1305::new(Key::from_slice(key.bytes()));
        let plaintext = cipher
            .decrypt(
                XNonce::from_slice(&descriptor.nonce),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| PayloadStoreError::DecryptionFailed(payload_ref.clone()))?;
        let actual_length =
            u64::try_from(plaintext.len()).map_err(|_| PayloadStoreError::PayloadTooLarge)?;
        if actual_length != descriptor.byte_length
            || Sha256Digest::hash_bytes(&plaintext) != descriptor.content_hash
        {
            return Err(PayloadStoreError::PlaintextHashMismatch(
                payload_ref.clone(),
            ));
        }
        Ok(plaintext)
    }

    fn write_ciphertext(
        &self,
        payload_ref: &PayloadRef,
        ciphertext_hash: &Sha256Digest,
        ciphertext: &[u8],
    ) -> Result<(), PayloadStoreError> {
        let temporary_path = self.root.join(format!("{}.tmp", payload_ref.as_str()));
        let final_path = self.blob_path(ciphertext_hash);
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary_path)
            .map_err(PayloadStoreError::io)?;
        file.write_all(ciphertext).map_err(PayloadStoreError::io)?;
        file.sync_all().map_err(PayloadStoreError::io)?;
        fs::rename(&temporary_path, &final_path).map_err(PayloadStoreError::io)
    }

    fn blob_path(&self, ciphertext_hash: &Sha256Digest) -> PathBuf {
        self.root.join(format!("{}.blob", ciphertext_hash.as_str()))
    }
}

fn associated_data(
    payload_ref: &PayloadRef,
    session_id: &SessionId,
    purpose: PayloadPurpose,
    content_hash: &Sha256Digest,
) -> Vec<u8> {
    format!(
        "arcwise-payload-v1\0{}\0{}\0{purpose:?}\0{}",
        payload_ref.as_str(),
        session_id.as_str(),
        content_hash.as_str()
    )
    .into_bytes()
}

fn validate_media_type(media_type: &str) -> Result<(), PayloadStoreError> {
    if media_type.is_empty()
        || media_type.len() > 255
        || media_type.chars().any(|character| character.is_control())
    {
        return Err(PayloadStoreError::InvalidMediaType);
    }
    Ok(())
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum KeyStoreError {
    #[error("key store is locked")]
    Locked,
    #[error("key store state is corrupt")]
    StateCorrupt,
    #[error("key {0} is unavailable")]
    KeyUnavailable(KeyRef),
    #[error("session {0} keys were destroyed")]
    SessionDestroyed(SessionId),
}

#[derive(Debug, Error)]
pub enum PayloadStoreError {
    #[error("payload storage I/O failed: {0}")]
    Io(String),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    KeyStore(#[from] KeyStoreError),
    #[error("payload media type is invalid")]
    InvalidMediaType,
    #[error("payload is too large")]
    PayloadTooLarge,
    #[error("payload encryption failed")]
    EncryptionFailed,
    #[error("payload {0} is unknown")]
    UnknownPayload(PayloadRef),
    #[error("payload {0} access is not authorized for this session and purpose")]
    AccessDenied(PayloadRef),
    #[error("payload {0} ciphertext hash does not match")]
    CiphertextHashMismatch(PayloadRef),
    #[error("payload {0} decryption failed")]
    DecryptionFailed(PayloadRef),
    #[error("payload {0} plaintext hash or length does not match")]
    PlaintextHashMismatch(PayloadRef),
}

impl PayloadStoreError {
    fn io(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
