#![forbid(unsafe_code)]

use std::sync::Arc;

use arcwise_contracts::{
    ClientInstanceId, CommandEnvelope, CommandId, EventScope, IdempotencyKey, LineageNodeKind,
    LineageSelector, RequestId, RunStatus, SessionId, SubmitTextCommand, ThreadId,
};
use arcwise_providers::ModelProvider;
use arcwise_runtime::{Engine, KeyStore};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use thiserror::Error;

pub trait RuntimeClient {
    fn submit_text(&self, text: &str) -> Result<SubmissionView, TuiClientError>;
}

pub struct InProcessRuntimeClient<P: ModelProvider, K: KeyStore> {
    engine: Arc<Engine<P, K>>,
    session_id: SessionId,
    thread_id: ThreadId,
    client_instance_id: ClientInstanceId,
}

impl<P: ModelProvider, K: KeyStore> InProcessRuntimeClient<P, K> {
    #[must_use]
    pub fn new(engine: Arc<Engine<P, K>>, session_id: SessionId, thread_id: ThreadId) -> Self {
        Self {
            engine,
            session_id,
            thread_id,
            client_instance_id: ClientInstanceId::generate(),
        }
    }
}

impl<P: ModelProvider, K: KeyStore> RuntimeClient for InProcessRuntimeClient<P, K> {
    fn submit_text(&self, text: &str) -> Result<SubmissionView, TuiClientError> {
        let command = CommandEnvelope {
            request_id: RequestId::generate(),
            command_id: CommandId::generate(),
            idempotency_key: IdempotencyKey::generate(),
            client_instance_id: self.client_instance_id.clone(),
            scope: EventScope::Thread(self.thread_id.clone()),
            expected_scope_sequence: None,
            session_control_lease: None,
            payload: SubmitTextCommand {
                session_id: self.session_id.clone(),
                text: text.to_owned(),
            },
        };
        let outcome = self
            .engine
            .submit_text(&command)
            .map_err(|error| TuiClientError::Runtime(error.to_string()))?;
        let answer_length = outcome
            .published_text
            .as_ref()
            .map_or(0_u64, |answer| answer.chars().count() as u64);
        let artifact = outcome.artifact_ref.as_ref().map(|_| ArtifactSummary {
            marker: "[D1]".to_owned(),
            status: "published".to_owned(),
        });
        let tool_results = outcome
            .tool_results
            .into_iter()
            .map(|result| ToolResultSummary {
                name: result.tool_name,
                status: "completed".to_owned(),
                preview: result.content,
            })
            .collect();
        let source_blocks = outcome
            .origin_blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| SourceBlockSummary {
                marker: format!("[S{}]", index + 1),
                block_id: block.node_id.to_string(),
                range: selector_range(&block.output_selector, answer_length),
                label: lineage_label(&block.kind).to_owned(),
            })
            .collect();
        Ok(SubmissionView {
            run_id: outcome.run_id.to_string(),
            status: display_status(outcome.termination.terminal_status),
            answer: outcome.published_text,
            error_summary: outcome.error.map(|error| error.safe_summary),
            artifact,
            tool_results,
            source_blocks,
        })
    }
}

const fn display_status(status: RunStatus) -> RunDisplayStatus {
    match status {
        RunStatus::Queued | RunStatus::Resolving | RunStatus::Running => RunDisplayStatus::Running,
        RunStatus::WaitingForModel | RunStatus::CompilingProvenance | RunStatus::Validating => {
            RunDisplayStatus::WaitingForModel
        }
        RunStatus::WaitingForTool => RunDisplayStatus::WaitingForTool,
        RunStatus::Cancelling => RunDisplayStatus::Cancelling,
        RunStatus::Completed => RunDisplayStatus::Completed,
        RunStatus::Failed | RunStatus::BudgetExhausted | RunStatus::DeadlineExhausted => {
            RunDisplayStatus::Failed
        }
        RunStatus::Cancelled => RunDisplayStatus::Cancelled,
        RunStatus::Aborted => RunDisplayStatus::Aborted,
    }
}

fn selector_range(selector: &LineageSelector, content_length: u64) -> String {
    match selector {
        LineageSelector::Text(range) => {
            format!("{}-{}", range.start_code_point, range.end_code_point)
        }
        LineageSelector::Whole
        | LineageSelector::Structured(_)
        | LineageSelector::Media(_)
        | LineageSelector::Temporal(_) => format!("0-{content_length}"),
    }
}

const fn lineage_label(kind: &LineageNodeKind) -> &'static str {
    match kind {
        LineageNodeKind::CapturedSource | LineageNodeKind::InputContribution => "User input",
        LineageNodeKind::ToolObservation => "Tool result",
        LineageNodeKind::ModelGeneration => "Model generation",
        LineageNodeKind::MessageRevision => "Message revision",
        LineageNodeKind::TranscriptRevision => "Transcript revision",
        LineageNodeKind::ComputationResult => "Computation result",
        LineageNodeKind::ContextRevision => "Thread context",
        LineageNodeKind::IntermediateArtifact => "Intermediate artifact",
        LineageNodeKind::DeliverableArtifact => "Deliverable",
        LineageNodeKind::HumanEdit => "Human edit",
        LineageNodeKind::ResolvedResource => "Resolved source",
        LineageNodeKind::RuntimeFact => "Runtime fact",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunDisplayStatus {
    Running,
    WaitingForModel,
    WaitingForTool,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    Aborted,
}

impl RunDisplayStatus {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::WaitingForModel => "waiting for model",
            Self::WaitingForTool => "waiting for tool",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Aborted => "aborted",
        }
    }

    #[must_use]
    pub const fn color(self) -> Color {
        match self {
            Self::Completed => Color::Green,
            Self::Failed | Self::Aborted => Color::Red,
            Self::Cancelled | Self::Cancelling => Color::Yellow,
            Self::Running | Self::WaitingForModel | Self::WaitingForTool => Color::Blue,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactSummary {
    pub marker: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResultSummary {
    pub name: String,
    pub status: String,
    pub preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceBlockSummary {
    pub marker: String,
    pub block_id: String,
    pub range: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmissionView {
    pub run_id: String,
    pub status: RunDisplayStatus,
    pub answer: Option<String>,
    pub error_summary: Option<String>,
    pub artifact: Option<ArtifactSummary>,
    pub tool_results: Vec<ToolResultSummary>,
    pub source_blocks: Vec<SourceBlockSummary>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TuiClientError {
    #[error("runtime request failed: {0}")]
    Runtime(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConversationTurn {
    user_text: String,
    submission: SubmissionView,
}

pub struct TuiApp<C: RuntimeClient> {
    client: C,
    workspace_name: String,
    session_name: String,
    composer: String,
    turns: Vec<ConversationTurn>,
    command_search: Option<String>,
    should_quit: bool,
}

impl<C: RuntimeClient> TuiApp<C> {
    #[must_use]
    pub fn new(
        client: C,
        workspace_name: impl Into<String>,
        session_name: impl Into<String>,
    ) -> Self {
        Self {
            client,
            workspace_name: workspace_name.into(),
            session_name: session_name.into(),
            composer: String::new(),
            turns: Vec::new(),
            command_search: None,
            should_quit: false,
        }
    }

    #[must_use]
    pub const fn client(&self) -> &C {
        &self.client
    }

    #[must_use]
    pub const fn should_quit(&self) -> bool {
        self.should_quit
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if let Some(search) = &mut self.command_search {
            match key.code {
                KeyCode::Esc => self.command_search = None,
                KeyCode::Backspace => {
                    search.pop();
                }
                KeyCode::Char(character)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    search.push(character);
                }
                KeyCode::Enter | KeyCode::Tab | KeyCode::BackTab | KeyCode::Delete => {}
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Insert
                | KeyCode::F(_)
                | KeyCode::Null
                | KeyCode::CapsLock
                | KeyCode::ScrollLock
                | KeyCode::NumLock
                | KeyCode::PrintScreen
                | KeyCode::Pause
                | KeyCode::Menu
                | KeyCode::KeypadBegin
                | KeyCode::Media(_)
                | KeyCode::Modifier(_) => {}
                KeyCode::Char(_) => {}
            }
            return;
        }

        if key.code == KeyCode::Char('p') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.command_search = Some(String::new());
            return;
        }
        if key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        match key.code {
            KeyCode::Char(character)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.composer.push(character);
            }
            KeyCode::Backspace => {
                self.composer.pop();
            }
            KeyCode::Enter if !self.composer.is_empty() => self.submit_composer(),
            _ => {}
        }
    }

    pub fn render(&self, frame: &mut Frame<'_>) {
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(8),
                Constraint::Length(3),
            ])
            .split(frame.area());
        let status = self
            .turns
            .last()
            .map_or("current", |turn| turn.submission.status.label());
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Arcwise", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw("  "),
                Span::styled(status, Style::default().fg(Color::Green)),
            ])),
            outer[0],
        );

        if frame.area().width >= 96 {
            let columns = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(22),
                    Constraint::Min(36),
                    Constraint::Length(32),
                ])
                .split(outer[1]);
            self.render_navigation(frame, columns[0]);
            self.render_conversation(frame, columns[1]);
            self.render_details(frame, columns[2]);
        } else {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Min(6),
                    Constraint::Length(7),
                ])
                .split(outer[1]);
            self.render_navigation(frame, rows[0]);
            self.render_conversation(frame, rows[1]);
            self.render_details(frame, rows[2]);
        }
        frame.render_widget(
            Paragraph::new(self.composer.as_str())
                .block(Block::default().title("Composer").borders(Borders::ALL))
                .wrap(Wrap { trim: false }),
            outer[2],
        );

        if let Some(search) = &self.command_search {
            self.render_command_search(frame, search);
        }
    }

    fn submit_composer(&mut self) {
        let user_text = std::mem::take(&mut self.composer);
        let submission = match self.client.submit_text(&user_text) {
            Ok(submission) => submission,
            Err(error) => SubmissionView {
                run_id: "uncommitted".to_owned(),
                status: RunDisplayStatus::Failed,
                answer: None,
                error_summary: Some(error.to_string()),
                artifact: None,
                tool_results: Vec::new(),
                source_blocks: Vec::new(),
            },
        };
        self.turns.push(ConversationTurn {
            user_text,
            submission,
        });
    }

    fn render_navigation(&self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    self.workspace_name.as_str(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(self.session_name.as_str()),
            ])
            .block(Block::default().title("Workspace").borders(Borders::RIGHT)),
            area,
        );
    }

    fn render_conversation(&self, frame: &mut Frame<'_>, area: Rect) {
        let mut lines = Vec::new();
        for turn in &self.turns {
            lines.push(Line::from(vec![
                Span::styled("You  ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(turn.user_text.as_str()),
            ]));
            lines.push(Line::from(Span::styled(
                turn.submission.status.label(),
                Style::default().fg(turn.submission.status.color()),
            )));
            if let Some(answer) = &turn.submission.answer {
                lines.push(Line::from(vec![
                    Span::styled("Arcwise  ", Style::default().add_modifier(Modifier::BOLD)),
                    Span::raw(answer.as_str()),
                ]));
            }
            lines.push(Line::default());
        }
        frame.render_widget(
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .title("Conversation")
                        .borders(Borders::RIGHT),
                )
                .wrap(Wrap { trim: false }),
            area,
        );
    }

    fn render_details(&self, frame: &mut Frame<'_>, area: Rect) {
        let mut lines = Vec::new();
        if let Some(turn) = self.turns.last() {
            lines.push(Line::from(format!("Run  {}", turn.submission.run_id)));
            if let Some(error) = &turn.submission.error_summary {
                lines.push(Line::from(Span::styled(
                    error.as_str(),
                    Style::default().fg(Color::Red),
                )));
            }
            if let Some(artifact) = &turn.submission.artifact {
                lines.push(Line::from(format!(
                    "{} {}",
                    artifact.marker, artifact.status
                )));
            }
            for tool in &turn.submission.tool_results {
                lines.push(Line::from(format!("{}  {}", tool.name, tool.status)));
                lines.push(Line::from(tool.preview.as_str()));
            }
            for source in &turn.submission.source_blocks {
                lines.push(Line::from(format!(
                    "{} {}:{} {}",
                    source.marker, source.block_id, source.range, source.label
                )));
            }
        }
        frame.render_widget(
            Paragraph::new(lines)
                .block(Block::default().title("Details").borders(Borders::LEFT))
                .wrap(Wrap { trim: false }),
            area,
        );
    }

    fn render_command_search(&self, frame: &mut Frame<'_>, search: &str) {
        const COMMANDS: [&str; 6] = [
            "/artifacts",
            "/diagnostics",
            "/experts",
            "/sessions",
            "/sources",
            "/trace",
        ];
        let normalized = search.to_ascii_lowercase();
        let mut lines = vec![Line::from(format!("> {search}"))];
        lines.extend(
            COMMANDS
                .iter()
                .filter(|command| command.contains(&normalized))
                .map(|command| Line::from(*command)),
        );
        let area = centered_rect(62, 50, frame.area());
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(lines).block(
                Block::default()
                    .title("Command Search")
                    .borders(Borders::ALL),
            ),
            area,
        );
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}
