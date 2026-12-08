//! The Agents panel: every coding agent running in Hive, what it is doing, and
//! what it is waiting on. Agents that need the user come first; clicking a row
//! jumps to that agent's terminal. Agents waiting on a permission prompt can be
//! approved or denied from here, and any agent can be sent a reply, without
//! switching tabs: the panel types into the agent's terminal like the user would.

use std::collections::HashMap;
use std::time::Duration;

use hive_core::ui::Icon;
use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::Fill as ThemeFill;
use hive_core::ui::theme::color::internal_colors;
use hiveui::r#async::{SpawnedFutureHandle, Timer};
use hiveui::elements::ChildView;
use hiveui::elements::new_scrollable::{ScrollableAppearance, SingleAxisConfig};
use hiveui::elements::{
    Border, ClippedScrollStateHandle, ConstrainedBox, Container, CornerRadius, CrossAxisAlignment,
    DispatchEventResult, Element, EventHandler, Fill as ElementFill, Flex, Hoverable,
    MainAxisAlignment, MainAxisSize, MouseStateHandle, NewScrollable, Padding, ParentElement,
    Radius, ScrollbarWidth, Shrinkable, Text,
};
use hiveui::fonts::{Properties, Weight};
use hiveui::platform::Cursor;
use hiveui::text_layout::ClipConfig;
use hiveui::ui_components::components::{UiComponent, UiComponentStyles};
use hiveui::{
    AppContext, Entity, EntityId, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};
use instant::Instant;

use crate::editor::{EditorView, Event as EditorEvent, SingleLineEditorOptions, TextOptions};
use crate::terminal::CLIAgent;
use crate::terminal::cli_agent_sessions::{
    BlockedSource, CLIAgentSession, CLIAgentSessionStatus, CLIAgentSessionsModel,
    CLIAgentSessionsModelEvent,
};
use crate::ui_components::icon_with_status::{IconWithStatusVariant, render_icon_with_status};
use crate::view_components::action_button::{ActionButton, ButtonSize, NakedTheme, PrimaryTheme};
use crate::workspace::WorkspaceAction;

/// How often elapsed times refresh while agents are running.
const TICK: Duration = Duration::from_secs(5);
/// How often an agent's context and plan use is re-read.
const USAGE_REFRESH: Duration = Duration::from_secs(15);
const ROW_PADDING: f32 = 12.;
const ICON_SIZE: f32 = 20.;

/// Enter: picks the highlighted choice of a permission prompt ("Yes" by default
/// in Claude Code and Codex) or submits a typed reply.
const ENTER: u8 = b'\r';
/// Escape: dismisses a permission prompt, which both agents treat as "no".
const ESCAPE: u8 = 0x1b;

#[derive(Debug, Clone)]
pub enum AgentsPanelEvent {
    NavigateToTerminal {
        terminal_view_id: EntityId,
    },
    /// Type these bytes into the agent's terminal, as if the user had.
    SendInput {
        terminal_view_id: EntityId,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone)]
pub enum AgentsPanelAction {
    Open(EntityId),
    Approve(EntityId),
    Deny(EntityId),
    StartReply(EntityId),
}

/// The quick answers a row offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Answer {
    Approve,
    Deny,
    Reply,
}

impl Answer {
    fn label(self) -> &'static str {
        match self {
            Answer::Approve => "Approve",
            Answer::Deny => "Deny",
            Answer::Reply => "Reply",
        }
    }

    fn action(self, terminal_view_id: EntityId) -> AgentsPanelAction {
        match self {
            Answer::Approve => AgentsPanelAction::Approve(terminal_view_id),
            Answer::Deny => AgentsPanelAction::Deny(terminal_view_id),
            Answer::Reply => AgentsPanelAction::StartReply(terminal_view_id),
        }
    }
}

/// Which quick answers make sense for an agent in this state. Only agents with
/// rich status (hooks) are offered answers, because only for them do we know
/// what the terminal is showing.
fn answers_for(session: &CLIAgentSession) -> Vec<Answer> {
    if !session.supports_rich_status() {
        return vec![];
    }
    match &session.status {
        CLIAgentSessionStatus::Blocked {
            source: BlockedSource::PermissionRequest,
            ..
        } => vec![Answer::Approve, Answer::Deny],
        CLIAgentSessionStatus::Blocked { .. } | CLIAgentSessionStatus::Failed { .. } => {
            vec![Answer::Reply]
        }
        CLIAgentSessionStatus::Success if session.session_context.has_worked => {
            vec![Answer::Reply]
        }
        _ => vec![],
    }
}

/// The bytes to type for a reply: the text, then Enter.
pub(crate) fn reply_bytes(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut bytes = text.replace(['\r', '\n'], " ").into_bytes();
    bytes.push(ENTER);
    Some(bytes)
}

pub struct AgentsPanelView {
    /// When each agent entered its current status.
    since: HashMap<EntityId, Instant>,
    mouse_states: HashMap<EntityId, MouseStateHandle>,
    answer_states: HashMap<(EntityId, Answer), MouseStateHandle>,
    /// The agent the reply box is addressed to, if it is open.
    reply_target: Option<EntityId>,
    reply_editor: ViewHandle<EditorView>,
    scroll_state: ClippedScrollStateHandle,
    tick: Option<SpawnedFutureHandle>,
    new_task_button: ViewHandle<ActionButton>,
    review_button: ViewHandle<ActionButton>,
    team_button: ViewHandle<ActionButton>,
    board: ViewHandle<crate::agents::board::RunBoard>,
    /// Context and plan use per agent terminal, read from the agents' files.
    usage: HashMap<EntityId, crate::agents::usage::AgentUsage>,
    /// When each agent's usage was last read.
    usage_read_at: HashMap<EntityId, Instant>,
    empty_new_task_button: ViewHandle<ActionButton>,
    empty_team_button: ViewHandle<ActionButton>,
}

/// Display order: agents that need the user first, then running ones.
fn status_rank(status: &CLIAgentSessionStatus) -> u8 {
    match status {
        CLIAgentSessionStatus::Blocked { .. } => 0,
        CLIAgentSessionStatus::Failed { .. } => 1,
        CLIAgentSessionStatus::InProgress => 2,
        CLIAgentSessionStatus::Success => 3,
        CLIAgentSessionStatus::Cancelled => 4,
    }
}

/// "12s", "4m", "1h 5m".
pub(crate) fn short_duration(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        let minutes = (secs % 3600) / 60;
        if minutes == 0 {
            format!("{}h", secs / 3600)
        } else {
            format!("{}h {minutes}m", secs / 3600)
        }
    }
}

/// Counts for the header: (need you, working).
fn counts<'a>(sessions: impl Iterator<Item = &'a CLIAgentSession>) -> (usize, usize) {
    sessions.fold((0, 0), |(needs, working), session| {
        match (&session.status, session.supports_rich_status()) {
            (
                CLIAgentSessionStatus::Blocked { .. } | CLIAgentSessionStatus::Failed { .. },
                true,
            ) => (needs + 1, working),
            (CLIAgentSessionStatus::InProgress, _) => (needs, working + 1),
            _ => (needs, working),
        }
    })
}

impl AgentsPanelView {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        let model = CLIAgentSessionsModel::handle(ctx);
        ctx.subscribe_to_model(&model, |me, _, event, ctx| {
            match event {
                CLIAgentSessionsModelEvent::Started {
                    terminal_view_id, ..
                }
                | CLIAgentSessionsModelEvent::StatusChanged {
                    terminal_view_id, ..
                } => {
                    me.since.insert(*terminal_view_id, Instant::now());
                    me.mouse_states.entry(*terminal_view_id).or_default();
                    for answer in [Answer::Approve, Answer::Deny, Answer::Reply] {
                        me.answer_states
                            .entry((*terminal_view_id, answer))
                            .or_default();
                    }
                    me.ensure_ticking(ctx);
                }
                CLIAgentSessionsModelEvent::Ended {
                    terminal_view_id, ..
                } => {
                    me.since.remove(terminal_view_id);
                    me.mouse_states.remove(terminal_view_id);
                    me.answer_states.retain(|(id, _), _| id != terminal_view_id);
                    if me.reply_target == Some(*terminal_view_id) {
                        me.close_reply(ctx);
                    }
                }
                CLIAgentSessionsModelEvent::InputSessionChanged { .. }
                | CLIAgentSessionsModelEvent::SessionUpdated { .. } => {}
            }
            ctx.notify();
        });

        let orchestrator = crate::agents::orchestrator::Orchestrator::handle(ctx);
        ctx.subscribe_to_model(&orchestrator, |_, _, _, ctx| ctx.notify());

        let existing: Vec<EntityId> = CLIAgentSessionsModel::as_ref(ctx)
            .sessions()
            .map(|(id, _)| id)
            .collect();
        let now = Instant::now();
        let mut view = Self {
            since: existing.iter().map(|id| (*id, now)).collect(),
            mouse_states: existing
                .iter()
                .map(|id| (*id, MouseStateHandle::default()))
                .collect(),
            answer_states: HashMap::new(),
            usage: HashMap::new(),
            usage_read_at: HashMap::new(),
            reply_target: None,
            reply_editor: Self::build_reply_editor(ctx),
            scroll_state: Default::default(),
            tick: None,
            new_task_button: ctx.add_view(|_| {
                ActionButton::new("", NakedTheme)
                    .with_icon(Icon::Plus)
                    .with_size(ButtonSize::Small)
                    .with_tooltip("New agent task")
                    .with_tooltip_keybinding("workspace:open_agent_launcher")
                    .on_click(|ctx| ctx.dispatch_typed_action(WorkspaceAction::OpenAgentLauncher))
            }),
            board: ctx.add_typed_action_view(crate::agents::board::RunBoard::new),
            team_button: ctx.add_view(|_| {
                ActionButton::new("", NakedTheme)
                    .with_icon(Icon::Users)
                    .with_size(ButtonSize::Small)
                    .with_tooltip("Start an agent team")
                    .with_tooltip_keybinding("workspace:open_team_launcher")
                    .on_click(|ctx| ctx.dispatch_typed_action(WorkspaceAction::OpenTeamLauncher))
            }),
            review_button: ctx.add_view(|_| {
                ActionButton::new("", NakedTheme)
                    .with_icon(Icon::GitBranch)
                    .with_size(ButtonSize::Small)
                    .with_tooltip("Review agent work")
                    .on_click(|ctx| ctx.dispatch_typed_action(WorkspaceAction::OpenAgentReview))
            }),
            empty_team_button: ctx.add_view(|_| {
                ActionButton::new("Start a team", NakedTheme)
                    .with_icon(Icon::Users)
                    .with_size(ButtonSize::Small)
                    .on_click(|ctx| ctx.dispatch_typed_action(WorkspaceAction::OpenTeamLauncher))
            }),
            empty_new_task_button: ctx.add_view(|_| {
                ActionButton::new("New agent task", PrimaryTheme)
                    .with_icon(Icon::Plus)
                    .with_size(ButtonSize::Small)
                    .on_click(|ctx| ctx.dispatch_typed_action(WorkspaceAction::OpenAgentLauncher))
            }),
        };
        view.ensure_ticking(ctx);
        view
    }

    fn build_reply_editor(ctx: &mut ViewContext<Self>) -> ViewHandle<EditorView> {
        let text = TextOptions::ui_font_size(Appearance::as_ref(ctx));
        let editor = ctx.add_typed_action_view(|ctx| {
            let mut editor = EditorView::single_line(
                SingleLineEditorOptions {
                    text,
                    ..Default::default()
                },
                ctx,
            );
            editor.set_placeholder_text("Type a reply and press Enter", ctx);
            editor
        });
        ctx.subscribe_to_view(&editor, |me, _, event, ctx| match event {
            EditorEvent::Enter => me.send_reply(ctx),
            EditorEvent::Escape => me.close_reply(ctx),
            _ => {}
        });
        editor
    }

    fn send_input(
        &mut self,
        terminal_view_id: EntityId,
        bytes: Vec<u8>,
        ctx: &mut ViewContext<Self>,
    ) {
        ctx.emit(AgentsPanelEvent::SendInput {
            terminal_view_id,
            bytes,
        });
    }

    fn send_reply(&mut self, ctx: &mut ViewContext<Self>) {
        let Some(target) = self.reply_target else {
            return;
        };
        let text = self.reply_editor.as_ref(ctx).buffer_text(ctx);
        let Some(bytes) = reply_bytes(&text) else {
            return;
        };
        self.send_input(target, bytes, ctx);
        self.close_reply(ctx);
    }

    fn close_reply(&mut self, ctx: &mut ViewContext<Self>) {
        self.reply_target = None;
        self.reply_editor
            .update(ctx, |editor, ctx| editor.clear_buffer(ctx));
        ctx.notify();
    }

    fn answer_state(&self, terminal_view_id: EntityId, answer: Answer) -> MouseStateHandle {
        self.answer_states
            .get(&(terminal_view_id, answer))
            .cloned()
            .unwrap_or_default()
    }

    fn render_answers(
        &self,
        terminal_view_id: EntityId,
        answers: &[Answer],
        app: &AppContext,
    ) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let font = appearance.ui_font_family();
        let mut row = Flex::row().with_cross_axis_alignment(CrossAxisAlignment::Center);
        for (index, answer) in answers.iter().copied().enumerate() {
            let primary = answer == Answer::Approve;
            let text_color = if primary {
                theme.main_text_color(theme.accent())
            } else {
                theme.main_text_color(theme.background())
            };
            let background = if primary {
                theme.accent()
            } else {
                internal_colors::fg_overlay_2(theme)
            };
            let hover_background = internal_colors::fg_overlay_3(theme);
            let label = answer.label();
            let chip = Hoverable::new(self.answer_state(terminal_view_id, answer), move |state| {
                Container::new(
                    Text::new_inline(label.to_owned(), font, 12.)
                        .with_color(text_color.into())
                        .with_style(Properties::default().weight(Weight::Medium))
                        .finish(),
                )
                .with_padding(Padding::default().with_horizontal(10.).with_vertical(4.))
                .with_corner_radius(CornerRadius::with_all(Radius::Pixels(6.)))
                .with_background(if state.is_hovered() && !primary {
                    hover_background
                } else {
                    background
                })
                .finish()
            })
            .with_cursor(Cursor::PointingHand)
            .finish();
            let action = answer.action(terminal_view_id);
            let chip = EventHandler::new(chip)
                .on_left_mouse_down(move |ctx, _, _| {
                    ctx.dispatch_typed_action(action.clone());
                    DispatchEventResult::StopPropagation
                })
                .finish();
            row.add_child(
                Container::new(chip)
                    .with_margin_left(if index == 0 { 0. } else { 6. })
                    .finish(),
            );
        }
        Container::new(row.finish()).with_margin_top(8.).finish()
    }

    fn render_reply_box(&self, target: EntityId, app: &AppContext) -> Option<Box<dyn Element>> {
        let session = CLIAgentSessionsModel::as_ref(app).session(target)?;
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let mut label = format!("Reply to {}", session.agent.display_name());
        if let Some(project) = session
            .session_context
            .project
            .as_deref()
            .filter(|p| !p.is_empty())
        {
            label.push_str(" · ");
            label.push_str(project);
        }
        Some(
            Container::new(
                Flex::column()
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .with_child(
                        Text::new_inline(label, appearance.ui_font_family(), 12.)
                            .with_color(theme.sub_text_color(theme.background()).into())
                            .with_clip(ClipConfig::ellipsis())
                            .finish(),
                    )
                    .with_child(
                        Container::new(ChildView::new(&self.reply_editor).finish())
                            .with_margin_top(6.)
                            .with_padding(Padding::default().with_horizontal(8.).with_vertical(6.))
                            .with_corner_radius(CornerRadius::with_all(Radius::Pixels(6.)))
                            .with_border(Border::all(1.).with_border_color(theme.outline().into()))
                            .finish(),
                    )
                    .finish(),
            )
            .with_padding(
                Padding::default()
                    .with_horizontal(ROW_PADDING)
                    .with_vertical(10.),
            )
            .with_border(Border::top(1.).with_border_color(theme.outline().into()))
            .finish(),
        )
    }

    /// Refreshes elapsed times while any agent session exists.
    fn ensure_ticking(&mut self, ctx: &mut ViewContext<Self>) {
        if self.tick.is_some()
            || CLIAgentSessionsModel::as_ref(ctx)
                .sessions()
                .next()
                .is_none()
        {
            return;
        }
        self.tick = Some(ctx.spawn(
            async {
                Timer::after(TICK).await;
            },
            |me, _, ctx| {
                me.tick = None;
                me.refresh_usage(ctx);
                ctx.notify();
                me.ensure_ticking(ctx);
            },
        ));
    }

    /// Re-reads context and plan use for agents that record it, at most
    /// every [`USAGE_REFRESH`] per agent.
    fn refresh_usage(&mut self, ctx: &mut ViewContext<Self>) {
        let now = Instant::now();
        let sessions: Vec<(EntityId, CLIAgent, Option<String>, Option<String>)> =
            CLIAgentSessionsModel::as_ref(ctx)
                .sessions()
                .filter(|(_, s)| matches!(s.agent, CLIAgent::Claude | CLIAgent::Codex))
                .map(|(id, s)| {
                    (
                        id,
                        s.agent,
                        s.session_context.transcript_path.clone(),
                        s.session_context.cwd.clone(),
                    )
                })
                .collect();
        let live: std::collections::HashSet<EntityId> = sessions.iter().map(|s| s.0).collect();
        self.usage.retain(|id, _| live.contains(id));
        self.usage_read_at.retain(|id, _| live.contains(id));
        for (id, agent, transcript, cwd) in sessions {
            if self
                .usage_read_at
                .get(&id)
                .is_some_and(|at| now.duration_since(*at) < USAGE_REFRESH)
            {
                continue;
            }
            self.usage_read_at.insert(id, now);
            ctx.spawn(
                async move {
                    crate::agents::usage::read_usage(agent, transcript.as_deref(), cwd.as_deref())
                },
                move |me, usage, ctx| {
                    if usage.is_empty() {
                        me.usage.remove(&id);
                    } else {
                        me.usage.insert(id, usage);
                    }
                    ctx.notify();
                },
            );
        }
    }

    /// Agent sessions in display order.
    fn ordered_sessions<'a>(&self, app: &'a AppContext) -> Vec<(EntityId, &'a CLIAgentSession)> {
        let now = Instant::now();
        let mut sessions: Vec<_> = CLIAgentSessionsModel::as_ref(app)
            .sessions()
            .filter(|(_, session)| session.agent != CLIAgent::Unknown)
            .collect();
        sessions.sort_by(|(a_id, a), (b_id, b)| {
            let a_since = self.since.get(a_id).copied().unwrap_or(now);
            let b_since = self.since.get(b_id).copied().unwrap_or(now);
            status_rank(&a.status)
                .cmp(&status_rank(&b.status))
                // Within a group, the one waiting longest comes first.
                .then(a_since.cmp(&b_since))
        });
        sessions
    }

    fn render_header(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let (needs, working) = counts(
            CLIAgentSessionsModel::as_ref(app)
                .sessions()
                .map(|(_, s)| s),
        );
        let mut parts = Vec::new();
        if needs > 0 {
            parts.push(format!(
                "{needs} need{} you",
                if needs == 1 { "s" } else { "" }
            ));
        }
        if working > 0 {
            parts.push(format!("{working} working"));
        }

        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_child(
                Text::new_inline("Agents".to_owned(), appearance.ui_font_family(), 14.)
                    .with_color(theme.main_text_color(theme.background()).into())
                    .with_style(Properties::default().weight(Weight::Semibold))
                    .finish(),
            );
        if !parts.is_empty() {
            column.add_child(
                Container::new(
                    Text::new_inline(parts.join(" · "), appearance.ui_font_family(), 12.)
                        .with_color(theme.sub_text_color(theme.background()).into())
                        .finish(),
                )
                .with_margin_top(4.)
                .finish(),
            );
        }
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_child(Shrinkable::new(1., column.finish()).finish())
            .with_child(
                Flex::row()
                    .with_spacing(2.)
                    .with_child(ChildView::new(&self.review_button).finish())
                    .with_child(ChildView::new(&self.team_button).finish())
                    .with_child(ChildView::new(&self.new_task_button).finish())
                    .finish(),
            );
        Container::new(row.finish())
            .with_padding(
                Padding::default()
                    .with_horizontal(ROW_PADDING)
                    .with_vertical(12.),
            )
            .with_border(Border::bottom(1.).with_border_color(theme.outline().into()))
            .finish()
    }

    fn render_empty_state(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let line = |text: &str, color: ThemeFill, size: f32| {
            appearance
                .ui_builder()
                .wrappable_text(text.to_owned(), true)
                .with_style(UiComponentStyles {
                    font_size: Some(size),
                    font_color: Some(color.into()),
                    font_family_id: Some(appearance.ui_font_family()),
                    ..Default::default()
                })
                .build()
                .finish()
        };
        Container::new(
            Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_child(line(
                    "No agents running",
                    theme.main_text_color(theme.background()),
                    13.,
                ))
                .with_child(
                    Container::new(line(
                        "Run one task on several agents side by side, or start a team: a lead \
                         splits the task, workers each do a part, a reviewer checks every part. \
                         Agents that need you come first.",
                        theme.sub_text_color(theme.background()),
                        12.,
                    ))
                    .with_margin_top(4.)
                    .finish(),
                )
                .with_child(
                    Container::new(
                        Flex::row()
                            .with_spacing(8.)
                            .with_child(ChildView::new(&self.empty_new_task_button).finish())
                            .with_child(ChildView::new(&self.empty_team_button).finish())
                            .finish(),
                    )
                    .with_margin_top(12.)
                    .finish(),
                )
                .finish(),
        )
        .with_uniform_padding(ROW_PADDING)
        .finish()
    }

    fn render_row(
        &self,
        terminal_view_id: EntityId,
        session: &CLIAgentSession,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let main_text = theme.main_text_color(theme.background());
        let sub_text = theme.sub_text_color(theme.background());
        let font = appearance.ui_font_family();

        let context = &session.session_context;
        let mut title = session.agent.display_name().to_owned();
        if let Some(project) = context.project.as_deref().filter(|p| !p.is_empty()) {
            title.push_str(" · ");
            title.push_str(project);
        }
        let elapsed = self
            .since
            .get(&terminal_view_id)
            .map(|since| short_duration(since.elapsed()))
            .unwrap_or_default();
        let (live_text, needs_attention) = session.live_line().unwrap_or_else(|| {
            (
                "Running (status appears after the first prompt)".to_owned(),
                false,
            )
        });
        let prompt = context.latest_user_prompt();

        let status = session
            .supports_rich_status()
            .then(|| session.status.to_conversation_status());
        let icon = ConstrainedBox::new(render_icon_with_status(
            IconWithStatusVariant::CLIAgent {
                agent: session.agent,
                status,
                is_ambient: false,
            },
            ICON_SIZE,
            0.,
            theme,
            theme.background(),
        ))
        .with_width(ICON_SIZE)
        .with_height(ICON_SIZE)
        .finish();

        let title_row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_main_axis_size(MainAxisSize::Max)
            .with_child(
                Shrinkable::new(
                    1.,
                    Text::new_inline(title, font, 13.)
                        .with_color(main_text.into())
                        .with_style(Properties::default().weight(Weight::Semibold))
                        .with_clip(ClipConfig::ellipsis())
                        .finish(),
                )
                .finish(),
            )
            .with_child(
                Container::new(
                    Text::new_inline(elapsed, font, 12.)
                        .with_color(sub_text.into())
                        .finish(),
                )
                .with_margin_left(8.)
                .finish(),
            )
            .finish();

        let live_color = if needs_attention {
            ThemeFill::Solid(theme.ansi_fg_yellow())
        } else {
            main_text
        };
        let mut text_column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title_row)
            .with_child(
                Container::new(
                    Text::new_inline(live_text, font, 12.)
                        .with_color(live_color.into())
                        .with_clip(ClipConfig::ellipsis())
                        .finish(),
                )
                .with_margin_top(4.)
                .finish(),
            );
        if let Some(prompt) = prompt {
            text_column.add_child(
                Container::new(
                    Text::new_inline(prompt, font, 12.)
                        .with_color(sub_text.into())
                        .with_clip(ClipConfig::ellipsis())
                        .finish(),
                )
                .with_margin_top(2.)
                .finish(),
            );
        }

        if let Some(label) = self.usage.get(&terminal_view_id).and_then(|u| u.label()) {
            text_column.add_child(
                Container::new(
                    Text::new_inline(label, font, 11.)
                        .with_color(sub_text.into())
                        .with_clip(ClipConfig::ellipsis())
                        .finish(),
                )
                .with_margin_top(2.)
                .finish(),
            );
        }

        let answers = answers_for(session);
        if !answers.is_empty() {
            text_column.add_child(self.render_answers(terminal_view_id, &answers, app));
        }

        let content = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_child(Container::new(icon).with_margin_right(10.).finish())
            .with_child(Shrinkable::new(1., text_column.finish()).finish())
            .finish();

        let mouse_state = self
            .mouse_states
            .get(&terminal_view_id)
            .cloned()
            .unwrap_or_default();
        let hover_background = internal_colors::fg_overlay_2(theme);
        let divider = theme.outline();
        EventHandler::new(
            Hoverable::new(mouse_state, move |state| {
                let mut container = Container::new(content)
                    .with_padding(
                        Padding::default()
                            .with_horizontal(ROW_PADDING)
                            .with_vertical(10.),
                    )
                    .with_border(Border::bottom(1.).with_border_color(divider.into()));
                if state.is_hovered() {
                    container = container.with_background(hover_background);
                }
                container.finish()
            })
            .with_cursor(Cursor::PointingHand)
            .finish(),
        )
        .on_left_mouse_down(move |ctx, _, _| {
            ctx.dispatch_typed_action(AgentsPanelAction::Open(terminal_view_id));
            DispatchEventResult::StopPropagation
        })
        .finish()
    }
}

impl Entity for AgentsPanelView {
    type Event = AgentsPanelEvent;
}

impl View for AgentsPanelView {
    fn ui_name() -> &'static str {
        "AgentsPanelView"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let sessions = self.ordered_sessions(app);

        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Max)
            .with_child(self.render_header(app));

        let has_runs = crate::agents::board::RunBoard::has_content(app);
        if sessions.is_empty() && !has_runs {
            column.add_child(self.render_empty_state(app));
        } else {
            let mut rows = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
            if has_runs {
                rows.add_child(ChildView::new(&self.board).finish());
            }
            for (terminal_view_id, session) in sessions {
                rows.add_child(self.render_row(terminal_view_id, session, app));
            }
            column.add_child(
                Shrinkable::new(
                    1.,
                    NewScrollable::vertical(
                        SingleAxisConfig::Clipped {
                            handle: self.scroll_state.clone(),
                            child: rows.finish(),
                        },
                        theme.nonactive_ui_detail().into(),
                        theme.active_ui_detail().into(),
                        ElementFill::None,
                    )
                    .with_vertical_scrollbar(ScrollableAppearance::new(ScrollbarWidth::Auto, true))
                    .finish(),
                )
                .finish(),
            );
        }
        if let Some(reply_box) = self
            .reply_target
            .and_then(|target| self.render_reply_box(target, app))
        {
            column.add_child(reply_box);
        }
        column.finish()
    }
}

impl TypedActionView for AgentsPanelView {
    type Action = AgentsPanelAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match action {
            AgentsPanelAction::Open(terminal_view_id) => {
                ctx.emit(AgentsPanelEvent::NavigateToTerminal {
                    terminal_view_id: *terminal_view_id,
                });
            }
            AgentsPanelAction::Approve(terminal_view_id) => {
                self.send_input(*terminal_view_id, vec![ENTER], ctx);
            }
            AgentsPanelAction::Deny(terminal_view_id) => {
                self.send_input(*terminal_view_id, vec![ESCAPE], ctx);
            }
            AgentsPanelAction::StartReply(terminal_view_id) => {
                self.reply_target = Some(*terminal_view_id);
                ctx.focus(&self.reply_editor);
                ctx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_durations() {
        assert_eq!(short_duration(Duration::from_secs(9)), "9s");
        assert_eq!(short_duration(Duration::from_secs(125)), "2m");
        assert_eq!(short_duration(Duration::from_secs(3600)), "1h");
        assert_eq!(short_duration(Duration::from_secs(3900)), "1h 5m");
    }

    #[test]
    fn reply_is_text_then_enter() {
        assert_eq!(
            reply_bytes("run the tests"),
            Some(b"run the tests\r".to_vec())
        );
        assert_eq!(reply_bytes("  two\nlines  "), Some(b"two lines\r".to_vec()));
        assert_eq!(reply_bytes("   "), None);
    }

    #[test]
    fn blocked_agents_sort_first() {
        assert!(
            status_rank(&CLIAgentSessionStatus::Blocked {
                message: None,
                source: crate::terminal::cli_agent_sessions::BlockedSource::PermissionRequest,
            }) < status_rank(&CLIAgentSessionStatus::InProgress)
        );
        assert!(
            status_rank(&CLIAgentSessionStatus::InProgress)
                < status_rank(&CLIAgentSessionStatus::Success)
        );
    }
}
