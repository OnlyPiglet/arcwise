use std::sync::{Arc, Mutex};

use arcwise_contracts::{
    ModelDirective, ModelFailure, ModelRequest, ModelResponse, ModelUsage, SessionId, ThreadId,
    ToolEffectClass, ToolOutput,
};
use arcwise_providers::{CancellationToken, ModelProvider};
use arcwise_runtime::{
    Engine, InMemoryKeyStore, ProtectedPayloadStore, ScriptedTool, SqliteLedger, ToolRegistry,
};
use arcwise_tui::{InProcessRuntimeClient, RunDisplayStatus, RuntimeClient};
use serde_json::json;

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

struct DeterministicProvider {
    responses: Mutex<Vec<Result<ModelResponse, ModelFailure>>>,
}

impl DeterministicProvider {
    fn new(mut responses: Vec<Result<ModelResponse, ModelFailure>>) -> Self {
        responses.reverse();
        Self {
            responses: Mutex::new(responses),
        }
    }
}

impl ModelProvider for DeterministicProvider {
    fn complete(
        &self,
        _request: &ModelRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ModelResponse, ModelFailure> {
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
