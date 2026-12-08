use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::color::internal_colors;
use hive_editor::editor::NavigationKey;
use hiveui::elements::{
    Container, CornerRadius, CrossAxisAlignment, Element, Flex, Hoverable, MainAxisAlignment,
    MainAxisSize, MouseStateHandle, Padding, ParentElement, Radius, Shrinkable, Text,
};
use hiveui::fonts::{Properties, Weight};
use hiveui::keymap::FixedBinding;
use hiveui::platform::Cursor;
use hiveui::text_layout::ClipConfig;
use hiveui::ui_components::components::UiComponent;
use hiveui::{
    AppContext, Entity, EntityId, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};

use crate::agents::orchestrator::Orchestrator;
use crate::editor::{
    EditorView, Event as EditorEvent, PropagateAndNoOpNavigationKeys, SingleLineEditorOptions,
    TextOptions,
};
use crate::terminal::cli_agent_sessions::{
    BlockedSource, CLIAgentSession, CLIAgentSessionStatus, CLIAgentSessionsModel,
};

const PADDING: f32 = 16.;
const MAX_ROWS: usize = 12;

pub fn init(app: &mut AppContext) {
    use hiveui::keymap::macros::*;
    app.register_fixed_bindings(vec![FixedBinding::new(
        "escape",
        AgentSwitcherAction::Cancel,
        id!("AgentSwitcher"),
    )]);
}

pub enum AgentSwitcherEvent {
    Close,
    Focus(EntityId),
}

#[derive(Clone, Copy, Debug)]
pub enum AgentSwitcherAction {
    Cancel,
    Pick(usize),
}

#[derive(Clone, Debug)]
struct Entry {
    terminal: EntityId,
    title: String,
    detail: String,
    status: &'static str,
    rank: u8,
}

pub fn status_label(session: &CLIAgentSession) -> (&'static str, u8) {
    match &session.status {
        CLIAgentSessionStatus::Blocked {
            source: BlockedSource::PermissionRequest,
            ..
        } => ("Needs you", 0),
        CLIAgentSessionStatus::Blocked { .. } => ("Asking", 0),
        CLIAgentSessionStatus::Failed { .. } => ("Failed", 1),
        CLIAgentSessionStatus::InProgress => ("Working", 2),
        CLIAgentSessionStatus::Success if session.session_context.has_worked => ("Done", 3),
        CLIAgentSessionStatus::Success => ("Ready", 3),
        CLIAgentSessionStatus::Cancelled => ("Stopped", 4),
    }
}

pub fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    let mut chars = text.chars();
    query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|q| chars.any(|c| c == q))
}

pub struct AgentSwitcher {
    editor: ViewHandle<EditorView>,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: usize,
    row_states: Vec<MouseStateHandle>,
}

impl AgentSwitcher {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        let editor = ctx.add_typed_action_view(|ctx| {
            let appearance = Appearance::as_ref(ctx);
            let mut editor = EditorView::single_line(
                SingleLineEditorOptions {
                    text: TextOptions::ui_text(Some(appearance.ui_font_size()), appearance),
                    propagate_and_no_op_vertical_navigation_keys:
                        PropagateAndNoOpNavigationKeys::Always,
                    ..Default::default()
                },
                ctx,
            );
            editor.set_placeholder_text("Find an agent", ctx);
            editor
        });
        ctx.subscribe_to_view(&editor, |me, _, event, ctx| match event {
            EditorEvent::Edited(_) => me.refilter(ctx),
            EditorEvent::Escape => ctx.emit(AgentSwitcherEvent::Close),
            EditorEvent::Navigate(NavigationKey::Up) => me.move_selection(false, ctx),
            EditorEvent::Navigate(NavigationKey::Down) => me.move_selection(true, ctx),
            EditorEvent::Enter => me.confirm(ctx),
            _ => {}
        });
        Self {
            editor,
            entries: Vec::new(),
            visible: Vec::new(),
            selected: 0,
            row_states: Vec::new(),
        }
    }

    pub fn on_open(&mut self, ctx: &mut ViewContext<Self>) {
        let orchestrator = Orchestrator::as_ref(ctx);
        let mut entries: Vec<Entry> = CLIAgentSessionsModel::as_ref(ctx)
            .sessions()
            .map(|(terminal, session)| {
                let (status, rank) = status_label(session);
                let context = &session.session_context;
                let mut title = session.agent.display_name().to_string();
                if let Some(seat) = orchestrator.seat_label(terminal) {
                    title = format!("{title} · {seat}");
                } else if let Some(project) = context.project.as_deref().filter(|p| !p.is_empty()) {
                    title = format!("{title} · {project}");
                }
                let detail = context
                    .summary
                    .clone()
                    .or_else(|| context.query.clone())
                    .or_else(|| context.cwd.clone())
                    .unwrap_or_default();
                Entry {
                    terminal,
                    title,
                    detail,
                    status,
                    rank,
                }
            })
            .collect();
        entries.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.terminal.cmp(&b.terminal)));
        self.row_states = entries
            .iter()
            .map(|_| MouseStateHandle::default())
            .collect();
        self.entries = entries;
        self.editor
            .update(ctx, |e, ctx| e.clear_buffer_and_reset_undo_stack(ctx));
        self.refilter(ctx);
        ctx.focus(&self.editor);
    }

    fn refilter(&mut self, ctx: &mut ViewContext<Self>) {
        let query = self.editor.as_ref(ctx).buffer_text(ctx);
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| matches(&query, &format!("{} {} {}", e.title, e.detail, e.status)))
            .map(|(index, _)| index)
            .take(MAX_ROWS)
            .collect();
        self.selected = 0;
        ctx.notify();
    }

    fn move_selection(&mut self, down: bool, ctx: &mut ViewContext<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let len = self.visible.len();
        self.selected = if down {
            (self.selected + 1) % len
        } else {
            (self.selected + len - 1) % len
        };
        ctx.notify();
    }

    fn confirm(&mut self, ctx: &mut ViewContext<Self>) {
        if let Some(entry) = self
            .visible
            .get(self.selected)
            .and_then(|i| self.entries.get(*i))
        {
            ctx.emit(AgentSwitcherEvent::Focus(entry.terminal));
        }
    }

    fn render_row(
        &self,
        position: usize,
        entry_index: usize,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let entry = &self.entries[entry_index];
        let selected = position == self.selected;
        let font = appearance.ui_font_family();
        let title = Text::new_inline(entry.title.clone(), font, appearance.ui_font_size())
            .with_color(theme.main_text_color(theme.background()).into())
            .with_style(Properties::default().weight(Weight::Medium))
            .with_clip(ClipConfig::ellipsis())
            .finish();
        let detail = Text::new_inline(entry.detail.clone(), font, 12.)
            .with_color(theme.sub_text_color(theme.background()).into())
            .with_clip(ClipConfig::ellipsis())
            .finish();
        let status_color = if entry.rank <= 1 {
            theme.accent()
        } else {
            theme.sub_text_color(theme.background())
        };
        let status = Text::new_inline(entry.status.to_owned(), font, 12.)
            .with_color(status_color.into())
            .finish();
        let content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Shrinkable::new(
                    1.,
                    Flex::column()
                        .with_cross_axis_alignment(CrossAxisAlignment::Start)
                        .with_spacing(2.)
                        .with_child(title)
                        .with_child(detail)
                        .finish(),
                )
                .finish(),
            )
            .with_child(Container::new(status).with_margin_left(12.).finish())
            .finish();
        let selected_bg = internal_colors::fg_overlay_2(theme);
        let hover_bg = internal_colors::fg_overlay_1(theme);
        let state = self
            .row_states
            .get(entry_index)
            .cloned()
            .unwrap_or_default();
        Hoverable::new(state, move |mouse| {
            let mut container = Container::new(content)
                .with_padding(
                    Padding::default()
                        .with_horizontal(PADDING)
                        .with_vertical(8.),
                )
                .with_corner_radius(CornerRadius::with_all(Radius::Pixels(8.)));
            if selected {
                container = container.with_background(selected_bg);
            } else if mouse.is_hovered() {
                container = container.with_background(hover_bg);
            }
            container.finish()
        })
        .on_click(move |ctx, _, _| ctx.dispatch_typed_action(AgentSwitcherAction::Pick(position)))
        .with_cursor(Cursor::PointingHand)
        .finish()
    }
}

impl Entity for AgentSwitcher {
    type Event = AgentSwitcherEvent;
}

impl View for AgentSwitcher {
    fn ui_name() -> &'static str {
        "AgentSwitcher"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let mut list = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        if self.visible.is_empty() {
            let text = if self.entries.is_empty() {
                "No agents are running. Start one with New agent task."
            } else {
                "No agent matches."
            };
            list.add_child(
                Container::new(
                    Text::new_inline(text.to_owned(), appearance.ui_font_family(), 13.)
                        .with_color(theme.sub_text_color(theme.background()).into())
                        .finish(),
                )
                .with_padding(Padding::uniform(PADDING))
                .finish(),
            );
        }
        for (position, entry_index) in self.visible.iter().enumerate() {
            list.add_child(self.render_row(position, *entry_index, app));
        }
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(
                Container::new(
                    appearance
                        .ui_builder()
                        .text_input(self.editor.clone())
                        .build()
                        .finish(),
                )
                .with_padding(Padding::uniform(12.))
                .finish(),
            )
            .with_child(
                Container::new(list.finish())
                    .with_padding(Padding::default().with_horizontal(6.).with_bottom(8.))
                    .finish(),
            )
            .finish()
    }
}

impl TypedActionView for AgentSwitcher {
    type Action = AgentSwitcherAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match *action {
            AgentSwitcherAction::Cancel => ctx.emit(AgentSwitcherEvent::Close),
            AgentSwitcherAction::Pick(position) => {
                self.selected = position;
                self.confirm(ctx);
            }
        }
    }
}

#[cfg(test)]
#[path = "switcher_tests.rs"]
mod tests;
