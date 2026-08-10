#![forbid(unsafe_code)]

use std::{
    io::{self, IsTerminal, Write},
    sync::Arc,
};

use arcwise_contracts::{
    ActorRef, ClientInstanceId, CommandEnvelope, CommandId, EventScope, IdempotencyKey,
    InteractionId, InteractionResponse, InteractionView, LineageNodeKind, LineageSelector,
    PermissionAccess, PermissionRisk, PermissionScopeKind, PermissionTarget, RequestId,
    RespondInteractionCommand, RunId, RunStatus, SessionId, Sha256Digest, SubmitTextCommand,
    ThreadId, ToolEffectClass,
};
use arcwise_providers::ModelProvider;
use arcwise_runtime::{Engine, EngineError, KeyStore, RunOutcome};
use crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use thiserror::Error;

pub trait RuntimeClient {
    fn pending_permission(&self) -> Result<Option<SubmissionView>, TuiClientError>;

    fn submit_text(&self, text: &str) -> Result<SubmissionView, TuiClientError>;

    fn respond_permission(
        &self,
        request: &PermissionRequestSummary,
        action: PermissionAction,
    ) -> Result<SubmissionView, TuiClientError>;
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

    fn load_pending_permission(
        &self,
        expected: Option<(&RunId, &InteractionId)>,
    ) -> Result<Option<SubmissionView>, TuiClientError> {
        let mut matches = self
            .engine
            .pending_interactions()
            .map_err(runtime_error)?
            .into_iter()
            .filter(|view| {
                view.interaction.thread_id == self.thread_id
                    && expected.is_none_or(|(run_id, interaction_id)| {
                        &view.interaction.run_id == run_id
                            && &view.interaction.interaction_id == interaction_id
                    })
            });
        let pending = matches.next();
        if matches.next().is_some() {
            return Err(TuiClientError::Runtime(format!(
                "thread {} has more than one pending permission request",
                self.thread_id
            )));
        }
        Ok(pending.map(permission_submission))
    }
}

impl<P: ModelProvider, K: KeyStore> RuntimeClient for InProcessRuntimeClient<P, K> {
    fn pending_permission(&self) -> Result<Option<SubmissionView>, TuiClientError> {
        self.load_pending_permission(None)
    }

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
        match self.engine.submit_text(&command) {
            Ok(outcome) => Ok(submission_view(outcome)),
            Err(EngineError::InteractionPending {
                run_id,
                interaction_id,
            }) => self
                .load_pending_permission(Some((&run_id, &interaction_id)))?
                .ok_or_else(|| {
                    TuiClientError::Runtime(format!(
                        "runtime reported pending interaction {interaction_id} for run {run_id}, but its committed request is unavailable"
                    ))
                }),
            Err(error) => Err(runtime_error(error)),
        }
    }

    fn respond_permission(
        &self,
        request: &PermissionRequestSummary,
        action: PermissionAction,
    ) -> Result<SubmissionView, TuiClientError> {
        let command = CommandEnvelope {
            request_id: RequestId::generate(),
            command_id: CommandId::generate(),
            idempotency_key: IdempotencyKey::generate(),
            client_instance_id: self.client_instance_id.clone(),
            scope: EventScope::Thread(self.thread_id.clone()),
            expected_scope_sequence: None,
            session_control_lease: None,
            payload: RespondInteractionCommand {
                session_id: self.session_id.clone(),
                interaction_id: request.interaction_id.clone(),
                request_hash: request.request_hash.clone(),
                response: action.into(),
                responder: ActorRef::User {
                    subject_id: "local-user".to_owned(),
                },
            },
        };
        self.engine
            .respond_interaction(&command)
            .map(submission_view)
            .map_err(runtime_error)
    }
}

fn permission_submission(view: InteractionView) -> SubmissionView {
    let interaction = view.interaction;
    SubmissionView {
        run_id: interaction.run_id.to_string(),
        status: RunDisplayStatus::WaitingForApproval,
        answer: None,
        error_summary: None,
        artifact: None,
        tool_results: Vec::new(),
        source_blocks: Vec::new(),
        permission_request: Some(PermissionRequestSummary {
            interaction_id: interaction.interaction_id,
            request_hash: interaction.request_hash,
            items: interaction
                .permission_scopes
                .into_iter()
                .map(|scope| PermissionRequestItemSummary {
                    tool_name: scope.tool_name,
                    effect_class: scope.effect_class,
                    argument_hash: scope.argument_hash,
                    targets: scope.targets,
                })
                .collect(),
        }),
    }
}

fn runtime_error(error: EngineError) -> TuiClientError {
    TuiClientError::Runtime(error.to_string())
}

fn submission_view(outcome: RunOutcome) -> SubmissionView {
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
    SubmissionView {
        run_id: outcome.run_id.to_string(),
        status: display_status(outcome.termination.terminal_status),
        answer: outcome.published_text,
        error_summary: outcome.error.map(|error| error.safe_summary),
        artifact,
        tool_results,
        source_blocks,
        permission_request: None,
    }
}

const fn effect_class_label(effect_class: ToolEffectClass) -> &'static str {
    match effect_class {
        ToolEffectClass::ReadOnly => "read only",
        ToolEffectClass::LocalMutation => "local mutation",
        ToolEffectClass::IdempotentExternalMutation => "repeat-safe external mutation",
        ToolEffectClass::NonIdempotentExternalMutation => "non-repeatable external mutation",
    }
}

const fn permission_scope_label(kind: PermissionScopeKind) -> &'static str {
    match kind {
        PermissionScopeKind::Tool => "Tool",
        PermissionScopeKind::File => "File",
        PermissionScopeKind::Network => "Network",
        PermissionScopeKind::ThreadContext => "Thread context",
        PermissionScopeKind::Sandbox => "Sandbox",
    }
}

const fn permission_access_label(access: PermissionAccess) -> &'static str {
    match access {
        PermissionAccess::Invoke => "invoke",
        PermissionAccess::Read => "read",
        PermissionAccess::Write => "write",
        PermissionAccess::Connect => "connect",
        PermissionAccess::Execute => "execute",
    }
}

const fn permission_risk_label(risk: PermissionRisk) -> &'static str {
    match risk {
        PermissionRisk::Standard => "standard",
        PermissionRisk::HighImpact => "high impact",
    }
}

const fn display_status(status: RunStatus) -> RunDisplayStatus {
    match status {
        RunStatus::Queued | RunStatus::Resolving | RunStatus::Running => RunDisplayStatus::Running,
        RunStatus::WaitingForModel | RunStatus::CompilingProvenance | RunStatus::Validating => {
            RunDisplayStatus::WaitingForModel
        }
        RunStatus::WaitingForTool => RunDisplayStatus::WaitingForTool,
        RunStatus::WaitingForUserApproval => RunDisplayStatus::WaitingForApproval,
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
    WaitingForApproval,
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
            Self::WaitingForApproval => "waiting for approval",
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
            Self::WaitingForApproval => Color::Yellow,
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
pub struct PermissionRequestSummary {
    pub interaction_id: InteractionId,
    pub request_hash: Sha256Digest,
    pub items: Vec<PermissionRequestItemSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionRequestItemSummary {
    pub tool_name: String,
    pub effect_class: ToolEffectClass,
    pub argument_hash: Sha256Digest,
    pub targets: Vec<PermissionTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionAction {
    Allow,
    Deny,
    Cancel,
}

impl From<PermissionAction> for InteractionResponse {
    fn from(action: PermissionAction) -> Self {
        match action {
            PermissionAction::Allow => Self::Allow,
            PermissionAction::Deny => Self::Deny,
            PermissionAction::Cancel => Self::Cancel,
        }
    }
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
    pub permission_request: Option<PermissionRequestSummary>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TuiClientError {
    #[error("runtime request failed: {0}")]
    Runtime(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConversationTurn {
    user_text: Option<String>,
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
    pub fn new(
        client: C,
        workspace_name: impl Into<String>,
        session_name: impl Into<String>,
    ) -> Result<Self, TuiClientError> {
        let restored = client.pending_permission()?;
        let turns = restored
            .map(|submission| ConversationTurn {
                user_text: None,
                submission,
            })
            .into_iter()
            .collect();
        Ok(Self {
            client,
            workspace_name: workspace_name.into(),
            session_name: session_name.into(),
            composer: String::new(),
            turns,
            command_search: None,
            should_quit: false,
        })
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
        if self.pending_permission().is_some() {
            match key.code {
                KeyCode::Char('a' | 'A') if key.modifiers.is_empty() => {
                    self.respond_permission(PermissionAction::Allow);
                }
                KeyCode::Char('d' | 'D') if key.modifiers.is_empty() => {
                    self.respond_permission(PermissionAction::Deny);
                }
                KeyCode::Char('c' | 'C') if key.modifiers.is_empty() => {
                    self.respond_permission(PermissionAction::Cancel);
                }
                _ => {}
            }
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

    pub fn handle_paste(&mut self, text: &str) {
        if let Some(search) = &mut self.command_search {
            search.push_str(text);
        } else if self.pending_permission().is_none() {
            self.composer.push_str(text);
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
                    Constraint::Length(20),
                    Constraint::Min(36),
                    Constraint::Length(40),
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
        let composer_title = if self.pending_permission().is_some() {
            "Composer locked while approval is pending"
        } else {
            "Composer"
        };
        frame.render_widget(
            Paragraph::new(self.composer.as_str())
                .block(Block::default().title(composer_title).borders(Borders::ALL))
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
                permission_request: None,
            },
        };
        self.turns.push(ConversationTurn {
            user_text: Some(user_text),
            submission,
        });
    }

    fn pending_permission(&self) -> Option<&PermissionRequestSummary> {
        self.turns
            .last()
            .and_then(|turn| turn.submission.permission_request.as_ref())
    }

    fn respond_permission(&mut self, action: PermissionAction) {
        let Some(request) = self.pending_permission().cloned() else {
            return;
        };
        match self.client.respond_permission(&request, action) {
            Ok(submission) => {
                if let Some(turn) = self.turns.last_mut() {
                    turn.submission = submission;
                }
            }
            Err(error) => {
                if let Some(turn) = self.turns.last_mut() {
                    turn.submission.error_summary = Some(error.to_string());
                }
            }
        }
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
            if let Some(user_text) = &turn.user_text {
                lines.push(Line::from(vec![
                    Span::styled("You  ", Style::default().add_modifier(Modifier::BOLD)),
                    Span::raw(user_text.as_str()),
                ]));
            }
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
            if let Some(request) = &turn.submission.permission_request {
                lines.push(Line::default());
                lines.push(Line::from(Span::styled(
                    "Approval required",
                    Style::default().fg(Color::Yellow),
                )));
                for (index, item) in request.items.iter().enumerate() {
                    lines.push(Line::from(format!(
                        "{}. Tool  {}",
                        index + 1,
                        item.tool_name
                    )));
                    lines.push(Line::from(format!(
                        "   Effect  {}",
                        effect_class_label(item.effect_class)
                    )));
                    lines.push(Line::from(format!(
                        "   Arguments hash  {}",
                        item.argument_hash
                    )));
                    for target in &item.targets {
                        lines.push(Line::from(format!(
                            "   {} / {} / {}",
                            permission_scope_label(target.kind),
                            permission_access_label(target.access),
                            target.value
                        )));
                        lines.push(Line::from(format!(
                            "      {} / {}",
                            target.purpose,
                            permission_risk_label(target.risk)
                        )));
                    }
                }
                lines.push(Line::default());
                lines.push(Line::from("[A] Allow  [D] Deny  [C] Cancel"));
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

pub fn run_fullscreen<C: RuntimeClient>(app: &mut TuiApp<C>) -> Result<(), TuiTerminalError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(TuiTerminalError::InteractiveTerminalRequired);
    }

    enable_raw_mode().map_err(TuiTerminalError::enable_raw)?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen, EnableBracketedPaste, Hide) {
        return match restore_without_terminal() {
            Ok(()) => Err(TuiTerminalError::enter_screen(error)),
            Err(restore_error) => Err(TuiTerminalError::OperationAndRestore {
                operation: format!("terminal screen initialization failed: {error}"),
                restore: restore_error,
            }),
        };
    }

    let mut terminal = match Terminal::new(CrosstermBackend::new(stdout)) {
        Ok(terminal) => terminal,
        Err(error) => {
            let restore = restore_without_terminal();
            return match restore {
                Ok(()) => Err(TuiTerminalError::initialize(error)),
                Err(restore) => Err(TuiTerminalError::OperationAndRestore {
                    operation: format!("terminal backend initialization failed: {error}"),
                    restore,
                }),
            };
        }
    };

    let operation = run_event_loop(app, &mut terminal);
    let restore = restore_terminal(&mut terminal);
    match (operation, restore) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(operation), Ok(())) => Err(operation),
        (Ok(()), Err(restore)) => Err(TuiTerminalError::Restore(restore)),
        (Err(operation), Err(restore)) => Err(TuiTerminalError::OperationAndRestore {
            operation: operation.to_string(),
            restore,
        }),
    }
}

fn run_event_loop<C: RuntimeClient>(
    app: &mut TuiApp<C>,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
) -> Result<(), TuiTerminalError> {
    loop {
        terminal
            .draw(|frame| app.render(frame))
            .map_err(TuiTerminalError::draw)?;
        if app.should_quit() {
            return Ok(());
        }
        match crossterm::event::read().map_err(TuiTerminalError::read_event)? {
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                app.handle_key(key);
            }
            Event::Resize(width, height) => terminal
                .resize(Rect::new(0, 0, width, height))
                .map_err(TuiTerminalError::resize)?,
            Event::Paste(text) => app.handle_paste(&text),
            Event::FocusGained | Event::FocusLost | Event::Mouse(_) | Event::Key(_) => {}
        }
    }
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<(), String> {
    let mut failures = Vec::new();
    if let Err(error) = execute!(
        terminal.backend_mut(),
        Show,
        DisableBracketedPaste,
        LeaveAlternateScreen
    ) {
        failures.push(format!("screen restore failed: {error}"));
    }
    if let Err(error) = terminal.backend_mut().flush() {
        failures.push(format!("terminal flush failed: {error}"));
    }
    if let Err(error) = disable_raw_mode() {
        failures.push(format!("raw mode restore failed: {error}"));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

fn restore_without_terminal() -> Result<(), String> {
    let mut failures = Vec::new();
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, Show, DisableBracketedPaste, LeaveAlternateScreen) {
        failures.push(format!("screen restore failed: {error}"));
    }
    if let Err(error) = stdout.flush() {
        failures.push(format!("terminal flush failed: {error}"));
    }
    if let Err(error) = disable_raw_mode() {
        failures.push(format!("raw mode restore failed: {error}"));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TuiTerminalError {
    #[error("interactive mode requires terminal stdin and stdout")]
    InteractiveTerminalRequired,
    #[error("terminal raw mode could not be enabled: {0}")]
    EnableRaw(String),
    #[error("terminal screen could not be initialized: {0}")]
    EnterScreen(String),
    #[error("terminal backend could not be initialized: {0}")]
    Initialize(String),
    #[error("terminal frame could not be drawn: {0}")]
    Draw(String),
    #[error("terminal event could not be read: {0}")]
    ReadEvent(String),
    #[error("terminal could not be resized: {0}")]
    Resize(String),
    #[error("terminal state could not be restored: {0}")]
    Restore(String),
    #[error("{operation}; terminal restore also failed: {restore}")]
    OperationAndRestore { operation: String, restore: String },
}

impl TuiTerminalError {
    fn enable_raw(error: io::Error) -> Self {
        Self::EnableRaw(error.to_string())
    }

    fn enter_screen(error: io::Error) -> Self {
        Self::EnterScreen(error.to_string())
    }

    fn initialize(error: io::Error) -> Self {
        Self::Initialize(error.to_string())
    }

    fn draw(error: io::Error) -> Self {
        Self::Draw(error.to_string())
    }

    fn read_event(error: io::Error) -> Self {
        Self::ReadEvent(error.to_string())
    }

    fn resize(error: io::Error) -> Self {
        Self::Resize(error.to_string())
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
