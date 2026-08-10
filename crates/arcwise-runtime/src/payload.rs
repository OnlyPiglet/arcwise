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
    KeyDestructionReceipt, KeyRef, PayloadDescriptor, PayloadPurpose, PayloadRef, SessionId,
    Sha256Digest,
};
use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::{LedgerError, SqliteLedger};

type StoredPayloadKey = (SessionId, PayloadPurpose, Zeroizing<[u8; 32]>);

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

    fn destroy_session(
        &self,
        session_id: &SessionId,
    ) -> Result<KeyDestructionReceipt, KeyStoreError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyDestructionStage {
    BeforeCommit,
    AfterCommit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDestructionFault {
    pub stable_code: String,
    pub safe_summary: String,
}

pub trait KeyDestructionBoundary: fmt::Debug + Send + Sync {
    fn checkpoint(&self, stage: KeyDestructionStage) -> Result<(), KeyDestructionFault>;
}

#[derive(Debug)]
struct AllowKeyDestruction;

impl KeyDestructionBoundary for AllowKeyDestruction {
    fn checkpoint(&self, _stage: KeyDestructionStage) -> Result<(), KeyDestructionFault> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct KeyWrapContext<'a> {
    pub key_ref: &'a KeyRef,
    pub session_id: &'a SessionId,
    pub purpose: PayloadPurpose,
}

pub trait KeyWrapper: Send + Sync {
    fn wrap(
        &self,
        context: KeyWrapContext<'_>,
        plaintext_key: &[u8; 32],
    ) -> Result<Vec<u8>, KeyStoreError>;

    fn unwrap(
        &self,
        context: KeyWrapContext<'_>,
        wrapped_key: &[u8],
    ) -> Result<[u8; 32], KeyStoreError>;
}

pub struct XChaChaKeyWrapper {
    wrapping_key: Zeroizing<[u8; 32]>,
}

impl XChaChaKeyWrapper {
    #[must_use]
    pub fn new(wrapping_key: [u8; 32]) -> Self {
        Self {
            wrapping_key: Zeroizing::new(wrapping_key),
        }
    }
}

impl fmt::Debug for XChaChaKeyWrapper {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("XChaChaKeyWrapper")
            .field("wrapping_key", &"<redacted>")
            .finish()
    }
}

impl KeyWrapper for XChaChaKeyWrapper {
    fn wrap(
        &self,
        context: KeyWrapContext<'_>,
        plaintext_key: &[u8; 32],
    ) -> Result<Vec<u8>, KeyStoreError> {
        let mut nonce = [0_u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&*self.wrapping_key));
        let aad = key_wrap_associated_data(context);
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext_key,
                    aad: &aad,
                },
            )
            .map_err(|_| KeyStoreError::WrappingFailed)?;
        let mut wrapped = Vec::with_capacity(nonce.len() + ciphertext.len());
        wrapped.extend_from_slice(&nonce);
        wrapped.extend_from_slice(&ciphertext);
        Ok(wrapped)
    }

    fn unwrap(
        &self,
        context: KeyWrapContext<'_>,
        wrapped_key: &[u8],
    ) -> Result<[u8; 32], KeyStoreError> {
        if wrapped_key.len() <= 24 {
            return Err(KeyStoreError::WrappedKeyInvalid);
        }
        let (nonce, ciphertext) = wrapped_key.split_at(24);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&*self.wrapping_key));
        let aad = key_wrap_associated_data(context);
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    XNonce::from_slice(nonce),
                    Payload {
                        msg: ciphertext,
                        aad: &aad,
                    },
                )
                .map_err(|_| KeyStoreError::UnwrappingFailed)?,
        );
        if plaintext.len() != 32 {
            return Err(KeyStoreError::WrappedKeyInvalid);
        }
        let mut bytes = [0_u8; 32];
        bytes.copy_from_slice(&plaintext);
        Ok(bytes)
    }
}

fn key_wrap_associated_data(context: KeyWrapContext<'_>) -> Vec<u8> {
    format!(
        "arcwise-key-wrap-v1\0{}\0{}\0{:?}",
        context.key_ref.as_str(),
        context.session_id.as_str(),
        context.purpose
    )
    .into_bytes()
}

#[derive(Default)]
struct KeyState {
    keys: BTreeMap<KeyRef, StoredPayloadKey>,
    destroyed_sessions: BTreeSet<SessionId>,
    destruction_receipts: BTreeMap<SessionId, KeyDestructionReceipt>,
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
        let mut bytes = [0_u8; 32];
        OsRng.fill_bytes(&mut bytes);
        let key_ref = KeyRef::generate();
        state.keys.insert(
            key_ref.clone(),
            (session_id.clone(), purpose, Zeroizing::new(bytes)),
        );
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
        let (owner_session_id, stored_purpose, bytes) = state
            .keys
            .get(key_ref)
            .ok_or_else(|| KeyStoreError::KeyUnavailable(key_ref.clone()))?;
        if owner_session_id != session_id || *stored_purpose != purpose {
            return Err(KeyStoreError::KeyUnavailable(key_ref.clone()));
        }
        Ok(ResolvedPayloadKey::from_bytes(key_ref.clone(), **bytes))
    }

    fn destroy_session(
        &self,
        session_id: &SessionId,
    ) -> Result<KeyDestructionReceipt, KeyStoreError> {
        self.ensure_unlocked()?;
        let mut state = self.state.lock().map_err(|_| KeyStoreError::StateCorrupt)?;
        if let Some(receipt) = state.destruction_receipts.get(session_id) {
            return Ok(receipt.clone());
        }
        let key_refs = state
            .keys
            .iter()
            .filter_map(|(key_ref, (owner_session_id, _, _))| {
                (owner_session_id == session_id).then_some(key_ref.clone())
            })
            .collect::<Vec<_>>();
        let receipt = key_destruction_receipt(session_id, &key_refs)?;
        state
            .keys
            .retain(|_, (owner_session_id, _, _)| owner_session_id != session_id);
        state.destroyed_sessions.insert(session_id.clone());
        state
            .destruction_receipts
            .insert(session_id.clone(), receipt.clone());
        Ok(receipt)
    }
}

const PERSISTENT_KEY_STATE_VERSION: u64 = 1;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersistentKeyState {
    version: u64,
    keys: BTreeMap<KeyRef, WrappedPayloadKey>,
    destroyed_sessions: BTreeSet<SessionId>,
    #[serde(default)]
    destruction_receipts: BTreeMap<SessionId, KeyDestructionReceipt>,
}

impl Default for PersistentKeyState {
    fn default() -> Self {
        Self {
            version: PERSISTENT_KEY_STATE_VERSION,
            keys: BTreeMap::new(),
            destroyed_sessions: BTreeSet::new(),
            destruction_receipts: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct WrappedPayloadKey {
    owner_session_id: SessionId,
    purpose: PayloadPurpose,
    wrapped_key: Vec<u8>,
}

pub struct PersistentKeyStore<W: KeyWrapper> {
    path: PathBuf,
    wrapper: Arc<W>,
    destruction_boundary: Arc<dyn KeyDestructionBoundary>,
    state: Mutex<PersistentKeyState>,
    locked: AtomicBool,
}

impl<W: KeyWrapper> fmt::Debug for PersistentKeyStore<W> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistentKeyStore")
            .field("path", &self.path)
            .field("wrapper", &"<redacted>")
            .field("state", &"<redacted>")
            .field("locked", &self.locked.load(Ordering::SeqCst))
            .finish()
    }
}

impl<W: KeyWrapper> PersistentKeyStore<W> {
    pub fn open(path: impl AsRef<Path>, wrapper: Arc<W>) -> Result<Self, KeyStoreError> {
        Self::open_with_boundary(path, wrapper, Arc::new(AllowKeyDestruction))
    }

    pub fn open_with_boundary(
        path: impl AsRef<Path>,
        wrapper: Arc<W>,
        destruction_boundary: Arc<dyn KeyDestructionBoundary>,
    ) -> Result<Self, KeyStoreError> {
        let path = path.as_ref().to_path_buf();
        let state = if path.exists() {
            let bytes = fs::read(&path).map_err(KeyStoreError::io)?;
            let state: PersistentKeyState = serde_json::from_slice(&bytes)
                .map_err(|_| KeyStoreError::PersistentStateInvalid)?;
            validate_persistent_key_state(&state)?;
            state
        } else {
            PersistentKeyState::default()
        };
        Ok(Self {
            path,
            wrapper,
            destruction_boundary,
            state: Mutex::new(state),
            locked: AtomicBool::new(false),
        })
    }

    pub fn set_locked(&self, locked: bool) -> Result<(), KeyStoreError> {
        self.locked.store(locked, Ordering::SeqCst);
        Ok(())
    }

    fn ensure_unlocked(&self) -> Result<(), KeyStoreError> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(KeyStoreError::Locked);
        }
        Ok(())
    }

    fn persist(&self, state: &PersistentKeyState) -> Result<(), KeyStoreError> {
        let parent = self.path.parent().ok_or(KeyStoreError::InvalidStatePath)?;
        fs::create_dir_all(parent).map_err(KeyStoreError::io)?;
        let bytes = serde_json::to_vec(state).map_err(|_| KeyStoreError::PersistentStateInvalid)?;
        let temporary_path = self
            .path
            .with_extension(format!("tmp-{}", KeyRef::generate().as_str()));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary_path).map_err(KeyStoreError::io)?;
        file.write_all(&bytes).map_err(KeyStoreError::io)?;
        file.sync_all().map_err(KeyStoreError::io)?;
        fs::rename(&temporary_path, &self.path).map_err(KeyStoreError::io)?;
        let parent_directory = fs::File::open(parent).map_err(KeyStoreError::io)?;
        parent_directory.sync_all().map_err(KeyStoreError::io)
    }
}

impl<W: KeyWrapper> KeyStore for PersistentKeyStore<W> {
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
        let key_ref = KeyRef::generate();
        let mut bytes = [0_u8; 32];
        OsRng.fill_bytes(&mut bytes);
        let context = KeyWrapContext {
            key_ref: &key_ref,
            session_id,
            purpose,
        };
        let wrapped_key = self.wrapper.wrap(context, &bytes)?;
        let mut staged = state.clone();
        staged.keys.insert(
            key_ref.clone(),
            WrappedPayloadKey {
                owner_session_id: session_id.clone(),
                purpose,
                wrapped_key,
            },
        );
        self.persist(&staged)?;
        *state = staged;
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
        let stored = state
            .keys
            .get(key_ref)
            .ok_or_else(|| KeyStoreError::KeyUnavailable(key_ref.clone()))?;
        if &stored.owner_session_id != session_id || stored.purpose != purpose {
            return Err(KeyStoreError::KeyUnavailable(key_ref.clone()));
        }
        let bytes = self.wrapper.unwrap(
            KeyWrapContext {
                key_ref,
                session_id,
                purpose,
            },
            &stored.wrapped_key,
        )?;
        Ok(ResolvedPayloadKey::from_bytes(key_ref.clone(), bytes))
    }

    fn destroy_session(
        &self,
        session_id: &SessionId,
    ) -> Result<KeyDestructionReceipt, KeyStoreError> {
        self.ensure_unlocked()?;
        let mut state = self.state.lock().map_err(|_| KeyStoreError::StateCorrupt)?;
        if let Some(receipt) = state.destruction_receipts.get(session_id) {
            return Ok(receipt.clone());
        }
        let key_refs = state
            .keys
            .iter()
            .filter_map(|(key_ref, key)| {
                (&key.owner_session_id == session_id).then_some(key_ref.clone())
            })
            .collect::<Vec<_>>();
        let receipt = key_destruction_receipt(session_id, &key_refs)?;
        let mut staged = state.clone();
        staged
            .keys
            .retain(|_, key| &key.owner_session_id != session_id);
        staged.destroyed_sessions.insert(session_id.clone());
        staged
            .destruction_receipts
            .insert(session_id.clone(), receipt.clone());
        key_destruction_checkpoint(
            self.destruction_boundary.as_ref(),
            KeyDestructionStage::BeforeCommit,
        )?;
        self.persist(&staged)?;
        key_destruction_checkpoint(
            self.destruction_boundary.as_ref(),
            KeyDestructionStage::AfterCommit,
        )?;
        *state = staged;
        Ok(receipt)
    }
}

fn validate_persistent_key_state(state: &PersistentKeyState) -> Result<(), KeyStoreError> {
    if state.version != PERSISTENT_KEY_STATE_VERSION {
        return Err(KeyStoreError::PersistentStateVersionUnsupported(
            state.version,
        ));
    }
    if state.keys.values().any(|key| {
        state.destroyed_sessions.contains(&key.owner_session_id) || key.wrapped_key.is_empty()
    }) || state
        .destruction_receipts
        .iter()
        .any(|(session_id, receipt)| {
            session_id != &receipt.session_id || !state.destroyed_sessions.contains(session_id)
        })
    {
        return Err(KeyStoreError::PersistentStateInvalid);
    }
    Ok(())
}

fn key_destruction_receipt(
    session_id: &SessionId,
    key_refs: &[KeyRef],
) -> Result<KeyDestructionReceipt, KeyStoreError> {
    let destroyed_key_count =
        u64::try_from(key_refs.len()).map_err(|_| KeyStoreError::KeyCountOutOfRange)?;
    let mut material = b"arcwise-key-destruction-v1\0".to_vec();
    material.extend_from_slice(session_id.as_str().as_bytes());
    for key_ref in key_refs {
        material.push(0);
        material.extend_from_slice(key_ref.as_str().as_bytes());
    }
    Ok(KeyDestructionReceipt {
        session_id: session_id.clone(),
        destroyed_key_count,
        receipt_hash: Sha256Digest::hash_bytes(&material),
    })
}

fn key_destruction_checkpoint(
    boundary: &dyn KeyDestructionBoundary,
    stage: KeyDestructionStage,
) -> Result<(), KeyStoreError> {
    boundary
        .checkpoint(stage)
        .map_err(|fault| KeyStoreError::DestructionFaultInjected {
            stage,
            stable_code: fault.stable_code,
            safe_summary: fault.safe_summary,
        })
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
        let payload_ref = PayloadRef::generate();
        let key = self.key_store.key_for_seal(session_id, purpose)?;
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
    #[error("payload key wrapping failed")]
    WrappingFailed,
    #[error("payload key unwrapping failed")]
    UnwrappingFailed,
    #[error("wrapped payload key is invalid")]
    WrappedKeyInvalid,
    #[error("persistent key state I/O failed: {0}")]
    PersistentStateIo(String),
    #[error("persistent key state is invalid")]
    PersistentStateInvalid,
    #[error("persistent key state version {0} is unsupported")]
    PersistentStateVersionUnsupported(u64),
    #[error("persistent key state path is invalid")]
    InvalidStatePath,
    #[error("key destruction count exceeds the supported range")]
    KeyCountOutOfRange,
    #[error("key destruction checkpoint {stage:?} rejected with {stable_code}: {safe_summary}")]
    DestructionFaultInjected {
        stage: KeyDestructionStage,
        stable_code: String,
        safe_summary: String,
    },
}

impl KeyStoreError {
    fn io(error: std::io::Error) -> Self {
        Self::PersistentStateIo(error.to_string())
    }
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
