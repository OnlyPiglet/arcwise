use std::{collections::VecDeque, sync::Mutex};

use arcwise_tui::{
    ArtifactSummary, RunDisplayStatus, RuntimeClient, SourceBlockSummary, SubmissionView,
    ToolResultSummary, TuiApp, TuiClientError,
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
    })]);
    let mut app = TuiApp::new(client, "Local Workspace", "Current Session");
    for character in "问题🙂".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let rendered = render(&mut app, 100, 30);
    let compact_rendered: String = rendered
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();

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
    })]);
    let mut app = TuiApp::new(client, "Local Workspace", "Failure Session");
    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let rendered = render(&mut app, 80, 22);

    assert!(rendered.contains("failed"));
    assert!(rendered.contains("tool timed out after dispatch"));
    assert!(!rendered.contains("[D1] published"));
}

#[derive(Debug)]
struct FakeClient {
    responses: Mutex<VecDeque<Result<SubmissionView, TuiClientError>>>,
    requests: Mutex<Vec<String>>,
}

impl FakeClient {
    fn new(responses: Vec<Result<SubmissionView, TuiClientError>>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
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
}

impl RuntimeClient for FakeClient {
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
