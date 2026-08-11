use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};

use arcwise_contracts::{
    CallRef, ModelDirective, ModelInput, ModelInputRole, ModelRequest, ModelStreamEvent,
    ModelToolCall, ModelToolResult, ModelToolRound, RunId, Sha256Digest, TurnId,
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
fn openai_compatible_provider_preserves_multiple_tool_calls_in_provider_order() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 16 * 1024];
        let _length = stream.read(&mut request).into_valid();
        let body = br#"{"id":"provider-tools-1","choices":[{"message":{"content":null,"tool_calls":[{"id":"provider-call-a","type":"function","function":{"name":"lookup","arguments":"{\"query\":\"alpha\"}"}},{"id":"provider-call-b","type":"function","function":{"name":"lookup","arguments":"{\"query\":\"beta\"}"}}]}}],"usage":{"prompt_tokens":4,"completion_tokens":6}}"#;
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
        api_key: None,
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();

    let response = provider
        .complete(&request(), &CancellationToken::new())
        .into_valid();

    assert_eq!(
        response.directive,
        ModelDirective::ToolCalls {
            calls: vec![
                ModelToolCall {
                    provider_call_id: "provider-call-a".to_owned(),
                    tool_name: "lookup".to_owned(),
                    arguments: serde_json::json!({"query": "alpha"}),
                },
                ModelToolCall {
                    provider_call_id: "provider-call-b".to_owned(),
                    tool_name: "lookup".to_owned(),
                    arguments: serde_json::json!({"query": "beta"}),
                },
            ],
        }
    );
    server.join().into_valid();
}

#[test]
fn openai_compatible_provider_assembles_streamed_tool_call_arguments_by_index() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 16 * 1024];
        let _length = stream.read(&mut request).into_valid();
        let body = concat!(
            "data: {\"id\":\"provider-stream-tools-1\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call-a\",\"type\":\"function\",\"function\":{\"name\":\"lookup\",\"arguments\":\"{\\\"query\\\":\"}},{\"index\":1,\"id\":\"call-b\",\"type\":\"function\",\"function\":{\"name\":\"lookup\",\"arguments\":\"{\\\"query\\\":\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"provider-stream-tools-1\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"alpha\\\"}\"}},{\"index\":1,\"function\":{\"arguments\":\"\\\"beta\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":6}}\n\n",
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
    let mut stream = provider.stream(&request(), &cancellation).into_valid();

    assert!(matches!(
        stream.next_event(&cancellation).into_valid(),
        Some(ModelStreamEvent::Started { .. })
    ));
    let completed = stream.next_event(&cancellation).into_valid();
    assert_eq!(
        completed,
        Some(ModelStreamEvent::Completed {
            response: arcwise_contracts::ModelResponse {
                provider_request_id: "provider-stream-tools-1".to_owned(),
                directive: ModelDirective::ToolCalls {
                    calls: vec![
                        ModelToolCall {
                            provider_call_id: "call-a".to_owned(),
                            tool_name: "lookup".to_owned(),
                            arguments: serde_json::json!({"query": "alpha"}),
                        },
                        ModelToolCall {
                            provider_call_id: "call-b".to_owned(),
                            tool_name: "lookup".to_owned(),
                            arguments: serde_json::json!({"query": "beta"}),
                        },
                    ],
                },
                usage: arcwise_contracts::ModelUsage::tokens_known(4, 6),
            },
        })
    );
    assert_eq!(stream.next_event(&cancellation).into_valid(), None);
    server.join().into_valid();
}

#[test]
fn openai_compatible_provider_sends_assistant_calls_and_correlated_tool_results() {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let (request_tx, request_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .into_valid();
        let mut request = vec![0_u8; 32 * 1024];
        let length = stream.read(&mut request).into_valid();
        request.truncate(length);
        request_tx.send(request).into_valid();
        let body = br#"{"id":"provider-after-tools","choices":[{"message":{"content":"combined"}}],"usage":{"prompt_tokens":8,"completion_tokens":1}}"#;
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
        api_key: None,
        model: "test-model".to_owned(),
        request_timeout: Duration::from_secs(5),
    })
    .into_valid();
    let mut model_request = request();
    model_request.tool_rounds = vec![
        ModelToolRound {
            model_call_ref: CallRef::generate(),
            results: vec![
                tool_result("tool-call-a", "alpha", r#"{"result":"a"}"#),
                tool_result("tool-call-b", "beta", r#"{"result":"b"}"#),
            ],
        },
        ModelToolRound {
            model_call_ref: CallRef::generate(),
            results: vec![tool_result("tool-call-c", "gamma", r#"{"result":"c"}"#)],
        },
    ];

    let response = provider
        .complete(&model_request, &CancellationToken::new())
        .into_valid();

    assert_eq!(
        response.directive,
        ModelDirective::FinalText {
            content: "combined".to_owned(),
        }
    );
    let raw_request = String::from_utf8(request_rx.recv().into_valid()).into_valid();
    let body = raw_request
        .split_once("\r\n\r\n")
        .map_or("", |(_, body)| body);
    let json: serde_json::Value = serde_json::from_str(body).into_valid();
    let messages = json["messages"].as_array().into_present();
    assert_eq!(messages.len(), 6);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["tool_calls"][0]["id"], "tool-call-a");
    assert_eq!(messages[1]["tool_calls"][1]["id"], "tool-call-b");
    assert_eq!(messages[2]["role"], "tool");
    assert_eq!(messages[2]["tool_call_id"], "tool-call-a");
    assert_eq!(messages[3]["tool_call_id"], "tool-call-b");
    assert_eq!(messages[4]["role"], "assistant");
    assert_eq!(messages[4]["tool_calls"].as_array().into_present().len(), 1);
    assert_eq!(messages[4]["tool_calls"][0]["id"], "tool-call-c");
    assert_eq!(messages[5]["role"], "tool");
    assert_eq!(messages[5]["tool_call_id"], "tool-call-c");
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
        run_snapshot_hash: Sha256Digest::hash_bytes(b"snapshot"),
        model_context_snapshot_id: arcwise_contracts::ModelContextSnapshotId::parse(
            "model-context-snapshot-provider-test",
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

fn tool_result(provider_call_id: &str, query: &str, content: &str) -> ModelToolResult {
    ModelToolResult {
        call_ref: CallRef::generate(),
        provider_call_id: provider_call_id.to_owned(),
        tool_name: "lookup".to_owned(),
        arguments: serde_json::json!({"query": query}),
        content: content.to_owned(),
        content_hash: Sha256Digest::hash_bytes(content.as_bytes()),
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
