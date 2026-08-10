use std::{collections::VecDeque, sync::Mutex};

use arcwise_contracts::{
    InteractionId, PermissionAccess, PermissionRisk, PermissionScopeKind, PermissionTarget,
    Sha256Digest, ToolEffectClass,
};
use arcwise_tui::{
    ArtifactSummary, PermissionAction, PermissionRequestItemSummary, PermissionRequestSummary,
    RunDisplayStatus, RuntimeClient, SourceBlockSummary, SubmissionView, ToolResultSummary, TuiApp,
    TuiClientError,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

#[test]
fn tui_submits_unicode_and_renders_runtime_projection_with_provenance() {
    let client = FakeClient::new(vec![Ok(SubmissionView {
        run_id: "run-tui-1".to_owned(),
        status: RunDisplayStatus::Completed,
        answer: Some("有证据的答案".to_owned()),
        error_summary: None,
        artifact: Some(ArtifactSummary {
            marker: "[D1]".to_owned(),
            status: "published".to_owned(),
        }),
        tool_results: vec![ToolResultSummary {
            name: "lookup".to_owned(),
            status: "completed".to_owned(),
            preview: "{\"result\":\"source material\"}".to_owned(),
        }],
        source_blocks: vec![SourceBlockSummary {
            marker: "[S1]".to_owned(),
            block_id: "block-answer-1".to_owned(),
            range: "0-7".to_owned(),
            label: "Tool result".to_owned(),
        }],
        permission_request: None,
    })]);
    let mut app = TuiApp::new(client, "Local Workspace", "Current Session").into_valid();
    for character in "问题🙂".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let rendered = render(&mut app, 100, 30);
    let compact_rendered = compact(&rendered);

    assert!(rendered.contains("Arcwise"));
    assert!(rendered.contains("Local Workspace"));
    assert!(rendered.contains("Current Session"));
    assert!(compact_rendered.contains("问题🙂"));
    assert!(compact_rendered.contains("有证据的答案"));
    assert!(rendered.contains("completed"));
    assert!(rendered.contains("lookup"));
    assert!(rendered.contains("[D1] published"));
    assert!(rendered.contains("[S1]"));
    assert!(rendered.contains("block-answer-1:0-7"));
    assert!(rendered.contains("Tool"));
    assert!(rendered.contains("result"));
    assert_eq!(app.client().requests(), vec!["问题🙂"]);

    app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    for character in "source".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
    }
    let command_search = render(&mut app, 100, 30);
    assert!(command_search.contains("Command Search"));
    assert!(command_search.contains("/sources"));
}

#[test]
fn tui_renders_domain_failure_without_turning_it_into_empty_success() {
    let client = FakeClient::new(vec![Ok(SubmissionView {
        run_id: "run-tui-failed".to_owned(),
        status: RunDisplayStatus::Failed,
        answer: None,
        error_summary: Some("tool timed out after dispatch".to_owned()),
        artifact: None,
        tool_results: Vec::new(),
        source_blocks: Vec::new(),
        permission_request: None,
    })]);
    let mut app = TuiApp::new(client, "Local Workspace", "Failure Session").into_valid();
    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let rendered = render(&mut app, 80, 22);

    assert!(rendered.contains("failed"));
    assert!(rendered.contains("tool timed out after dispatch"));
    assert!(!rendered.contains("[D1] published"));
}

#[test]
fn tui_renders_permission_request_blocks_composer_and_allows_it() {
    let request = permission_request();
    let client = FakeClient::with_interactions(
        vec![Ok(waiting_submission(request.clone()))],
        vec![Ok(SubmissionView {
            run_id: "run-tui-permission".to_owned(),
            status: RunDisplayStatus::Completed,
            answer: Some("已保存".to_owned()),
            error_summary: None,
            artifact: None,
            tool_results: Vec::new(),
            source_blocks: Vec::new(),
            permission_request: None,
        })],
    );
    let mut app = TuiApp::new(client, "Local Workspace", "Permission Session").into_valid();
    type_and_submit(&mut app, "保存笔记");

    let waiting = render(&mut app, 100, 30);
    let compact_waiting = compact(&waiting);
    assert!(waiting.contains("waiting for approval"));
    assert!(waiting.contains("write_note"));
    assert!(waiting.contains("local mutation"));
    assert!(compact_waiting.contains("Tool/invoke/write_note"));
    assert!(waiting.contains("Thread context / write /"));
    assert!(waiting.contains("notes.current"));
    assert!(waiting.contains("save_note / standard"));
    assert!(waiting.contains("0123456789abcdef"));
    assert!(waiting.contains("[A] Allow"));
    assert!(waiting.contains("[D] Deny"));
    assert!(waiting.contains("[C] Cancel"));

    type_and_submit(&mut app, "不能发送");
    assert_eq!(app.client().requests(), vec!["保存笔记"]);
    app.handle_paste("也不能粘贴");
    let still_waiting = render(&mut app, 100, 30);
    assert!(!still_waiting.contains("不能发送"));
    assert!(!still_waiting.contains("也不能粘贴"));

    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    let completed = render(&mut app, 100, 30);
    let compact_completed = compact(&completed);
    assert!(completed.contains("completed"));
    assert!(compact_completed.contains("已保存"));
    assert!(!completed.contains("[A] Allow"));
    assert_eq!(
        app.client().interaction_responses(),
        vec![(request, PermissionAction::Allow)]
    );
}

#[test]
fn tui_lists_every_item_in_a_batch_permission_request() {
    let mut request = permission_request();
    request.items.push(PermissionRequestItemSummary {
        tool_name: "write_index".to_owned(),
        effect_class: ToolEffectClass::LocalMutation,
        argument_hash: Sha256Digest::parse("fedcba9876543210".repeat(4)).into_valid(),
        targets: vec![PermissionTarget {
            kind: PermissionScopeKind::File,
            access: PermissionAccess::Write,
            value: "index.json".to_owned(),
            purpose: "update_index".to_owned(),
            risk: PermissionRisk::HighImpact,
        }],
    });
    let client = FakeClient::with_pending(Ok(Some(waiting_submission(request))));
    let mut app = TuiApp::new(client, "Local Workspace", "Batch Permission").into_valid();

    let rendered = render(&mut app, 100, 30);
    let compact_rendered = compact(&rendered);

    assert!(rendered.contains("1. Tool  write_note"));
    assert!(rendered.contains("2. Tool  write_index"));
    assert!(rendered.contains("0123456789abcdef"));
    assert!(rendered.contains("fedcba9876543210"));
    assert!(compact_rendered.contains("File/write/index.json"));
    assert!(compact_rendered.contains("update_index/highimpact"));
}

#[test]
fn tui_routes_deny_and_cancel_permission_actions() {
    for (key, action, status) in [
        ('d', PermissionAction::Deny, RunDisplayStatus::Failed),
        ('c', PermissionAction::Cancel, RunDisplayStatus::Cancelled),
    ] {
        let request = permission_request();
        let client = FakeClient::with_interactions(
            vec![Ok(waiting_submission(request.clone()))],
            vec![Ok(SubmissionView {
                run_id: "run-tui-permission".to_owned(),
                status,
                answer: None,
                error_summary: None,
                artifact: None,
                tool_results: Vec::new(),
                source_blocks: Vec::new(),
                permission_request: None,
            })],
        );
        let mut app = TuiApp::new(client, "Local Workspace", "Permission Session").into_valid();
        type_and_submit(&mut app, "保存笔记");
        app.handle_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));

        assert_eq!(
            app.client().interaction_responses(),
            vec![(request, action)]
        );
    }
}

#[test]
fn tui_keeps_permission_request_when_response_fails() {
    let request = permission_request();
    let client = FakeClient::with_interactions(
        vec![Ok(waiting_submission(request.clone()))],
        vec![Err(TuiClientError::Runtime(
            "permission response was not committed".to_owned(),
        ))],
    );
    let mut app = TuiApp::new(client, "Local Workspace", "Permission Session").into_valid();
    type_and_submit(&mut app, "保存笔记");
    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));

    let rendered = render(&mut app, 100, 30);
    assert!(rendered.contains("waiting for approval"));
    assert!(rendered.contains("runtime request failed: permission"));
    assert!(rendered.contains("response was not committed"));
    assert!(rendered.contains("[A] Allow"));
    assert_eq!(
        app.client().interaction_responses(),
        vec![(request, PermissionAction::Allow)]
    );
}

#[test]
fn tui_restores_committed_permission_request_on_startup() {
    let request = permission_request();
    let client = FakeClient::with_pending(Ok(Some(waiting_submission(request))));
    let mut app = TuiApp::new(client, "Local Workspace", "Restored Session").into_valid();

    let rendered = render(&mut app, 100, 30);
    assert!(rendered.contains("waiting for approval"));
    assert!(rendered.contains("write_note"));
    assert!(rendered.contains("[A] Allow"));
    assert!(!rendered.contains("You"));
}

#[derive(Debug)]
struct FakeClient {
    responses: Mutex<VecDeque<Result<SubmissionView, TuiClientError>>>,
    interaction_results: Mutex<VecDeque<Result<SubmissionView, TuiClientError>>>,
    interaction_responses: Mutex<Vec<(PermissionRequestSummary, PermissionAction)>>,
    pending: Mutex<Result<Option<SubmissionView>, TuiClientError>>,
    requests: Mutex<Vec<String>>,
}

impl FakeClient {
    fn new(responses: Vec<Result<SubmissionView, TuiClientError>>) -> Self {
        Self::with_interactions(responses, Vec::new())
    }

    fn with_interactions(
        responses: Vec<Result<SubmissionView, TuiClientError>>,
        interaction_results: Vec<Result<SubmissionView, TuiClientError>>,
    ) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            interaction_results: Mutex::new(interaction_results.into()),
            interaction_responses: Mutex::new(Vec::new()),
            pending: Mutex::new(Ok(None)),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn with_pending(pending: Result<Option<SubmissionView>, TuiClientError>) -> Self {
        Self {
            responses: Mutex::new(VecDeque::new()),
            interaction_results: Mutex::new(VecDeque::new()),
            interaction_responses: Mutex::new(Vec::new()),
            pending: Mutex::new(pending),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<String> {
        match self.requests.lock() {
            Ok(requests) => requests.clone(),
            Err(_) => {
                eprintln!("fake client request state is corrupt");
                std::process::abort();
            }
        }
    }

    fn interaction_responses(&self) -> Vec<(PermissionRequestSummary, PermissionAction)> {
        match self.interaction_responses.lock() {
            Ok(responses) => responses.clone(),
            Err(_) => {
                eprintln!("fake client interaction response state is corrupt");
                std::process::abort();
            }
        }
    }
}

impl RuntimeClient for FakeClient {
    fn pending_permission(&self) -> Result<Option<SubmissionView>, TuiClientError> {
        self.pending
            .lock()
            .map_err(|_| TuiClientError::Runtime("fake pending state is corrupt".to_owned()))?
            .clone()
    }

    fn submit_text(&self, text: &str) -> Result<SubmissionView, TuiClientError> {
        let mut requests = self
            .requests
            .lock()
            .map_err(|_| TuiClientError::Runtime("fake request state is corrupt".to_owned()))?;
        requests.push(text.to_owned());
        drop(requests);
        let mut responses = self
            .responses
            .lock()
            .map_err(|_| TuiClientError::Runtime("fake response state is corrupt".to_owned()))?;
        responses.pop_front().unwrap_or_else(|| {
            Err(TuiClientError::Runtime(
                "fake response script is exhausted".to_owned(),
            ))
        })
    }

    fn respond_permission(
        &self,
        request: &PermissionRequestSummary,
        action: PermissionAction,
    ) -> Result<SubmissionView, TuiClientError> {
        self.interaction_responses
            .lock()
            .map_err(|_| {
                TuiClientError::Runtime("fake interaction response state is corrupt".to_owned())
            })?
            .push((request.clone(), action));
        self.interaction_results
            .lock()
            .map_err(|_| {
                TuiClientError::Runtime("fake interaction result state is corrupt".to_owned())
            })?
            .pop_front()
            .unwrap_or_else(|| {
                Err(TuiClientError::Runtime(
                    "fake interaction response script is exhausted".to_owned(),
                ))
            })
    }
}

fn permission_request() -> PermissionRequestSummary {
    PermissionRequestSummary {
        interaction_id: InteractionId::parse("interaction-tui-permission").into_valid(),
        request_hash: Sha256Digest::parse("a".repeat(64)).into_valid(),
        items: vec![PermissionRequestItemSummary {
            tool_name: "write_note".to_owned(),
            effect_class: ToolEffectClass::LocalMutation,
            argument_hash: Sha256Digest::parse("0123456789abcdef".repeat(4)).into_valid(),
            targets: vec![
                PermissionTarget {
                    kind: PermissionScopeKind::Tool,
                    access: PermissionAccess::Invoke,
                    value: "write_note".to_owned(),
                    purpose: "invoke_tool".to_owned(),
                    risk: PermissionRisk::Standard,
                },
                PermissionTarget {
                    kind: PermissionScopeKind::ThreadContext,
                    access: PermissionAccess::Write,
                    value: "notes.current".to_owned(),
                    purpose: "save_note".to_owned(),
                    risk: PermissionRisk::Standard,
                },
            ],
        }],
    }
}

fn waiting_submission(request: PermissionRequestSummary) -> SubmissionView {
    SubmissionView {
        run_id: "run-tui-permission".to_owned(),
        status: RunDisplayStatus::WaitingForApproval,
        answer: None,
        error_summary: None,
        artifact: None,
        tool_results: Vec::new(),
        source_blocks: Vec::new(),
        permission_request: Some(request),
    }
}

fn type_and_submit<C: RuntimeClient>(app: &mut TuiApp<C>, text: &str) {
    for character in text.chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

fn compact(rendered: &str) -> String {
    rendered
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect()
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
