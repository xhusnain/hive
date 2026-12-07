//! The Agents panel: every coding agent running in Hive, what it is doing, and
//! what it is waiting on. Agents that need the user come first; clicking a row
//! jumps to that agent's terminal.

use std::collections::HashMap;
use std::time::Duration;

use instant::Instant;
use warp_core::ui::Icon;
use warp_core::ui::appearance::Appearance;
use warp_core::ui::theme::Fill as ThemeFill;
use warp_core::ui::theme::color::internal_colors;
use warpui::r#async::{SpawnedFutureHandle, Timer};
use warpui::elements::ChildView;
use warpui::elements::new_scrollable::{ScrollableAppearance, SingleAxisConfig};
use warpui::elements::{
    Border, ClippedScrollStateHandle, ConstrainedBox, Container, CrossAxisAlignment,
    DispatchEventResult, Element, EventHandler, Fill as ElementFill, Flex, Hoverable,
    MainAxisAlignment, MainAxisSize, MouseStateHandle, NewScrollable, Padding, ParentElement,
    ScrollbarWidth, Shrinkable, Text,
};
use warpui::fonts::{Properties, Weight};
use warpui::platform::Cursor;
use warpui::text_layout::ClipConfig;
use warpui::ui_components::components::{UiComponent, UiComponentStyles};
use warpui::{
    AppContext, Entity, EntityId, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};

use crate::terminal::CLIAgent;
use crate::terminal::cli_agent_sessions::{
    CLIAgentSession, CLIAgentSessionStatus, CLIAgentSessionsModel, CLIAgentSessionsModelEvent,
};
use crate::ui_components::icon_with_status::{IconWithStatusVariant, render_icon_with_status};
use crate::view_components::action_button::{ActionButton, ButtonSize, NakedTheme, PrimaryTheme};
use crate::workspace::WorkspaceAction;

/// How often elapsed times refresh while agents are running.
const TICK: Duration = Duration::from_secs(5);
const ROW_PADDING: f32 = 12.;
const ICON_SIZE: f32 = 20.;

#[derive(Debug, Clone)]
pub enum AgentsPanelEvent {
    NavigateToTerminal { terminal_view_id: EntityId },
}

#[derive(Debug, Clone)]
pub enum AgentsPanelAction {
    Open(EntityId),
}

pub struct AgentsPanelView {
    /// When each agent entered its current status.
    since: HashMap<EntityId, Instant>,
    mouse_states: HashMap<EntityId, MouseStateHandle>,
    scroll_state: ClippedScrollStateHandle,
    tick: Option<SpawnedFutureHandle>,
    new_task_button: ViewHandle<ActionButton>,
    empty_new_task_button: ViewHandle<ActionButton>,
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
                    me.ensure_ticking(ctx);
                }
                CLIAgentSessionsModelEvent::Ended {
                    terminal_view_id, ..
                } => {
                    me.since.remove(terminal_view_id);
                    me.mouse_states.remove(terminal_view_id);
                }
                CLIAgentSessionsModelEvent::InputSessionChanged { .. }
                | CLIAgentSessionsModelEvent::SessionUpdated { .. } => {}
            }
            ctx.notify();
        });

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
                ctx.notify();
                me.ensure_ticking(ctx);
            },
        ));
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
            .with_child(ChildView::new(&self.new_task_button).finish());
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
                        "Start a task on several agents at once, each in its own worktree, or \
                         run claude, codex or gemini in any tab. Agents that need you come first.",
                        theme.sub_text_color(theme.background()),
                        12.,
                    ))
                    .with_margin_top(4.)
                    .finish(),
                )
                .with_child(
                    Container::new(ChildView::new(&self.empty_new_task_button).finish())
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

        if sessions.is_empty() {
            column.add_child(self.render_empty_state(app));
        } else {
            let mut rows = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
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
