#![cfg(unix)]

use std::{
    fs::{self, File},
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use arcwise_contracts::{DomainEvent, Sha256Digest};
use arcwise_runtime::build_run_trace;
use arcwise_runtime::{DiagnosticStore, SqliteLedger, build_projection};
use junit_report::{Duration as JunitDuration, ReportBuilder, TestCase, TestSuiteBuilder};
use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
use serde::Serialize;

const SCENARIO_ID: &str = "E2E-RUN-001";
const THREAD_ID: &str = "thread-pty-process";
const USER_INPUT: &str = "问题🙂";
const MODEL_OUTPUT: &str = "可追溯回答🙂";
const PROCESS_TIMEOUT: Duration = Duration::from_secs(15);

#[test]
fn real_tui_process_submits_unicode_resizes_searches_and_restores_terminal() {
    let directory = tempfile::tempdir().into_valid();
    let key_command = create_key_command(directory.path());
    let (endpoint, request_receiver, server) = start_model_server();
    let pty_system = NativePtySystem::default();
    let pair = pty_system
        .openpty(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .into_valid();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_arcwise"));
    command.args([
        "--data-dir".as_ref(),
        directory.path().as_os_str(),
        "--endpoint".as_ref(),
        endpoint.as_ref(),
        "--model".as_ref(),
        "fixture-model".as_ref(),
        "--wrapping-key-command".as_ref(),
        key_command.as_os_str(),
        "--session-id".as_ref(),
        "session-pty-process".as_ref(),
        "--thread-id".as_ref(),
        THREAD_ID.as_ref(),
        "--workspace-name".as_ref(),
        "PTY Workspace".as_ref(),
        "--session-name".as_ref(),
        "PTY Session".as_ref(),
        "--timeout-seconds".as_ref(),
        "5".as_ref(),
    ]);
    let mut child = pair.slave.spawn_command(command).into_valid();
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().into_valid();
    let (output_sender, output_receiver) = mpsc::channel();
    let reader_thread = std::thread::spawn(move || {
        let mut buffer = [0_u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => return,
                Ok(length) => {
                    if output_sender.send(buffer[..length].to_vec()).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    let mut writer = pair.master.take_writer().into_valid();
    let mut transcript = Vec::new();
    let mut terminal_parser = vt100::Parser::new(30, 100, 0);

    wait_for_screen(
        &output_receiver,
        &mut transcript,
        &mut terminal_parser,
        "Arcwise",
    );
    writer.write_all(USER_INPUT.as_bytes()).into_valid();
    writer.write_all(b"\r").into_valid();
    writer.flush().into_valid();
    wait_for_screen(
        &output_receiver,
        &mut transcript,
        &mut terminal_parser,
        MODEL_OUTPUT,
    );
    let request = request_receiver.recv_timeout(PROCESS_TIMEOUT).into_valid();
    assert!(request.contains(USER_INPUT));

    pair.master
        .resize(PtySize {
            rows: 20,
            cols: 70,
            pixel_width: 0,
            pixel_height: 0,
        })
        .into_valid();
    terminal_parser.set_size(20, 70);
    writer.write_all(&[0x10]).into_valid();
    writer.write_all(b"source").into_valid();
    writer.flush().into_valid();
    wait_for_screen(
        &output_receiver,
        &mut transcript,
        &mut terminal_parser,
        "/sources",
    );

    writer.write_all(&[0x1b]).into_valid();
    writer.flush().into_valid();
    wait_for_screen_absent(
        &output_receiver,
        &mut transcript,
        &mut terminal_parser,
        "Command Search",
    );
    writer.write_all(&[0x11]).into_valid();
    writer.flush().into_valid();
    drop(writer);
    let mut killer = child.clone_killer();
    let (status_sender, status_receiver) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ignored = status_sender.send(child.wait());
    });
    let status = match status_receiver.recv_timeout(PROCESS_TIMEOUT) {
        Ok(result) => result.into_valid(),
        Err(error) => {
            let _ignored = killer.kill();
            eprintln!("TUI process did not exit: {error}");
            std::process::abort();
        }
    };
    assert!(status.success(), "TUI exited with {status}");
    drop(pair.master);
    waiter.join().into_valid();
    reader_thread.join().into_valid();
    while let Ok(chunk) = output_receiver.try_recv() {
        transcript.extend(chunk);
    }

    assert!(contains_bytes(&transcript, b"\x1b[?1049h"));
    assert!(contains_bytes(&transcript, b"\x1b[?1049l"));
    assert!(contains_bytes(&transcript, b"\x1b[?25h"));
    assert!(!contains_bytes(&transcript, b"panicked at"));
    server.join().into_valid();

    let ledger = SqliteLedger::open(directory.path().join("ledger.sqlite3")).into_valid();
    let events = ledger.replay(None, 10_000).into_valid();
    let run_id = events
        .iter()
        .find_map(|event| event.run_id.clone())
        .into_present();
    let turn_id = events
        .iter()
        .find_map(|event| event.turn_id.clone())
        .into_present();
    let termination_count = events
        .iter()
        .filter(|event| matches!(event.event, DomainEvent::RunTerminated(_)))
        .count();
    assert_eq!(termination_count, 1);
    let projection = build_projection(&events).into_valid();
    assert_eq!(projection.artifacts.len(), 1);
    assert!(projection.artifacts[0].validated);
    assert!(projection.artifacts[0].published);
    let diagnostic_store =
        DiagnosticStore::open(directory.path().join("diagnostics.sqlite3")).into_valid();
    let diagnostics = diagnostic_store
        .query(&arcwise_contracts::DiagnosticQuery::default())
        .into_valid();
    assert!(!diagnostics.is_empty());
    let trace = build_run_trace(&events, &run_id).into_valid();
    trace.validate_hash().into_valid();
    let diagnostic_log = diagnostic_store
        .export_log(&arcwise_contracts::DiagnosticQuery {
            run_id: Some(run_id.clone()),
            ..arcwise_contracts::DiagnosticQuery::default()
        })
        .into_valid();
    diagnostic_log.validate_hash().into_valid();
    assert_eq!(diagnostic_log.records.len(), diagnostics.len());
    assert_protected_data_is_not_plaintext(directory.path());

    let trace_evidence = write_typed_evidence(
        &format!("trace-{SCENARIO_ID}.json"),
        "run-trace",
        trace.events.len(),
        trace.state_hash.as_str(),
        &trace,
    );
    let structured_log_evidence = write_typed_evidence(
        &format!("structured-log-{SCENARIO_ID}.json"),
        "structured-log",
        diagnostic_log.records.len(),
        diagnostic_log.state_hash.as_str(),
        &diagnostic_log,
    );

    let evidence = EvidenceBundle {
        schema_version: 1,
        scenario_id: SCENARIO_ID,
        status: "target-passing",
        surface: "tui-process-pty",
        test_target: "arcwise-tui/pty_process",
        thread_id: THREAD_ID,
        run_id: run_id.as_str(),
        turn_id: turn_id.as_str(),
        exit_code: status.exit_code(),
        ledger_event_count: events.len(),
        termination_count,
        diagnostic_count: diagnostics.len(),
        structured_log_record_count: diagnostic_log.records.len(),
        structured_log_summary_hash: diagnostic_log.state_hash.to_string(),
        structured_log_evidence,
        trace_event_count: trace.events.len(),
        trace_summary_hash: trace.state_hash.to_string(),
        trace_evidence,
        artifact_count: projection.artifacts.len(),
        projection_state_hash: projection.state_hash.to_string(),
        terminal_transcript_hash: Sha256Digest::hash_bytes(&transcript).to_string(),
        assertions: vec![
            "unicode input reached the model provider",
            "published output was visible in the real TUI process",
            "PTY resize preserved the session and composer state",
            "command search remained keyboard accessible",
            "alternate screen and cursor state were restored",
            "ledger contains exactly one typed Run termination",
        ],
    };
    write_evidence(&evidence);
    assert_evidence_has_no_protected_body();
}

fn create_key_command(directory: &Path) -> PathBuf {
    let path = directory.join("wrapping-key-command.sh");
    fs::write(
        &path,
        "#!/bin/sh\nprintf '%s\\n' '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f'\n",
    )
    .into_valid();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).into_valid();
    path
}

fn start_model_server() -> (String, mpsc::Receiver<String>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").into_valid();
    let address = listener.local_addr().into_valid();
    let (request_sender, request_receiver) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().into_valid();
        stream.set_read_timeout(Some(PROCESS_TIMEOUT)).into_valid();
        let request = read_http_request(&mut stream);
        request_sender
            .send(String::from_utf8(request).into_valid())
            .into_valid();
        let body = format!(
            "data: {{\"id\":\"provider-pty-1\",\"choices\":[{{\"delta\":{{\"content\":\"{MODEL_OUTPUT}\"}},\"finish_reason\":null}}]}}\n\n\
             data: {{\"id\":\"provider-pty-1\",\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":3,\"completion_tokens\":4}}}}\n\n\
             data: [DONE]\n\n"
        );
        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(headers.as_bytes()).into_valid();
        stream.write_all(body.as_bytes()).into_valid();
        stream.flush().into_valid();
    });
    (
        format!("http://{address}/v1/chat/completions"),
        request_receiver,
        server,
    )
}

fn read_http_request(stream: &mut impl Read) -> Vec<u8> {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let length = stream.read(&mut buffer).into_valid();
        if length == 0 {
            return request;
        }
        request.extend_from_slice(&buffer[..length]);
        let Some(header_end) = find_bytes(&request, b"\r\n\r\n") else {
            continue;
        };
        let headers = String::from_utf8_lossy(&request[..header_end]);
        let content_length = headers
            .lines()
            .find_map(|line| {
                line.split_once(':').and_then(|(name, value)| {
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
            })
            .unwrap_or(0);
        if request.len() >= header_end + 4 + content_length {
            return request;
        }
    }
}

fn wait_for_screen(
    receiver: &mpsc::Receiver<Vec<u8>>,
    transcript: &mut Vec<u8>,
    terminal_parser: &mut vt100::Parser,
    expected: &str,
) {
    let deadline = Instant::now() + PROCESS_TIMEOUT;
    while !terminal_parser.screen().contents().contains(expected) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            eprintln!(
                "timed out waiting for PTY screen {expected:?}; transcript hash {}",
                Sha256Digest::hash_bytes(transcript)
            );
            std::process::abort();
        }
        match receiver.recv_timeout(remaining) {
            Ok(chunk) => {
                terminal_parser.process(&chunk);
                transcript.extend(chunk);
            }
            Err(error) => {
                eprintln!(
                    "PTY output ended before {expected:?}: {error}; screen={:?}",
                    terminal_parser.screen().contents()
                );
                std::process::abort();
            }
        }
    }
}

fn wait_for_screen_absent(
    receiver: &mpsc::Receiver<Vec<u8>>,
    transcript: &mut Vec<u8>,
    terminal_parser: &mut vt100::Parser,
    unexpected: &str,
) {
    let deadline = Instant::now() + PROCESS_TIMEOUT;
    while terminal_parser.screen().contents().contains(unexpected) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            eprintln!(
                "timed out waiting for PTY screen to remove {unexpected:?}; transcript hash {}",
                Sha256Digest::hash_bytes(transcript)
            );
            std::process::abort();
        }
        match receiver.recv_timeout(remaining) {
            Ok(chunk) => {
                terminal_parser.process(&chunk);
                transcript.extend(chunk);
            }
            Err(error) => {
                eprintln!(
                    "PTY output ended while {unexpected:?} remained: {error}; screen={:?}",
                    terminal_parser.screen().contents()
                );
                std::process::abort();
            }
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    find_bytes(haystack, needle).is_some()
}

fn assert_protected_data_is_not_plaintext(directory: &Path) {
    let protected_values: [&[u8]; 3] = [
        USER_INPUT.as_bytes(),
        MODEL_OUTPUT.as_bytes(),
        b"000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    ];
    let mut files = vec![
        directory.join("ledger.sqlite3"),
        directory.join("ledger.sqlite3-wal"),
        directory.join("diagnostics.sqlite3"),
        directory.join("diagnostics.sqlite3-wal"),
        directory.join("payload-keys.json"),
    ];
    let payload_directory = directory.join("payloads");
    if let Ok(entries) = fs::read_dir(payload_directory) {
        files.extend(entries.filter_map(|entry| entry.ok().map(|entry| entry.path())));
    }
    for file in files.into_iter().filter(|file| file.is_file()) {
        let bytes = fs::read(&file).into_valid();
        for protected in protected_values {
            assert!(
                !contains_bytes(&bytes, protected),
                "protected plaintext appeared in {}",
                file.display()
            );
        }
    }
}

fn assert_evidence_has_no_protected_body() {
    let directory = evidence_directory();
    for file in [
        directory.join(format!("{SCENARIO_ID}.json")),
        directory.join(format!("junit-{SCENARIO_ID}.xml")),
        directory.join(format!("trace-{SCENARIO_ID}.json")),
        directory.join(format!("structured-log-{SCENARIO_ID}.json")),
    ] {
        let bytes = fs::read(&file).into_valid();
        assert!(!contains_bytes(&bytes, USER_INPUT.as_bytes()));
        assert!(!contains_bytes(&bytes, MODEL_OUTPUT.as_bytes()));
        assert!(!contains_bytes(
            &bytes,
            b"000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
        ));
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|candidate| candidate == needle)
}

fn evidence_directory() -> PathBuf {
    std::env::var_os("ARCWISE_E2E_EVIDENCE_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-evidence"),
        PathBuf::from,
    )
}

fn write_evidence(evidence: &EvidenceBundle<'_>) {
    let directory = evidence_directory();
    fs::create_dir_all(&directory).into_valid();
    let json_path = directory.join(format!("{SCENARIO_ID}.json"));
    let json = serde_json::to_vec_pretty(evidence).into_valid();
    fs::write(&json_path, json).into_valid();

    let testcase = TestCase::success(
        "real_tui_process_submits_unicode_resizes_searches_and_restores_terminal",
        JunitDuration::ZERO,
    );
    let suite = TestSuiteBuilder::new(SCENARIO_ID)
        .add_testcase(testcase)
        .set_system_out(&format!(
            "evidence={} run_id={} turn_id={}",
            json_path.display(),
            evidence.run_id,
            evidence.turn_id
        ))
        .build();
    let report = ReportBuilder::new().add_testsuite(suite).build();
    let mut output = File::create(directory.join(format!("junit-{SCENARIO_ID}.xml"))).into_valid();
    report.write_xml(&mut output).into_valid();
}

fn write_typed_evidence<T: Serialize>(
    file_name: &str,
    artifact_kind: &str,
    record_count: usize,
    state_hash: &str,
    payload: &T,
) -> EvidenceFile {
    let directory = evidence_directory();
    fs::create_dir_all(&directory).into_valid();
    let envelope = TypedEvidence {
        schema_version: 1,
        scenario_id: SCENARIO_ID,
        artifact_kind,
        record_count,
        state_hash,
        payload,
    };
    let json = serde_json::to_vec_pretty(&envelope).into_valid();
    fs::write(directory.join(file_name), &json).into_valid();
    EvidenceFile {
        path: file_name.to_owned(),
        sha256: Sha256Digest::hash_bytes(&json).to_string(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EvidenceBundle<'a> {
    schema_version: u64,
    scenario_id: &'a str,
    status: &'a str,
    surface: &'a str,
    test_target: &'a str,
    thread_id: &'a str,
    run_id: &'a str,
    turn_id: &'a str,
    exit_code: u32,
    ledger_event_count: usize,
    termination_count: usize,
    diagnostic_count: usize,
    structured_log_record_count: usize,
    structured_log_summary_hash: String,
    structured_log_evidence: EvidenceFile,
    trace_event_count: usize,
    trace_summary_hash: String,
    trace_evidence: EvidenceFile,
    artifact_count: usize,
    projection_state_hash: String,
    terminal_transcript_hash: String,
    assertions: Vec<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TypedEvidence<'a, T> {
    schema_version: u64,
    scenario_id: &'a str,
    artifact_kind: &'a str,
    record_count: usize,
    state_hash: &'a str,
    payload: &'a T,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EvidenceFile {
    path: String,
    sha256: String,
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
