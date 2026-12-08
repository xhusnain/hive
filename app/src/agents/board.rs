use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::Fill as ThemeFill;
use hive_core::ui::theme::color::internal_colors;
use hive_orchestrator::tokens::compact;
use hive_orchestrator::{Run, RunStatus, Task, TaskState};
use hiveui::elements::{
    Border, Container, CornerRadius, CrossAxisAlignment, Element, Flex, Hoverable,
    MainAxisAlignment, MainAxisSize, MouseStateHandle, Padding, ParentElement, Radius, Shrinkable,
    Text, Wrap,
};
use hiveui::fonts::{Properties, Weight};
use hiveui::platform::Cursor;
use hiveui::text_layout::ClipConfig;
use hiveui::ui_components::components::UiComponent;
use hiveui::{
    AppContext, Entity, EntityId, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};

use crate::agents::orchestrator::{Orchestrator, OrchestratorEvent, Seat};
use crate::agents::panel::short_duration;
use crate::editor::{EditorView, Event as EditorEvent, SingleLineEditorOptions, TextOptions};
use crate::workspace::WorkspaceAction;

const PAD: f32 = 12.;
const HISTORY_LIMIT: usize = 8;
const LOG_LINES: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RunBoardAction {
    Toggle(String),
    ToggleLog(String),
    Pause(String),
    Resume(String),
    Stop(String),
    Replay(String),
    CleanUp(String),
    Forget(String),
    Review,
    EditConfig,
    Open(EntityId),
    Approve(String, usize),
    AskChanges(String, usize),
    Retry(String, usize),
    StopTask(String, usize),
    Diff(String, usize),
}

pub struct RunBoard {
    expanded: HashSet<String>,
    collapsed: HashSet<String>,
    logs: HashSet<String>,
    show_history: bool,
    mouse: RefCell<HashMap<RunBoardAction, MouseStateHandle>>,
    changes_target: Option<(String, usize)>,
    changes_editor: ViewHandle<EditorView>,
}

pub fn changes_label(task: &Task) -> Option<String> {
    let changes = task.changes.as_ref()?;
    if changes.files == 0 {
        return Some("No changes yet".to_owned());
    }
    Some(format!(
        "+{} −{} in {} file{}",
        changes.insertions,
        changes.deletions,
        changes.files,
        if changes.files == 1 { "" } else { "s" }
    ))
}

pub fn task_actions(run: &Run, task: &Task) -> Vec<(&'static str, RunBoardAction)> {
    let id = run.id.clone();
    let n = task.n;
    let mut out = Vec::new();
    let active = run.is_active();
    match task.state {
        TaskState::Working | TaskState::Reviewing if active => {
            out.push(("Approve", RunBoardAction::Approve(id.clone(), n)));
            if run.status == RunStatus::Working {
                out.push(("Ask for changes", RunBoardAction::AskChanges(id.clone(), n)));
            }
            out.push(("Stop", RunBoardAction::StopTask(id.clone(), n)));
        }
        TaskState::Approved if active && run.status == RunStatus::Working => {
            out.push(("Ask for changes", RunBoardAction::AskChanges(id.clone(), n)));
        }
        TaskState::Failed(_) | TaskState::Stopped if run.status == RunStatus::Working => {
            out.push(("Retry", RunBoardAction::Retry(id.clone(), n)));
        }
        _ => {}
    }
    if task.worktree.exists() {
        out.push(("Diff", RunBoardAction::Diff(id, n)));
    }
    out
}

pub fn run_actions(run: &Run) -> Vec<(&'static str, RunBoardAction)> {
    let id = run.id.clone();
    let mut out = Vec::new();
    if run.is_active() {
        if run.paused {
            out.push(("Resume", RunBoardAction::Resume(id.clone())));
        } else {
            out.push(("Pause", RunBoardAction::Pause(id.clone())));
        }
        out.push(("Stop run", RunBoardAction::Stop(id.clone())));
    } else {
        if run.status == RunStatus::Done {
            out.push(("Review and merge", RunBoardAction::Review));
        }
        out.push(("Run again", RunBoardAction::Replay(id.clone())));
        if !run.cleaned {
            out.push(("Clean up", RunBoardAction::CleanUp(id.clone())));
        }
        out.push(("Forget", RunBoardAction::Forget(id.clone())));
    }
    out.push(("Log", RunBoardAction::ToggleLog(id)));
    out
}

pub fn tokens_line(run: &Run) -> Option<String> {
    if run.tokens.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = run
        .tokens
        .iter()
        .map(|(agent, tokens)| format!("{agent} {}", compact(tokens.total())))
        .collect();
    if run.tokens.len() > 1 {
        parts.push(format!("total {}", compact(run.total_tokens().total())));
    }
    Some(format!("Tokens · {}", parts.join(" · ")))
}

fn ago(at: u64) -> String {
    let now = crate::agents::review::now_secs();
    format!(
        "{} ago",
        short_duration(Duration::from_secs(now.saturating_sub(at)))
    )
}

impl RunBoard {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        let orchestrator = Orchestrator::handle(ctx);
        ctx.subscribe_to_model(&orchestrator, |_, _, event, ctx| {
            if matches!(event, OrchestratorEvent::Changed) {
                ctx.notify();
            }
        });
        let text = TextOptions::ui_font_size(Appearance::as_ref(ctx));
        let changes_editor = ctx.add_typed_action_view(|ctx| {
            let mut editor = EditorView::single_line(
                SingleLineEditorOptions {
                    text,
                    ..Default::default()
                },
                ctx,
            );
            editor.set_placeholder_text("What should change? Press Enter to send", ctx);
            editor
        });
        ctx.subscribe_to_view(&changes_editor, |me, _, event, ctx| match event {
            EditorEvent::Enter => me.send_changes(ctx),
            EditorEvent::Escape => me.close_changes(ctx),
            _ => {}
        });
        Self {
            expanded: HashSet::new(),
            collapsed: HashSet::new(),
            logs: HashSet::new(),
            show_history: false,
            mouse: RefCell::new(HashMap::new()),
            changes_target: None,
            changes_editor,
        }
    }

    pub fn has_content(app: &AppContext) -> bool {
        !Orchestrator::as_ref(app).runs().is_empty()
    }

    fn send_changes(&mut self, ctx: &mut ViewContext<Self>) {
        let Some((run_id, n)) = self.changes_target.clone() else {
            return;
        };
        let note = self.changes_editor.as_ref(ctx).buffer_text(ctx);
        if note.trim().is_empty() {
            return;
        }
        Orchestrator::handle(ctx).update(ctx, |model, ctx| {
            model.request_changes(&run_id, n, note, ctx);
        });
        self.close_changes(ctx);
    }

    fn close_changes(&mut self, ctx: &mut ViewContext<Self>) {
        self.changes_target = None;
        self.changes_editor
            .update(ctx, |editor, ctx| editor.clear_buffer(ctx));
        ctx.notify();
    }

    fn is_expanded(&self, run: &Run) -> bool {
        if run.is_active() {
            !self.collapsed.contains(&run.id)
        } else {
            self.expanded.contains(&run.id)
        }
    }

    fn mouse(&self, action: &RunBoardAction) -> MouseStateHandle {
        self.mouse
            .borrow_mut()
            .entry(action.clone())
            .or_default()
            .clone()
    }

    fn button(
        &self,
        label: &str,
        action: RunBoardAction,
        primary: bool,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let font = appearance.ui_font_family();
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
        let hover = internal_colors::fg_overlay_3(theme);
        let label = label.to_owned();
        let dispatch = action.clone();
        Hoverable::new(self.mouse(&action), move |state| {
            Container::new(
                Text::new_inline(label.clone(), font, 12.)
                    .with_color(text_color.into())
                    .with_style(Properties::default().weight(Weight::Medium))
                    .finish(),
            )
            .with_padding(Padding::default().with_horizontal(10.).with_vertical(4.))
            .with_corner_radius(CornerRadius::with_all(Radius::Pixels(6.)))
            .with_background(if state.is_hovered() && !primary {
                hover
            } else {
                background
            })
            .finish()
        })
        .on_click(move |ctx, _, _| ctx.dispatch_typed_action(dispatch.clone()))
        .with_cursor(Cursor::PointingHand)
        .finish()
    }

    fn buttons(
        &self,
        actions: Vec<(&'static str, RunBoardAction)>,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let children: Vec<Box<dyn Element>> = actions
            .into_iter()
            .enumerate()
            .map(|(index, (label, action))| {
                let primary = index == 0
                    && matches!(action, RunBoardAction::Approve(..) | RunBoardAction::Review);
                self.button(label, action, primary, appearance)
            })
            .collect();
        Container::new(
            Wrap::row()
                .with_spacing(6.)
                .with_run_spacing(6.)
                .with_main_axis_alignment(MainAxisAlignment::Start)
                .with_main_axis_size(MainAxisSize::Min)
                .with_children(children)
                .finish(),
        )
        .with_margin_top(8.)
        .finish()
    }

    fn text(
        text: String,
        size: f32,
        color: ThemeFill,
        weight: Option<Weight>,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let mut t = Text::new_inline(text, appearance.ui_font_family(), size)
            .with_color(color.into())
            .with_clip(ClipConfig::ellipsis());
        if let Some(weight) = weight {
            t = t.with_style(Properties::default().weight(weight));
        }
        t.finish()
    }

    fn state_color(state: &TaskState, appearance: &Appearance) -> ThemeFill {
        let theme = appearance.theme();
        match state {
            TaskState::Approved | TaskState::Merged => ThemeFill::Solid(theme.ansi_fg_green()),
            TaskState::Failed(_) => ThemeFill::Solid(theme.ansi_fg_red()),
            TaskState::Reviewing | TaskState::Resolving => ThemeFill::Solid(theme.ansi_fg_yellow()),
            _ => theme.sub_text_color(theme.background()),
        }
    }

    fn render_task(&self, run: &Run, task: &Task, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let main = theme.main_text_color(theme.background());
        let sub = theme.sub_text_color(theme.background());
        let orchestrator = Orchestrator::as_ref(app);
        let title_row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Shrinkable::new(
                    1.,
                    Self::text(
                        format!("{}. {}", task.n, task.title),
                        13.,
                        main,
                        Some(Weight::Medium),
                        appearance,
                    ),
                )
                .finish(),
            )
            .with_child(
                Container::new(Self::text(
                    task.state.label().to_owned(),
                    12.,
                    Self::state_color(&task.state, appearance),
                    None,
                    appearance,
                ))
                .with_margin_left(8.)
                .finish(),
            )
            .finish();
        let mut meta = vec![task.worker.name.clone()];
        if task.rounds > 0 {
            meta.push(format!(
                "{} review round{}",
                task.rounds,
                if task.rounds == 1 { "" } else { "s" }
            ));
        }
        if let Some(changes) = changes_label(task) {
            meta.push(changes);
        }
        if let TaskState::Failed(reason) = &task.state {
            meta.push(reason.clone());
        }
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title_row)
            .with_child(
                Container::new(Self::text(meta.join(" · "), 12., sub, None, appearance))
                    .with_margin_top(3.)
                    .finish(),
            );
        let mut actions = Vec::new();
        if let Some(terminal) = orchestrator.seat(&run.id, Seat::Worker(task.n)) {
            actions.push(("Worker", RunBoardAction::Open(terminal)));
        }
        if let Some(terminal) = orchestrator.seat(&run.id, Seat::Reviewer(task.n)) {
            actions.push(("Reviewer", RunBoardAction::Open(terminal)));
        }
        let mut state_actions = task_actions(run, task);
        state_actions.extend(actions);
        if !state_actions.is_empty() {
            column.add_child(self.buttons(state_actions, appearance));
        }
        if self.changes_target.as_ref() == Some(&(run.id.clone(), task.n)) {
            column.add_child(
                Container::new(
                    appearance
                        .ui_builder()
                        .text_input(self.changes_editor.clone())
                        .build()
                        .finish(),
                )
                .with_margin_top(8.)
                .finish(),
            );
        }
        Container::new(column.finish())
            .with_padding(Padding::default().with_vertical(10.))
            .with_border(Border::top(1.).with_border_color(theme.outline().into()))
            .finish()
    }

    fn render_run(&self, run: &Run, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let main = theme.main_text_color(theme.background());
        let sub = theme.sub_text_color(theme.background());
        let expanded = self.is_expanded(run);
        let status_color = match &run.status {
            RunStatus::Done => ThemeFill::Solid(theme.ansi_fg_green()),
            RunStatus::Failed(_) => ThemeFill::Solid(theme.ansi_fg_red()),
            _ if run.paused => ThemeFill::Solid(theme.ansi_fg_yellow()),
            _ => sub,
        };
        let header = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Shrinkable::new(
                    1.,
                    Self::text(
                        format!("{} {}", if expanded { "▾" } else { "▸" }, run.task.trim()),
                        13.,
                        main,
                        Some(Weight::Semibold),
                        appearance,
                    ),
                )
                .finish(),
            )
            .with_child(
                Container::new(Self::text(
                    if run.paused && run.is_active() {
                        "Paused".to_owned()
                    } else {
                        run.status.label().to_owned()
                    },
                    12.,
                    status_color,
                    None,
                    appearance,
                ))
                .with_margin_left(8.)
                .finish(),
            )
            .finish();
        let toggle = RunBoardAction::Toggle(run.id.clone());
        let header = Hoverable::new(self.mouse(&toggle), move |_| header)
            .on_click(move |ctx, _, _| ctx.dispatch_typed_action(toggle.clone()))
            .with_cursor(Cursor::PointingHand)
            .finish();

        let when = match run.finished_at {
            Some(at) => ago(at),
            None => format!("started {}", ago(run.created_at)),
        };
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(header)
            .with_child(
                Container::new(Self::text(
                    format!("{} · {when}", run.status_line()),
                    12.,
                    sub,
                    None,
                    appearance,
                ))
                .with_margin_top(3.)
                .finish(),
            );
        if !expanded {
            return Container::new(column.finish())
                .with_padding(Padding::default().with_horizontal(PAD).with_vertical(10.))
                .with_border(Border::bottom(1.).with_border_color(theme.outline().into()))
                .finish();
        }
        column.add_child(
            Container::new(Self::text(run.team.summary(), 11., sub, None, appearance))
                .with_margin_top(2.)
                .finish(),
        );
        if let Some(integration) = &run.integration {
            column.add_child(
                Container::new(Self::text(
                    format!("Team branch {}", integration.branch),
                    11.,
                    sub,
                    None,
                    appearance,
                ))
                .with_margin_top(2.)
                .finish(),
            );
        }
        if let Some(line) = tokens_line(run) {
            column.add_child(
                Container::new(Self::text(line, 11., sub, None, appearance))
                    .with_margin_top(2.)
                    .finish(),
            );
        }
        let mut actions = run_actions(run);
        if let Some(terminal) = Orchestrator::as_ref(app).seat(&run.id, Seat::Lead) {
            actions.insert(0, ("Lead", RunBoardAction::Open(terminal)));
        }
        column.add_child(self.buttons(actions, appearance));
        let mut tasks = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        for task in &run.tasks {
            tasks.add_child(self.render_task(run, task, app));
        }
        column.add_child(Container::new(tasks.finish()).with_margin_top(10.).finish());
        if self.logs.contains(&run.id) {
            let mut log = Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(3.);
            let start = run.events.len().saturating_sub(LOG_LINES);
            for event in &run.events[start..] {
                log.add_child(
                    appearance
                        .ui_builder()
                        .wrappable_text(format!("{} · {}", ago(event.at), event.text), true)
                        .with_style(hiveui::ui_components::components::UiComponentStyles {
                            font_size: Some(11.),
                            font_color: Some(sub.into()),
                            font_family_id: Some(appearance.ui_font_family()),
                            ..Default::default()
                        })
                        .build()
                        .finish(),
                );
            }
            column.add_child(
                Container::new(log.finish())
                    .with_margin_top(8.)
                    .with_padding(Padding::uniform(8.))
                    .with_corner_radius(CornerRadius::with_all(Radius::Pixels(8.)))
                    .with_background(internal_colors::fg_overlay_1(theme))
                    .finish(),
            );
        }
        Container::new(column.finish())
            .with_padding(Padding::default().with_horizontal(PAD).with_vertical(12.))
            .with_border(Border::bottom(1.).with_border_color(theme.outline().into()))
            .finish()
    }

    fn render_section_label(
        &self,
        label: String,
        action: Option<(String, RunBoardAction)>,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let sub = theme.sub_text_color(theme.background());
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Self::text(
                label,
                11.,
                sub,
                Some(Weight::Semibold),
                appearance,
            ));
        if let Some((text, action)) = action {
            let font = appearance.ui_font_family();
            let accent = theme.accent();
            let dispatch = action.clone();
            row.add_child(
                Hoverable::new(self.mouse(&action), move |_| {
                    Text::new_inline(text.clone(), font, 11.)
                        .with_color(accent.into())
                        .finish()
                })
                .on_click(move |ctx, _, _| ctx.dispatch_typed_action(dispatch.clone()))
                .with_cursor(Cursor::PointingHand)
                .finish(),
            );
        }
        Container::new(row.finish())
            .with_padding(
                Padding::default()
                    .with_horizontal(PAD)
                    .with_top(12.)
                    .with_bottom(4.),
            )
            .finish()
    }
}

impl Entity for RunBoard {
    type Event = ();
}

impl View for RunBoard {
    fn ui_name() -> &'static str {
        "RunBoard"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();
        let runs = Orchestrator::as_ref(app).runs();
        let active: Vec<&Run> = runs.iter().filter(|r| r.is_active()).collect();
        let finished: Vec<&Run> = runs.iter().filter(|r| !r.is_active()).collect();
        let mut column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        if active.is_empty() && finished.is_empty() {
            return column.finish();
        }
        if !active.is_empty() {
            column.add_child(self.render_section_label(
                format!("TEAMS · {}", active.len()),
                Some(("Edit teams".to_owned(), RunBoardAction::EditConfig)),
                appearance,
            ));
            for run in &active {
                column.add_child(self.render_run(run, app));
            }
        }
        if !finished.is_empty() {
            let toggle = if self.show_history { "Hide" } else { "Show" };
            column.add_child(self.render_section_label(
                format!("PAST TEAM RUNS · {}", finished.len()),
                Some((toggle.to_owned(), RunBoardAction::Toggle(String::new()))),
                appearance,
            ));
            if self.show_history {
                for run in finished.iter().take(HISTORY_LIMIT) {
                    column.add_child(self.render_run(run, app));
                }
            }
        }
        Container::new(column.finish())
            .with_border(Border::bottom(1.).with_border_color(theme.outline().into()))
            .finish()
    }
}

impl TypedActionView for RunBoard {
    type Action = RunBoardAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        let orchestrator = Orchestrator::handle(ctx);
        let window = ctx.window_id();
        match action.clone() {
            RunBoardAction::Toggle(id) if id.is_empty() => {
                self.show_history = !self.show_history;
            }
            RunBoardAction::Toggle(id) => {
                let active = orchestrator
                    .as_ref(ctx)
                    .run(&id)
                    .is_some_and(|run| run.is_active());
                let set = if active {
                    &mut self.collapsed
                } else {
                    &mut self.expanded
                };
                if !set.remove(&id) {
                    set.insert(id);
                }
            }
            RunBoardAction::ToggleLog(id) => {
                if !self.logs.remove(&id) {
                    self.logs.insert(id);
                }
            }
            RunBoardAction::Pause(id) => {
                orchestrator.update(ctx, |m, ctx| m.set_paused(&id, true, ctx));
            }
            RunBoardAction::Resume(id) => {
                orchestrator.update(ctx, |m, ctx| m.set_paused(&id, false, ctx));
            }
            RunBoardAction::Stop(id) => orchestrator.update(ctx, |m, ctx| m.stop(&id, ctx)),
            RunBoardAction::Replay(id) => {
                orchestrator.update(ctx, |m, ctx| m.replay(&id, Some(window), ctx));
            }
            RunBoardAction::CleanUp(id) => orchestrator.update(ctx, |m, ctx| m.clean_up(&id, ctx)),
            RunBoardAction::Forget(id) => orchestrator.update(ctx, |m, ctx| m.forget(&id, ctx)),
            RunBoardAction::Review => ctx.dispatch_typed_action(&WorkspaceAction::OpenAgentReview),
            RunBoardAction::EditConfig => {
                ctx.dispatch_typed_action(&WorkspaceAction::OpenAgentsConfig)
            }
            RunBoardAction::Open(terminal_view_id) => {
                ctx.dispatch_typed_action(&WorkspaceAction::FocusTerminalViewInWorkspace {
                    terminal_view_id,
                })
            }
            RunBoardAction::Approve(id, n) => {
                orchestrator.update(ctx, |m, ctx| m.approve(&id, n, ctx));
            }
            RunBoardAction::AskChanges(id, n) => {
                self.changes_target = Some((id, n));
                ctx.focus(&self.changes_editor);
            }
            RunBoardAction::Retry(id, n) => orchestrator.update(ctx, |m, ctx| m.retry(&id, n, ctx)),
            RunBoardAction::StopTask(id, n) => {
                orchestrator.update(ctx, |m, ctx| m.stop_task(&id, n, ctx));
            }
            RunBoardAction::Diff(id, n) => {
                orchestrator.update(ctx, |m, ctx| m.open_diff(&id, n, ctx));
            }
        }
        ctx.notify();
    }
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
