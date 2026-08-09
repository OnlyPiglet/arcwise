use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};

use arcwise_contracts::{
    CallRef, ModelDirective, ModelInput, ModelInputRole, ModelRequest, RunId, Sha256Digest, TurnId,
};
use arcwise_providers::{
    CancellationToken, ModelProvider, OpenAiCompatibleConfig, OpenAiCompatibleProvider,
};

#[test]
fn openai_compatible_provider_maps_a_non_streaming_response() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let (request_tx, request_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 16 * 1024];
        let length = stream.read(&mut request).into_valid();
        request.truncate(length);
        request_tx.send(request).into_valid();
        let body = br#"{"id":"provider-request-http-1","choices":[{"message":{"content":"answer from http"}}],"usage":{"prompt_tokens":3,"completion_tokens":4}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(response.as_bytes()).into_valid();
        stream.write_all(body).into_valid();
        stream.flush().into_valid();
    });
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        endpoint: format!("http://{address}/v1/chat/completions"),
        api_key: Some("test-secret-token".to_owned()),
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();

    let response = provider
        .complete(&request(), &CancellationToken::new())
        .into_valid();

    assert_eq!(response.provider_request_id, "provider-request-http-1");
    assert_eq!(response.usage.input_tokens, 3);
    assert_eq!(response.usage.output_tokens, 4);
    assert_eq!(
        response.directive,
        ModelDirective::FinalText {
            content: "answer from http".to_owned()
        }
    );
    let raw_request = String::from_utf8(request_rx.recv().into_valid()).into_valid();
    let normalized_headers = raw_request.to_ascii_lowercase();
    assert!(normalized_headers.contains("authorization: bearer test-secret-token"));
    assert!(raw_request.contains("\"model\":\"test-model\""));
    assert!(raw_request.contains("\"content\":\"question\""));
    server.join().into_valid();
}

#[test]
fn cancellation_before_dispatch_does_not_attempt_network_fallback() {
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        endpoint: "http://127.0.0.1:1/v1/chat/completions".to_owned(),
        api_key: Some("must-not-appear".to_owned()),
        model: "test-model".to_owned(),
        request_timeout: Duration::from_millis(100),
    })
    .into_valid();
    let cancellation = CancellationToken::new();
    cancellation.cancel();

    let failure = provider.complete(&request(), &cancellation).into_error();

    assert_eq!(failure.stable_code, "MODEL_CANCELLED_BEFORE_DISPATCH");
    assert!(!failure.safe_summary.contains("must-not-appear"));
}

fn request() -> ModelRequest {
    ModelRequest {
        call_ref: CallRef::parse("model-call-http-1").into_valid(),
        run_id: RunId::parse("run-http-1").into_valid(),
        turn_id: TurnId::parse("turn-http-1").into_valid(),
        snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
        inputs: vec![ModelInput {
            role: ModelInputRole::User,
            content: "question".to_owned(),
            content_hash: Sha256Digest::hash_bytes(b"question"),
        }],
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

trait IntoError<E> {
    fn into_error(self) -> E;
}

impl<T, E> IntoError<E> for Result<T, E> {
    fn into_error(self) -> E {
        match self {
            Ok(_) => {
                eprintln!("expected an error");
                std::process::abort();
            }
            Err(error) => error,
        }
    }
}
