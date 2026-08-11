use arcwise_contracts::{
    CallRef, ModelDirective, ModelFailure, ModelInput, ModelInputRole, ModelRequest, ModelResponse,
    ModelUsage, RunId, Sha256Digest, TurnId,
};
use arcwise_providers::{CancellationToken, ModelProvider, ScriptedProvider};

#[test]
fn scripted_provider_returns_each_result_once_without_fallback_content() {
    let success = ModelResponse {
        provider_request_id: "provider-1".to_owned(),
        directive: ModelDirective::FinalText {
            content: "answer".to_owned(),
        },
        usage: ModelUsage::known(2, 1, 0),
    };
    let failure = ModelFailure {
        provider_request_id: Some("provider-2".to_owned()),
        stable_code: "UPSTREAM_UNAVAILABLE".to_owned(),
        safe_summary: "provider unavailable".to_owned(),
        retryable: true,
        usage: ModelUsage::default(),
    };
    let provider = ScriptedProvider::new(vec![Ok(success.clone()), Err(failure.clone())]);
    let request = request();
    let cancellation = CancellationToken::new();

    assert_eq!(provider.complete(&request, &cancellation), Ok(success));
    assert_eq!(provider.complete(&request, &cancellation), Err(failure));
    assert!(provider.complete(&request, &cancellation).is_err());
    assert_eq!(provider.request_count(), 3);
}

fn request() -> ModelRequest {
    ModelRequest {
        call_ref: CallRef::parse("model-call-1").into_valid(),
        run_id: RunId::parse("run-1").into_valid(),
        turn_id: TurnId::parse("turn-1").into_valid(),
        run_snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
        model_context_snapshot_id: arcwise_contracts::ModelContextSnapshotId::parse(
            "model-context-snapshot-scripted-test",
        )
        .into_valid(),
        model_context_snapshot_hash: Sha256Digest::hash_bytes(b"model-context-snapshot"),
        inputs: vec![ModelInput {
            role: ModelInputRole::User,
            content: "question".to_owned(),
            content_hash: Sha256Digest::hash_bytes(b"question"),
        }],
        tool_rounds: Vec::new(),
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
