use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use arcwise_contracts::{
    ModelDirective, ModelFailure, ModelRequest, ModelResponse, ModelUsage, PermissionAccess,
    PermissionRisk, PermissionScopeKind, PermissionTargetSource, SessionId, ThreadId,
    ToolEffectClass, ToolOutput, ToolPermissionRequirement,
};
use arcwise_providers::{CancellationToken, ModelProvider};
use arcwise_runtime::{
    Engine, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger, ToolRegistry,
};
use arcwise_tui::{InProcessRuntimeClient, RunDisplayStatus, RuntimeClient, TuiApp};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use serde::Serialize;
use serde_json::json;

#[path = "../../arcwise-runtime/tests/support/evidence.rs"]
mod evidence_support;

#[test]
fn in_process_client_submits_to_engine_and_projects_real_tool_and_lineage_data() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(DeterministicProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-tool-intent".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "lookup".to_owned(),
                arguments: json!({"query": "来源🙂"}),
            },
            usage: ModelUsage::default(),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-final".to_owned(),
            directive: ModelDirective::FinalText {
                content: "有依据🙂".to_owned(),
            },
            usage: ModelUsage::default(),
        }),
    ]));
    let tool = Arc::new(ScriptedTool::new(
        "lookup",
        json!({
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"],
            "additionalProperties": false
        }),
        ToolEffectClass::ReadOnly,
        vec![Ok(ToolOutput {
            content: json!({"result": "本地资料"}),
        })],
    ));
    let mut registry = ToolRegistry::new();
    registry.register(tool).into_valid();
    let engine = Arc::new(
        Engine::new(
            ledger,
            payloads,
            provider,
            b"base policy".to_vec(),
            Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid()),
        )
        .with_tools(Arc::new(registry)),
    );
    let client = InProcessRuntimeClient::new(
        engine,
        SessionId::parse("session-tui-runtime").into_valid(),
        ThreadId::parse("thread-tui-runtime").into_valid(),
    );

    let view = client.submit_text("请查来源🙂").into_valid();

    assert_eq!(view.status, RunDisplayStatus::Completed);
    assert_eq!(view.answer.as_deref(), Some("有依据🙂"));
    assert_eq!(
        view.artifact.as_ref().map(|item| item.marker.as_str()),
        Some("[D1]")
    );
    assert_eq!(view.tool_results.len(), 1);
    assert_eq!(view.tool_results[0].name, "lookup");
    assert_eq!(view.tool_results[0].status, "completed");
    assert_eq!(view.tool_results[0].preview, r#"{"result":"本地资料"}"#);
    assert_eq!(view.source_blocks.len(), 1);
    assert_eq!(view.source_blocks[0].marker, "[S1]");
    assert_eq!(view.source_blocks[0].range, "0-4");
    assert_eq!(view.source_blocks[0].label, "Tool result");
}

#[test]
fn in_process_client_restores_and_allows_committed_tool_permission() {
    let directory = tempfile::tempdir().into_valid();
    let ledger = Arc::new(SqliteLedger::open_in_memory().into_valid());
    let keys = Arc::new(InMemoryKeyStore::new());
    let payloads =
        Arc::new(ProtectedPayloadStore::new(directory.path(), ledger.clone(), keys).into_valid());
    let provider = Arc::new(DeterministicProvider::new(vec![
        Ok(ModelResponse {
            provider_request_id: "provider-permission".to_owned(),
            directive: ModelDirective::ToolCall {
                tool_name: "write_note".to_owned(),
                arguments: json!({"text": "保留这条记录"}),
            },
            usage: ModelUsage::default(),
        }),
        Ok(ModelResponse {
            provider_request_id: "provider-after-permission".to_owned(),
            directive: ModelDirective::FinalText {
                content: "已保存".to_owned(),
            },
            usage: ModelUsage::default(),
        }),
    ]));
    let tool = Arc::new(
        ScriptedTool::new(
            "write_note",
            json!({
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
                "additionalProperties": false
            }),
            ToolEffectClass::LocalMutation,
            vec![Ok(ToolOutput {
                content: json!({"saved": true}),
            })],
        )
        .with_permission_requirements(vec![ToolPermissionRequirement {
            kind: PermissionScopeKind::ThreadContext,
            access: PermissionAccess::Write,
            target: PermissionTargetSource::Literal {
                value: "notes.current".to_owned(),
            },
            purpose: "save_note".to_owned(),
            risk: PermissionRisk::Standard,
        }]),
    );
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone()).into_valid();
    let diagnostics = Arc::new(arcwise_runtime::DiagnosticStore::open_in_memory().into_valid());
    let engine = Arc::new(
        Engine::new(
            ledger.clone(),
            payloads,
            provider.clone(),
            b"base policy".to_vec(),
            diagnostics.clone(),
        )
        .with_tools(Arc::new(registry)),
    );
    let session_id = SessionId::parse("session-tui-permission").into_valid();
    let thread_id = ThreadId::parse("thread-tui-permission").into_valid();
    let client = InProcessRuntimeClient::new(engine.clone(), session_id.clone(), thread_id.clone());

    let waiting = client.submit_text("请保存").into_valid();

    assert_eq!(waiting.status, RunDisplayStatus::WaitingForApproval);
    assert!(waiting.answer.is_none());
    let request = waiting.permission_request.into_present();
    assert_eq!(request.items.len(), 1);
    assert_eq!(request.items[0].tool_name, "write_note");
    assert_eq!(
        request.items[0].effect_class,
        ToolEffectClass::LocalMutation
    );
    assert_eq!(request.items[0].argument_hash.as_str().len(), 64);
    assert_eq!(request.items[0].targets.len(), 2);
    assert_eq!(tool.request_count(), 0);
    assert_eq!(provider.request_count(), 1);

    let restored_client = InProcessRuntimeClient::new(engine, session_id, thread_id);
    let mut app =
        TuiApp::new(restored_client, "Local Workspace", "Restored Permission").into_valid();
    let waiting_screen = render(&mut app, 100, 30);
    assert!(waiting_screen.contains("waiting for approval"));
    assert!(waiting_screen.contains("write_note"));
    assert!(waiting_screen.contains("local mutation"));
    assert!(waiting_screen.contains("Thread context /"));
    assert!(waiting_screen.contains("notes.current"));
    assert!(waiting_screen.contains("save_note / standard"));
    assert!(waiting_screen.contains("[A] Allow"));

    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));

    let completed_screen = render(&mut app, 100, 30);
    assert!(completed_screen.contains("completed"));
    assert!(completed_screen.contains("已 保 存"));
    assert!(!completed_screen.contains("[A] Allow"));
    assert_eq!(tool.request_count(), 1);
    assert_eq!(provider.request_count(), 2);
    assert!(app.client().pending_permission().into_valid().is_none());

    let events = ledger.replay(None, 10_000).into_valid();
    let run_id = arcwise_contracts::RunId::parse(waiting.run_id).into_valid();
    evidence_support::write_runtime_domain_evidence(
        &["E2E-HITL-003"],
        &events,
        diagnostics.as_ref(),
        &[run_id],
    )
    .into_valid();
    write_client_capture_evidence(&waiting_screen);
}

fn render<C: RuntimeClient>(app: &mut TuiApp<C>, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).into_valid();
    terminal.draw(|frame| app.render(frame)).into_valid();
    let buffer = terminal.backend().buffer();
    let mut rendered = String::new();
    for y in 0..height {
        for x in 0..width {
            rendered.push_str(buffer[(x, y)].symbol());
        }
        rendered.push('\n');
    }
    rendered
}

fn write_client_capture_evidence(screen: &str) {
    let Some(scenario_id) = std::env::var("ARCWISE_E2E_SCENARIO").ok() else {
        return;
    };
    if scenario_id != "E2E-HITL-003" {
        return;
    }
    let directory = std::env::var_os("ARCWISE_E2E_EVIDENCE_DIR")
        .map(std::path::PathBuf::from)
        .into_present();
    fs::create_dir_all(&directory).into_valid();
    let evidence = ClientCaptureEvidence {
        scenario_id: &scenario_id,
        terminal_transcript_hash: arcwise_contracts::Sha256Digest::hash_bytes(screen.as_bytes()),
        state: "permission_request_visible",
    };
    let bytes = serde_json::to_vec_pretty(&evidence).into_valid();
    fs::write(
        directory.join(format!("client-capture-{scenario_id}.json")),
        bytes,
    )
    .into_valid();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientCaptureEvidence<'a> {
    scenario_id: &'a str,
    terminal_transcript_hash: arcwise_contracts::Sha256Digest,
    state: &'static str,
}

struct DeterministicProvider {
    responses: Mutex<Vec<Result<ModelResponse, ModelFailure>>>,
    request_count: AtomicUsize,
}

impl DeterministicProvider {
    fn new(mut responses: Vec<Result<ModelResponse, ModelFailure>>) -> Self {
        responses.reverse();
        Self {
            responses: Mutex::new(responses),
            request_count: AtomicUsize::new(0),
        }
    }

    fn request_count(&self) -> usize {
        self.request_count.load(Ordering::SeqCst)
    }
}

impl ModelProvider for DeterministicProvider {
    fn complete(
        &self,
        _request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
        self.request_count.fetch_add(1, Ordering::SeqCst);
        self.responses
            .lock()
            .map_err(|_| ModelFailure {
                provider_request_id: None,
                stable_code: "TEST_STATE_CORRUPT".to_owned(),
                safe_summary: "test provider state is corrupt".to_owned(),
                retryable: false,
                usage: arcwise_contracts::ModelUsage::default(),
            })?
            .pop()
            .ok_or_else(|| ModelFailure {
                provider_request_id: None,
                stable_code: "TEST_SCRIPT_EXHAUSTED".to_owned(),
                safe_summary: "test provider script is exhausted".to_owned(),
                retryable: false,
                usage: arcwise_contracts::ModelUsage::default(),
            })?
    }
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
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
