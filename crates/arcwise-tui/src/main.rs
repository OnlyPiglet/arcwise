#![forbid(unsafe_code)]

use std::{
    ffi::OsString,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::Arc,
    time::Duration,
};

use arcwise_contracts::{SessionId, ThreadId};
use arcwise_providers::{OpenAiCompatibleConfig, OpenAiCompatibleProvider};
use arcwise_runtime::{
    DiagnosticStore, Engine, PersistentKeyStore, ProtectedPayloadStore, SqliteLedger,
    StoreOwnerLock, XChaChaKeyWrapper,
};
use arcwise_tui::{InProcessRuntimeClient, TuiApp, run_fullscreen};
use thiserror::Error;
use zeroize::Zeroize;

const MAX_SECRET_BYTES: u64 = 4096;
const DEFAULT_TIMEOUT_SECONDS: u64 = 60;
const BASE_AGENT_POLICY: &[u8] = include_bytes!("../../../policies/base-agent-policy.md");

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcwise: {error}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), TuiStartupError> {
    let command = parse_command(std::env::args_os().skip(1))?;
    let config = match command {
        StartupCommand::Help => {
            print_help();
            return Ok(());
        }
        StartupCommand::Ui(config) => *config,
    };

    fs::create_dir_all(&config.data_dir).map_err(TuiStartupError::data_directory)?;
    let _owner = StoreOwnerLock::acquire(config.data_dir.join("owner.lock"))
        .map_err(TuiStartupError::store_owner)?;

    let mut wrapping_key_secret =
        read_secret_command(&config.wrapping_key_command, SecretKind::PayloadWrappingKey)?;
    let wrapping_key_result = parse_wrapping_key(&wrapping_key_secret);
    wrapping_key_secret.zeroize();
    let mut wrapping_key = wrapping_key_result?;
    let key_wrapper = XChaChaKeyWrapper::new(wrapping_key);
    wrapping_key.zeroize();
    let key_store = Arc::new(
        PersistentKeyStore::open(
            config.data_dir.join("payload-keys.json"),
            Arc::new(key_wrapper),
        )
        .map_err(TuiStartupError::key_store)?,
    );

    let ledger = Arc::new(
        SqliteLedger::open(config.data_dir.join("ledger.sqlite3"))
            .map_err(TuiStartupError::ledger)?,
    );
    let payloads = Arc::new(
        ProtectedPayloadStore::new(config.data_dir.join("payloads"), ledger.clone(), key_store)
            .map_err(TuiStartupError::payload_store)?,
    );
    let diagnostics = Arc::new(
        DiagnosticStore::open(config.data_dir.join("diagnostics.sqlite3"))
            .map_err(TuiStartupError::diagnostics)?,
    );
    let api_key = config
        .api_key_command
        .as_deref()
        .map(read_api_key)
        .transpose()?;
    let provider = Arc::new(
        OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
            endpoint: config.endpoint,
            api_key,
            model: config.model,
            request_timeout: Duration::from_secs(config.timeout_seconds),
        })
        .map_err(TuiStartupError::provider)?,
    );
    let engine = Arc::new(Engine::new(
        ledger,
        payloads,
        provider,
        BASE_AGENT_POLICY.to_vec(),
        diagnostics,
    ));
    engine
        .recover_incomplete_runs()
        .map_err(TuiStartupError::recovery)?;

    let client = InProcessRuntimeClient::new(engine, config.session_id, config.thread_id);
    let mut app = TuiApp::new(client, config.workspace_name, config.session_name)
        .map_err(TuiStartupError::client)?;
    run_fullscreen(&mut app).map_err(TuiStartupError::terminal)
}

#[derive(Debug)]
enum StartupCommand {
    Help,
    Ui(Box<UiConfig>),
}

#[derive(Debug)]
struct UiConfig {
    data_dir: PathBuf,
    endpoint: String,
    model: String,
    wrapping_key_command: PathBuf,
    api_key_command: Option<PathBuf>,
    session_id: SessionId,
    thread_id: ThreadId,
    workspace_name: String,
    session_name: String,
    timeout_seconds: u64,
}

#[derive(Default)]
struct PartialUiConfig {
    data_dir: Option<PathBuf>,
    endpoint: Option<String>,
    model: Option<String>,
    wrapping_key_command: Option<PathBuf>,
    api_key_command: Option<PathBuf>,
    session_id: Option<String>,
    thread_id: Option<String>,
    workspace_name: Option<String>,
    session_name: Option<String>,
    timeout_seconds: Option<u64>,
}

fn parse_command(
    arguments: impl IntoIterator<Item = OsString>,
) -> Result<StartupCommand, TuiStartupError> {
    let mut arguments = arguments.into_iter();
    let mut partial = PartialUiConfig::default();
    while let Some(argument) = arguments.next() {
        let flag = argument
            .into_string()
            .map_err(|_| TuiStartupError::NonUtf8Flag)?;
        match flag.as_str() {
            "-h" | "--help" => return Ok(StartupCommand::Help),
            "--data-dir" => set_once_path(
                &mut partial.data_dir,
                next_value(&mut arguments, "--data-dir")?,
                "--data-dir",
            )?,
            "--endpoint" => set_once_string(
                &mut partial.endpoint,
                next_string(&mut arguments, "--endpoint")?,
                "--endpoint",
            )?,
            "--model" => set_once_string(
                &mut partial.model,
                next_string(&mut arguments, "--model")?,
                "--model",
            )?,
            "--wrapping-key-command" => set_once_path(
                &mut partial.wrapping_key_command,
                next_value(&mut arguments, "--wrapping-key-command")?,
                "--wrapping-key-command",
            )?,
            "--api-key-command" => set_once_path(
                &mut partial.api_key_command,
                next_value(&mut arguments, "--api-key-command")?,
                "--api-key-command",
            )?,
            "--session-id" => set_once_string(
                &mut partial.session_id,
                next_string(&mut arguments, "--session-id")?,
                "--session-id",
            )?,
            "--thread-id" => set_once_string(
                &mut partial.thread_id,
                next_string(&mut arguments, "--thread-id")?,
                "--thread-id",
            )?,
            "--workspace-name" => set_once_string(
                &mut partial.workspace_name,
                next_string(&mut arguments, "--workspace-name")?,
                "--workspace-name",
            )?,
            "--session-name" => set_once_string(
                &mut partial.session_name,
                next_string(&mut arguments, "--session-name")?,
                "--session-name",
            )?,
            "--timeout-seconds" => {
                let value = next_string(&mut arguments, "--timeout-seconds")?;
                let timeout = value
                    .parse::<u64>()
                    .map_err(|_| TuiStartupError::InvalidTimeout)?;
                if timeout == 0 {
                    return Err(TuiStartupError::InvalidTimeout);
                }
                set_once(&mut partial.timeout_seconds, timeout, "--timeout-seconds")?;
            }
            _ => return Err(TuiStartupError::UnknownArgument(flag)),
        }
    }
    build_ui_config(partial)
        .map(Box::new)
        .map(StartupCommand::Ui)
}

fn build_ui_config(partial: PartialUiConfig) -> Result<UiConfig, TuiStartupError> {
    let session_id = partial
        .session_id
        .ok_or(TuiStartupError::MissingArgument("--session-id"))?;
    let thread_id = partial
        .thread_id
        .ok_or(TuiStartupError::MissingArgument("--thread-id"))?;
    let session_name = partial.session_name.unwrap_or_else(|| session_id.clone());
    Ok(UiConfig {
        data_dir: partial
            .data_dir
            .ok_or(TuiStartupError::MissingArgument("--data-dir"))?,
        endpoint: partial
            .endpoint
            .ok_or(TuiStartupError::MissingArgument("--endpoint"))?,
        model: partial
            .model
            .ok_or(TuiStartupError::MissingArgument("--model"))?,
        wrapping_key_command: partial
            .wrapping_key_command
            .ok_or(TuiStartupError::MissingArgument("--wrapping-key-command"))?,
        api_key_command: partial.api_key_command,
        session_id: SessionId::parse(session_id).map_err(|_| TuiStartupError::InvalidSessionId)?,
        thread_id: ThreadId::parse(thread_id).map_err(|_| TuiStartupError::InvalidThreadId)?,
        workspace_name: partial
            .workspace_name
            .unwrap_or_else(|| "Arcwise Workspace".to_owned()),
        session_name,
        timeout_seconds: partial.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS),
    })
}

fn next_value(
    arguments: &mut impl Iterator<Item = OsString>,
    flag: &'static str,
) -> Result<OsString, TuiStartupError> {
    arguments.next().ok_or(TuiStartupError::MissingValue(flag))
}

fn next_string(
    arguments: &mut impl Iterator<Item = OsString>,
    flag: &'static str,
) -> Result<String, TuiStartupError> {
    next_value(arguments, flag)?
        .into_string()
        .map_err(|_| TuiStartupError::NonUtf8Value(flag))
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &'static str) -> Result<(), TuiStartupError> {
    if slot.replace(value).is_some() {
        return Err(TuiStartupError::DuplicateArgument(flag));
    }
    Ok(())
}

fn set_once_string(
    slot: &mut Option<String>,
    value: String,
    flag: &'static str,
) -> Result<(), TuiStartupError> {
    if value.is_empty() {
        return Err(TuiStartupError::EmptyValue(flag));
    }
    set_once(slot, value, flag)
}

fn set_once_path(
    slot: &mut Option<PathBuf>,
    value: OsString,
    flag: &'static str,
) -> Result<(), TuiStartupError> {
    if value.is_empty() {
        return Err(TuiStartupError::EmptyValue(flag));
    }
    set_once(slot, PathBuf::from(value), flag)
}

fn read_api_key(command: &Path) -> Result<String, TuiStartupError> {
    let mut bytes = read_secret_command(command, SecretKind::ProviderCredential)?;
    let key = match std::str::from_utf8(&bytes) {
        Ok(text) => text.trim().to_owned(),
        Err(_) => {
            bytes.zeroize();
            return Err(TuiStartupError::SecretEncoding(
                SecretKind::ProviderCredential,
            ));
        }
    };
    bytes.zeroize();
    if key.is_empty() {
        return Err(TuiStartupError::SecretEmpty(SecretKind::ProviderCredential));
    }
    Ok(key)
}

fn read_secret_command(path: &Path, kind: SecretKind) -> Result<Vec<u8>, TuiStartupError> {
    let mut child = Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| TuiStartupError::secret_command_start(kind, error))?;
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let _ignored = child.kill();
            let _ignored = child.wait();
            return Err(TuiStartupError::SecretCommandPipe(kind));
        }
    };
    let mut bytes = Vec::new();
    if let Err(error) = stdout.take(MAX_SECRET_BYTES + 1).read_to_end(&mut bytes) {
        bytes.zeroize();
        let _ignored = child.kill();
        let _ignored = child.wait();
        return Err(TuiStartupError::secret_command_read(kind, error));
    }
    if bytes.len() as u64 > MAX_SECRET_BYTES {
        let terminate_result = child.kill();
        let wait_result = child.wait();
        bytes.zeroize();
        if let Err(error) = terminate_result
            && error.kind() != std::io::ErrorKind::InvalidInput
        {
            return Err(TuiStartupError::secret_command_terminate(kind, error));
        }
        wait_result.map_err(|error| TuiStartupError::secret_command_wait(kind, error))?;
        return Err(TuiStartupError::SecretTooLarge(kind));
    }
    let status = child
        .wait()
        .map_err(|error| TuiStartupError::secret_command_wait(kind, error))?;
    if !status.success() {
        bytes.zeroize();
        return Err(TuiStartupError::SecretCommandFailed(kind));
    }
    Ok(bytes)
}

fn parse_wrapping_key(bytes: &[u8]) -> Result<[u8; 32], TuiStartupError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| TuiStartupError::SecretEncoding(SecretKind::PayloadWrappingKey))?
        .trim();
    if text.len() != 64 {
        return Err(TuiStartupError::WrappingKeyInvalid);
    }
    let mut key = [0_u8; 32];
    for (index, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        let high = decode_hex(pair[0]).ok_or(TuiStartupError::WrappingKeyInvalid)?;
        let low = decode_hex(pair[1]).ok_or(TuiStartupError::WrappingKeyInvalid)?;
        key[index] = (high << 4) | low;
    }
    Ok(key)
}

const fn decode_hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn print_help() {
    println!(
        "Arcwise TUI\n\n\
Usage:\n  arcwise --data-dir PATH --endpoint URL --model NAME \\\n    --wrapping-key-command PATH --session-id ID --thread-id ID [OPTIONS]\n\n\
Options:\n  --api-key-command PATH   Read the provider credential from command stdout\n  --workspace-name NAME    Workspace label shown in the TUI\n  --session-name NAME      Session label shown in the TUI\n  --timeout-seconds N      Provider request timeout (default: 60)\n  -h, --help               Show this help\n\n\
Secret commands receive no stdin. Their output is never logged or persisted as plaintext."
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SecretKind {
    PayloadWrappingKey,
    ProviderCredential,
}

impl SecretKind {
    const fn label(self) -> &'static str {
        match self {
            Self::PayloadWrappingKey => "payload wrapping key",
            Self::ProviderCredential => "provider credential",
        }
    }
}

impl std::fmt::Display for SecretKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

#[derive(Debug, Error)]
enum TuiStartupError {
    #[error("unknown argument {0}; run with --help")]
    UnknownArgument(String),
    #[error("argument name is not valid UTF-8")]
    NonUtf8Flag,
    #[error("value for {0} is not valid UTF-8")]
    NonUtf8Value(&'static str),
    #[error("missing required argument {0}; run with --help")]
    MissingArgument(&'static str),
    #[error("missing value for {0}")]
    MissingValue(&'static str),
    #[error("{0} was provided more than once")]
    DuplicateArgument(&'static str),
    #[error("value for {0} must not be empty")]
    EmptyValue(&'static str),
    #[error("timeout must be a positive integer")]
    InvalidTimeout,
    #[error("session ID is invalid")]
    InvalidSessionId,
    #[error("thread ID is invalid")]
    InvalidThreadId,
    #[error("data directory could not be created: {0}")]
    DataDirectory(String),
    #[error("canonical store owner could not be acquired: {0}")]
    StoreOwner(String),
    #[error("{0} command could not start: {1}")]
    SecretCommandStart(SecretKind, String),
    #[error("{0} command stdout was not available")]
    SecretCommandPipe(SecretKind),
    #[error("{0} command output could not be read: {1}")]
    SecretCommandRead(SecretKind, String),
    #[error("{0} command could not be waited for: {1}")]
    SecretCommandWait(SecretKind, String),
    #[error("oversized {0} command could not be terminated: {1}")]
    SecretCommandTerminate(SecretKind, String),
    #[error("{0} command failed")]
    SecretCommandFailed(SecretKind),
    #[error("{0} command returned more than {MAX_SECRET_BYTES} bytes")]
    SecretTooLarge(SecretKind),
    #[error("{0} command output encoding is invalid")]
    SecretEncoding(SecretKind),
    #[error("{0} command returned an empty value")]
    SecretEmpty(SecretKind),
    #[error("payload wrapping key must be exactly 32 bytes encoded as 64 hexadecimal characters")]
    WrappingKeyInvalid,
    #[error("payload key store could not be opened: {0}")]
    KeyStore(String),
    #[error("canonical ledger could not be opened: {0}")]
    Ledger(String),
    #[error("protected payload store could not be opened: {0}")]
    PayloadStore(String),
    #[error("diagnostic store could not be opened: {0}")]
    Diagnostics(String),
    #[error("model provider configuration is invalid: {0}")]
    Provider(String),
    #[error("incomplete run recovery failed: {0}")]
    Recovery(String),
    #[error("runtime client initialization failed: {0}")]
    Client(String),
    #[error(transparent)]
    Terminal(arcwise_tui::TuiTerminalError),
}

impl TuiStartupError {
    fn data_directory(error: std::io::Error) -> Self {
        Self::DataDirectory(error.to_string())
    }

    fn store_owner(error: arcwise_runtime::StoreOwnerError) -> Self {
        Self::StoreOwner(error.to_string())
    }

    fn secret_command_start(kind: SecretKind, error: std::io::Error) -> Self {
        Self::SecretCommandStart(kind, error.to_string())
    }

    fn secret_command_read(kind: SecretKind, error: std::io::Error) -> Self {
        Self::SecretCommandRead(kind, error.to_string())
    }

    fn secret_command_wait(kind: SecretKind, error: std::io::Error) -> Self {
        Self::SecretCommandWait(kind, error.to_string())
    }

    fn secret_command_terminate(kind: SecretKind, error: std::io::Error) -> Self {
        Self::SecretCommandTerminate(kind, error.to_string())
    }

    fn key_store(error: arcwise_runtime::KeyStoreError) -> Self {
        Self::KeyStore(error.to_string())
    }

    fn ledger(error: arcwise_runtime::LedgerError) -> Self {
        Self::Ledger(error.to_string())
    }

    fn payload_store(error: arcwise_runtime::PayloadStoreError) -> Self {
        Self::PayloadStore(error.to_string())
    }

    fn diagnostics(error: arcwise_runtime::DiagnosticStoreError) -> Self {
        Self::Diagnostics(error.to_string())
    }

    fn provider(error: arcwise_providers::OpenAiCompatibleConfigError) -> Self {
        Self::Provider(error.to_string())
    }

    fn recovery(error: arcwise_runtime::EngineError) -> Self {
        Self::Recovery(error.to_string())
    }

    fn client(error: arcwise_tui::TuiClientError) -> Self {
        Self::Client(error.to_string())
    }

    fn terminal(error: arcwise_tui::TuiTerminalError) -> Self {
        Self::Terminal(error)
    }
}
