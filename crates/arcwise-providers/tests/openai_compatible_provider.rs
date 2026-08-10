use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};

use arcwise_contracts::{
    CallRef, ModelDirective, ModelInput, ModelInputRole, ModelRequest, ModelStreamEvent, RunId,
    Sha256Digest, TurnId,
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
    assert_eq!(
        response.usage.tokens.map(|usage| usage.input_tokens),
        Some(3)
    );
    assert_eq!(
        response.usage.tokens.map(|usage| usage.output_tokens),
        Some(4)
    );
    assert_eq!(response.usage.cost_microunits, None);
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
fn openai_compatible_provider_emits_sse_text_deltas_and_terminal_usage() {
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
        let body = concat!(
            "data: {\"id\":\"provider-stream-http-1\",\"choices\":[{\"delta\":{\"content\":\"证据\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"provider-stream-http-1\",\"choices\":[{\"delta\":{\"content\":\"🙂e\\u0301\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"provider-stream-http-1\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":3}}\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(response.as_bytes()).into_valid();
        stream.write_all(body.as_bytes()).into_valid();
        stream.flush().into_valid();
    });
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        endpoint: format!("http://{address}/v1/chat/completions"),
        api_key: Some("test-stream-secret".to_owned()),
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();
    let cancellation = CancellationToken::new();

    let mut response_stream = provider.stream(&request(), &cancellation).into_valid();
    let mut events = Vec::new();
    while let Some(event) = response_stream.next_event(&cancellation).into_valid() {
        events.push(event);
    }

    assert_eq!(
        events,
        vec![
            ModelStreamEvent::Started {
                provider_request_id: "provider-stream-http-1".to_owned(),
            },
            ModelStreamEvent::TextDelta {
                content: "证据".to_owned(),
            },
            ModelStreamEvent::TextDelta {
                content: "🙂e\u{301}".to_owned(),
            },
            ModelStreamEvent::Completed {
                response: arcwise_contracts::ModelResponse {
                    provider_request_id: "provider-stream-http-1".to_owned(),
                    directive: ModelDirective::FinalText {
                        content: "证据🙂e\u{301}".to_owned(),
                    },
                    usage: arcwise_contracts::ModelUsage::tokens_known(5, 3),
                },
            },
        ]
    );
    let raw_request = String::from_utf8(request_rx.recv().into_valid()).into_valid();
    let normalized_headers = raw_request.to_ascii_lowercase();
    assert!(normalized_headers.contains("authorization: bearer test-stream-secret"));
    assert!(raw_request.contains("\"stream\":true"));
    assert!(raw_request.contains("\"include_usage\":true"));
    let request_body = raw_request
        .split_once("\r\n\r\n")
        .map_or("", |(_, body)| body);
    assert!(!request_body.contains("test-stream-secret"));
    server.join().into_valid();
}

#[test]
fn openai_compatible_provider_rejects_a_changed_stream_request_id() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 16 * 1024];
        let _request_length = stream.read(&mut request).into_valid();
        let body = concat!(
            "data: {\"id\":\"provider-stream-http-1\",\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"provider-stream-http-2\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(response.as_bytes()).into_valid();
        stream.write_all(body.as_bytes()).into_valid();
        stream.flush().into_valid();
    });
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        endpoint: format!("http://{address}/v1/chat/completions"),
        api_key: None,
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();
    let cancellation = CancellationToken::new();
    let mut response_stream = provider.stream(&request(), &cancellation).into_valid();

    assert_eq!(
        response_stream.next_event(&cancellation).into_valid(),
        Some(ModelStreamEvent::Started {
            provider_request_id: "provider-stream-http-1".to_owned(),
        })
    );
    assert_eq!(
        response_stream.next_event(&cancellation).into_valid(),
        Some(ModelStreamEvent::TextDelta {
            content: "partial".to_owned(),
        })
    );
    let failure = response_stream.next_event(&cancellation).into_error();

    assert_eq!(failure.stable_code, "MODEL_STREAM_REQUEST_ID_CHANGED");
    assert_eq!(
        failure.provider_request_id.as_deref(),
        Some("provider-stream-http-1")
    );
    assert!(!failure.retryable);
    assert_eq!(response_stream.next_event(&cancellation).into_valid(), None);
    server.join().into_valid();
}

#[test]
fn openai_compatible_provider_reports_early_stream_disconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 16 * 1024];
        let _request_length = stream.read(&mut request).into_valid();
        let body = "data: {\"id\":\"provider-stream-http-1\",\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}]}\n\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(response.as_bytes()).into_valid();
        stream.write_all(body.as_bytes()).into_valid();
        stream.flush().into_valid();
    });
    let provider = OpenAiCompatibleProvider::new(OpenAiCompatibleConfig {
        endpoint: format!("http://{address}/v1/chat/completions"),
        api_key: None,
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();
    let cancellation = CancellationToken::new();
    let mut response_stream = provider.stream(&request(), &cancellation).into_valid();

    assert_eq!(
        response_stream.next_event(&cancellation).into_valid(),
        Some(ModelStreamEvent::Started {
            provider_request_id: "provider-stream-http-1".to_owned(),
        })
    );
    assert_eq!(
        response_stream.next_event(&cancellation).into_valid(),
        Some(ModelStreamEvent::TextDelta {
            content: "partial".to_owned(),
        })
    );
    let failure = response_stream.next_event(&cancellation).into_error();

    assert_eq!(failure.stable_code, "MODEL_STREAM_ENDED_EARLY");
    assert_eq!(
        failure.provider_request_id.as_deref(),
        Some("provider-stream-http-1")
    );
    assert!(failure.retryable);
    assert_eq!(response_stream.next_event(&cancellation).into_valid(), None);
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
