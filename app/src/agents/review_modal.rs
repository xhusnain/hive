//! "Review agent work" window: for each recent run, what every agent changed,
//! which files more than one agent touched, and buttons to view the diff,
//! merge an agent's branch, or discard it.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use hive_core::ui::Icon;
use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::color::internal_colors;
use hiveui::elements::new_scrollable::{ScrollableAppearance, SingleAxisConfig};
use hiveui::elements::{
    Border, ChildView, ClippedScrollStateHandle, ConstrainedBox, Container, CornerRadius,
    CrossAxisAlignment, DispatchEventResult, Element, EventHandler, Fill as ElementFill, Flex,
    Hoverable, MainAxisAlignment, MainAxisSize, MouseStateHandle, NewScrollable, Padding,
    ParentElement, Radius, ScrollbarWidth, Shrinkable, Text,
};
use hiveui::fonts::{Properties, Weight};
use hiveui::keymap::FixedBinding;
use hiveui::platform::Cursor;
use hiveui::text_layout::ClipConfig;
use hiveui::ui_components::components::{UiComponent, UiComponentStyles};
use hiveui::{AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle};

use crate::agents::review::{self, AgentChanges, AgentState, RunRecord};
use crate::modal::ModalAction;
use crate::view_components::action_button::{ActionButton, NakedTheme};

const PADDING_X: f32 = 24.;
const TITLE_FONT_SIZE: f32 = 16.;
const CLOSE_ICON_SIZE: f32 = 14.;
const BODY_MAX_HEIGHT: f32 = 460.;
/// How many overlapping file names to spell out before "+N more".
const OVERLAP_NAMES: usize = 2;

pub fn init(app: &mut AppContext) {
    use hiveui::keymap::macros::*;
    app.register_fixed_bindings(vec![FixedBinding::new(
        "escape",
        AgentReviewModalAction::Close,
        id!("AgentReviewModal"),
    )]);
}

pub enum AgentReviewModalEvent {
    Close,
    /// Open a tab in `cwd` running `command` (the agent's diff).
    OpenTab {
        cwd: PathBuf,
        title: String,
        command: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Diff,
    PullRequest,
    Merge,
    Discard,
}

#[derive(Clone, Copy, Debug)]
pub enum AgentReviewModalAction {
    Close,
    Refresh,
    Run { run: usize, agent: usize, op: Op },
}

/// One agent's changes: still loading, loaded, or failed to load.
enum Changes {
    Loading,
    Ready(AgentChanges),
    Failed(String),
}

struct RunView {
    record: RunRecord,
    changes: Vec<Changes>,
    /// Per agent: mouse states for the Diff, Pull request, Merge and Discard chips.
    chip_states: Vec<[MouseStateHandle; 4]>,
}

impl RunView {
    fn new(record: RunRecord) -> Self {
        let n = record.agents.len();
        Self {
            record,
            changes: (0..n).map(|_| Changes::Loading).collect(),
            chip_states: (0..n).map(|_| Default::default()).collect(),
        }
    }

    /// File path → indexes of the agents that changed it, for files more
    /// than one open agent changed.
    fn overlaps(&self) -> BTreeMap<String, Vec<usize>> {
        review::overlaps(
            self.changes
                .iter()
                .enumerate()
                .filter_map(|(i, c)| match c {
                    Changes::Ready(c) if self.record.agents[i].state == AgentState::Open => {
                        Some((i, c))
                    }
                    _ => None,
                }),
        )
    }
}

pub struct AgentReviewModal {
    repos: Vec<PathBuf>,
    runs: Vec<RunView>,
    /// The agent whose Discard was clicked once and waits for a second click.
    confirm_discard: Option<(usize, usize)>,
    /// Ignored files (like `.env`) the confirming Discard would also delete.
    discard_warning: Vec<String>,
    /// A merge or discard is running.
    busy: bool,
    /// The outcome of the last merge or discard: (is error, text).
    message: Option<(bool, String)>,
    scroll_state: ClippedScrollStateHandle,
    close_mouse_state: MouseStateHandle,
    refresh_button: ViewHandle<ActionButton>,
    done_button: ViewHandle<ActionButton>,
}

impl AgentReviewModal {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        Self {
            repos: Vec::new(),
            runs: Vec::new(),
            confirm_discard: None,
            discard_warning: Vec::new(),
            busy: false,
            message: None,
            scroll_state: Default::default(),
            close_mouse_state: Default::default(),
            refresh_button: ctx.add_view(|_| {
                ActionButton::new("Refresh", NakedTheme)
                    .on_click(|ctx| ctx.dispatch_typed_action(AgentReviewModalAction::Refresh))
            }),
            done_button: ctx.add_view(|_| {
                ActionButton::new("Done", NakedTheme)
                    .on_click(|ctx| ctx.dispatch_typed_action(AgentReviewModalAction::Close))
            }),
        }
    }

    /// Called each time the window opens, with the repos to look in.
    pub fn on_open(&mut self, repos: Vec<PathBuf>, ctx: &mut ViewContext<Self>) {
        self.repos = repos;
        self.message = None;
        self.reload(ctx);
    }

    /// Re-reads run records and recomputes every agent's changes.
    fn reload(&mut self, ctx: &mut ViewContext<Self>) {
        self.confirm_discard = None;
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        for repo in &self.repos {
            let Some(common) = review::git_common_dir(repo) else {
                continue;
            };
            if seen.insert(common.canonicalize().unwrap_or(common)) {
                records.extend(review::load_open_runs(repo));
            }
        }
        records.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        self.runs = records.into_iter().map(RunView::new).collect();

        for (run_index, run) in self.runs.iter().enumerate() {
            let base_sha = run.record.base_sha.clone();
            let id = run.record.id.clone();
            for (agent_index, agent) in run.record.agents.iter().enumerate() {
                if agent.state == AgentState::Discarded {
                    continue;
                }
                let worktree = agent.worktree.clone();
                let base_sha = base_sha.clone();
                let id = id.clone();
                ctx.spawn(
                    async move { review::ops::agent_changes(&worktree, &base_sha).await },
                    move |me, result, ctx| {
                        // Ignore results from before a reload.
                        let Some(run) = me.runs.get_mut(run_index).filter(|r| r.record.id == id)
                        else {
                            return;
                        };
                        if let Some(slot) = run.changes.get_mut(agent_index) {
                            *slot = match result {
                                Ok(changes) => Changes::Ready(changes),
                                Err(err) => Changes::Failed(err),
                            };
                        }
                        ctx.notify();
                    },
                );
            }
        }
        ctx.notify();
    }

    fn run_op(&mut self, run: usize, agent: usize, op: Op, ctx: &mut ViewContext<Self>) {
        if self.busy {
            return;
        }
        let Some(view) = self.runs.get(run) else {
            return;
        };
        let record = view.record.clone();
        let Some(entry) = record.agents.get(agent).cloned() else {
            return;
        };
        match op {
            Op::Diff => {
                self.confirm_discard = None;
                ctx.emit(AgentReviewModalEvent::OpenTab {
                    cwd: entry.worktree.clone(),
                    title: format!("diff {}", entry.branch),
                    command: review::diff_command(&record.base_sha),
                });
            }
            Op::Discard if self.confirm_discard != Some((run, agent)) => {
                self.confirm_discard = Some((run, agent));
                self.discard_warning.clear();
                ctx.notify();
                let worktree = entry.worktree.clone();
                ctx.spawn(
                    async move { review::ops::ignored_files(&worktree).await },
                    move |me, result, ctx| {
                        if me.confirm_discard == Some((run, agent)) {
                            me.discard_warning = result.unwrap_or_default();
                            ctx.notify();
                        }
                    },
                );
            }
            Op::PullRequest => {
                self.confirm_discard = None;
                let Some(command) = review::pull_request_command(&entry.branch, &record.base)
                else {
                    self.message = Some((
                        true,
                        format!("Can't open a pull request for {}", entry.branch),
                    ));
                    ctx.notify();
                    return;
                };
                self.busy = true;
                self.message = None;
                ctx.notify();
                ctx.spawn(
                    async move { review::ops::commit_pending(&record, agent).await },
                    move |me, result, ctx| {
                        me.busy = false;
                        match result {
                            Ok(()) => ctx.emit(AgentReviewModalEvent::OpenTab {
                                cwd: entry.worktree.clone(),
                                title: format!("PR {}", entry.branch),
                                command: command.clone(),
                            }),
                            Err(err) => {
                                me.message = Some((true, err));
                                ctx.notify();
                            }
                        }
                    },
                );
            }
            Op::Merge | Op::Discard => {
                self.confirm_discard = None;
                self.busy = true;
                self.message = None;
                ctx.notify();
                ctx.spawn(
                    async move {
                        if op == Op::Merge {
                            review::ops::merge_agent(record, agent).await
                        } else {
                            review::ops::discard_agent(record, agent).await
                        }
                    },
                    |me, result, ctx| {
                        me.busy = false;
                        me.message = Some(match result {
                            Ok(text) => (false, text),
                            Err(text) => (true, text),
                        });
                        me.reload(ctx);
                    },
                );
            }
        }
    }

    fn render_header(&self, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        let title = Text::new_inline(
            "Review agent work".to_string(),
            appearance.ui_font_family(),
            TITLE_FONT_SIZE,
        )
        .with_color(theme.active_ui_text_color().into())
        .with_style(Properties::default().weight(Weight::Semibold))
        .finish();

        let close_icon = ConstrainedBox::new(
            Icon::X
                .to_hiveui_icon(theme.sub_text_color(theme.background()))
                .finish(),
        )
        .with_width(CLOSE_ICON_SIZE)
        .with_height(CLOSE_ICON_SIZE)
        .finish();
        let close = Hoverable::new(self.close_mouse_state.clone(), move |_| close_icon)
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(ModalAction::Close))
            .with_cursor(Cursor::PointingHand)
            .finish();

        Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_child(Shrinkable::new(1., title).finish())
                .with_child(close)
                .finish(),
        )
        .with_padding(
            Padding::uniform(0.)
                .with_top(PADDING_X)
                .with_bottom(12.)
                .with_left(PADDING_X)
                .with_right(PADDING_X),
        )
        .finish()
    }

    fn text(
        text: String,
        size: f32,
        color: hiveui::color::ColorU,
        semibold: bool,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let mut text = Text::new_inline(text, appearance.ui_font_family(), size)
            .with_color(color)
            .with_clip(ClipConfig::ellipsis());
        if semibold {
            text = text.with_style(Properties::default().weight(Weight::Semibold));
        }
        text.finish()
    }

    fn render_empty(&self, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(4.)
            .with_child(Self::text(
                "No agent runs to review".to_string(),
                13.,
                theme.main_text_color(theme.background()).into(),
                false,
                appearance,
            ))
            .with_child(
                appearance
                    .ui_builder()
                    .wrappable_text(
                        "Start a New agent task with \"Give each agent its own worktree\" on. \
                         Each agent's work shows up here to compare and merge."
                            .to_string(),
                        true,
                    )
                    .with_style(UiComponentStyles {
                        font_size: Some(12.),
                        font_color: Some(theme.sub_text_color(theme.background()).into()),
                        font_family_id: Some(appearance.ui_font_family()),
                        ..Default::default()
                    })
                    .build()
                    .finish(),
            )
            .finish()
    }

    fn render_run(
        &self,
        run_index: usize,
        run: &RunView,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let record = &run.record;
        let repo_name = record
            .repo
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| record.repo.display().to_string());
        let meta = format!(
            "{repo_name} · from {} @ {} · {}",
            record.base,
            record.short_base_sha(),
            review::age_label(record.created_at, review::now_secs())
        );
        let task = record.task.split_whitespace().collect::<Vec<_>>().join(" ");

        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(Self::text(
                if task.is_empty() {
                    "Untitled task".to_string()
                } else {
                    task
                },
                14.,
                theme.main_text_color(theme.background()).into(),
                true,
                appearance,
            ))
            .with_child(
                Container::new(Self::text(
                    meta,
                    12.,
                    theme.sub_text_color(theme.background()).into(),
                    false,
                    appearance,
                ))
                .with_margin_top(4.)
                .with_margin_bottom(8.)
                .finish(),
            );

        let overlaps = run.overlaps();
        for (agent_index, agent) in record.agents.iter().enumerate() {
            if agent.state == AgentState::Discarded {
                continue;
            }
            column.add_child(self.render_agent(run_index, agent_index, run, &overlaps, appearance));
        }
        column.finish()
    }

    fn render_agent(
        &self,
        run_index: usize,
        agent_index: usize,
        run: &RunView,
        overlaps: &BTreeMap<String, Vec<usize>>,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let agent = &run.record.agents[agent_index];
        let primary: hiveui::color::ColorU = theme.main_text_color(theme.background()).into();
        let secondary: hiveui::color::ColorU = theme.sub_text_color(theme.background()).into();

        let detail = match (&agent.state, &run.changes[agent_index]) {
            (AgentState::Merged, _) => format!("{} · merged into {}", agent.agent, run.record.base),
            (_, Changes::Loading) => format!("{} · counting changes…", agent.agent),
            (_, Changes::Ready(changes)) => format!("{} · {}", agent.agent, changes.summary()),
            (_, Changes::Failed(err)) => format!("{} · {err}", agent.agent),
        };

        let mut info = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(2.)
            .with_child(Self::text(
                agent.branch.clone(),
                13.,
                primary,
                false,
                appearance,
            ))
            .with_child(Self::text(detail, 12., secondary, false, appearance));

        if agent.state == AgentState::Open {
            let shared: Vec<(&String, Vec<&str>)> = overlaps
                .iter()
                .filter(|(_, agents)| agents.contains(&agent_index))
                .map(|(path, agents)| {
                    let others = agents
                        .iter()
                        .filter(|&&i| i != agent_index)
                        .map(|&i| run.record.agents[i].branch.as_str())
                        .collect();
                    (path, others)
                })
                .collect();
            if !shared.is_empty() {
                let names: Vec<&str> = shared
                    .iter()
                    .take(OVERLAP_NAMES)
                    .map(|(path, _)| path.as_str())
                    .collect();
                let more = shared.len().saturating_sub(OVERLAP_NAMES);
                let mut others: Vec<&str> =
                    shared.iter().flat_map(|(_, o)| o.iter().copied()).collect();
                others.sort_unstable();
                others.dedup();
                let mut line = format!(
                    "Also changed by {}: {}",
                    others.join(", "),
                    names.join(", ")
                );
                if more > 0 {
                    line.push_str(&format!(" +{more} more"));
                }
                info.add_child(Self::text(
                    line,
                    12.,
                    theme.ui_warning_color(),
                    false,
                    appearance,
                ));
            }
        }

        if self.confirm_discard == Some((run_index, agent_index))
            && !self.discard_warning.is_empty()
        {
            let shown: Vec<&str> = self
                .discard_warning
                .iter()
                .take(OVERLAP_NAMES)
                .map(String::as_str)
                .collect();
            let mut line = format!("Also deletes ignored files: {}", shown.join(", "));
            let more = self.discard_warning.len().saturating_sub(OVERLAP_NAMES);
            if more > 0 {
                line.push_str(&format!(" +{more} more"));
            }
            info.add_child(Self::text(
                line,
                12.,
                theme.ui_error_color(),
                false,
                appearance,
            ));
        }

        let mut chips = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.);
        let states = &run.chip_states[agent_index];
        let ready = matches!(run.changes[agent_index], Changes::Ready(_));
        if ready {
            chips.add_child(self.chip(
                "Diff",
                false,
                states[0].clone(),
                run_index,
                agent_index,
                Op::Diff,
                appearance,
            ));
        }
        if agent.state == AgentState::Open && ready && !self.busy {
            chips.add_child(self.chip(
                "Pull request",
                false,
                states[1].clone(),
                run_index,
                agent_index,
                Op::PullRequest,
                appearance,
            ));
            chips.add_child(self.chip(
                "Merge",
                true,
                states[2].clone(),
                run_index,
                agent_index,
                Op::Merge,
                appearance,
            ));
        }
        if !self.busy {
            let confirming = self.confirm_discard == Some((run_index, agent_index));
            let label = match (confirming, agent.state) {
                (true, AgentState::Merged) => "Remove worktree?",
                (true, _) => "Discard its work?",
                (false, AgentState::Merged) => "Clean up",
                (false, _) => "Discard",
            };
            chips.add_child(self.chip(
                label,
                false,
                states[3].clone(),
                run_index,
                agent_index,
                Op::Discard,
                appearance,
            ));
        }

        Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(12.)
                .with_child(Shrinkable::new(1., info.finish()).finish())
                .with_child(chips.finish())
                .finish(),
        )
        .with_padding(Padding::default().with_vertical(8.))
        .with_border(Border::top(1.).with_border_fill(theme.outline()))
        .finish()
    }

    #[allow(clippy::too_many_arguments)]
    fn chip(
        &self,
        label: &'static str,
        primary: bool,
        state: MouseStateHandle,
        run: usize,
        agent: usize,
        op: Op,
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
        let hover_background = internal_colors::fg_overlay_3(theme);
        let chip = Hoverable::new(state, move |mouse| {
            Container::new(
                Text::new_inline(label.to_owned(), font, 12.)
                    .with_color(text_color.into())
                    .with_style(Properties::default().weight(Weight::Medium))
                    .finish(),
            )
            .with_padding(Padding::default().with_horizontal(10.).with_vertical(4.))
            .with_corner_radius(CornerRadius::with_all(Radius::Pixels(6.)))
            .with_background(if mouse.is_hovered() && !primary {
                hover_background
            } else {
                background
            })
            .finish()
        })
        .with_cursor(Cursor::PointingHand)
        .finish();
        EventHandler::new(chip)
            .on_left_mouse_down(move |ctx, _, _| {
                ctx.dispatch_typed_action(AgentReviewModalAction::Run { run, agent, op });
                DispatchEventResult::StopPropagation
            })
            .finish()
    }
}

impl Entity for AgentReviewModal {
    type Event = AgentReviewModalEvent;
}

impl View for AgentReviewModal {
    fn ui_name() -> &'static str {
        "AgentReviewModal"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();

        let mut body = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(24.);
        if self.runs.is_empty() {
            body.add_child(self.render_empty(appearance));
        }
        for (index, run) in self.runs.iter().enumerate() {
            body.add_child(self.render_run(index, run, appearance));
        }

        let scroll = NewScrollable::vertical(
            SingleAxisConfig::Clipped {
                handle: self.scroll_state.clone(),
                child: Container::new(body.finish())
                    .with_padding(
                        Padding::uniform(0.)
                            .with_left(PADDING_X)
                            .with_right(PADDING_X)
                            .with_bottom(16.),
                    )
                    .finish(),
            },
            theme.nonactive_ui_detail().into(),
            theme.active_ui_detail().into(),
            ElementFill::None,
        )
        .with_vertical_scrollbar(ScrollableAppearance::new(ScrollbarWidth::Auto, true))
        .finish();
        let body = ConstrainedBox::new(scroll)
            .with_max_height(BODY_MAX_HEIGHT)
            .finish();

        let status: Box<dyn Element> = match (&self.message, self.busy) {
            (_, true) => Self::text(
                "Working…".to_string(),
                12.,
                theme.sub_text_color(theme.background()).into(),
                false,
                appearance,
            ),
            (Some((is_error, text)), false) => appearance
                .ui_builder()
                .wrappable_text(text.clone(), true)
                .with_style(UiComponentStyles {
                    font_size: Some(12.),
                    font_color: Some(if *is_error {
                        theme.ui_error_color()
                    } else {
                        theme.sub_text_color(theme.background()).into()
                    }),
                    font_family_id: Some(appearance.ui_font_family()),
                    ..Default::default()
                })
                .build()
                .finish(),
            (None, false) => Flex::row().finish(),
        };
        let footer = Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(12.)
                .with_child(Shrinkable::new(1., status).finish())
                .with_child(
                    Flex::row()
                        .with_spacing(8.)
                        .with_child(ChildView::new(&self.refresh_button).finish())
                        .with_child(ChildView::new(&self.done_button).finish())
                        .finish(),
                )
                .finish(),
        )
        .with_padding(
            Padding::uniform(12.)
                .with_left(PADDING_X)
                .with_right(PADDING_X),
        )
        .with_border(Border::top(1.).with_border_fill(theme.outline()))
        .finish();

        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(self.render_header(appearance))
            .with_child(body)
            .with_child(footer)
            .finish()
    }
}

impl TypedActionView for AgentReviewModal {
    type Action = AgentReviewModalAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match *action {
            AgentReviewModalAction::Close => ctx.emit(AgentReviewModalEvent::Close),
            AgentReviewModalAction::Refresh => {
                self.message = None;
                self.reload(ctx);
            }
            AgentReviewModalAction::Run { run, agent, op } => self.run_op(run, agent, op, ctx),
        }
    }
}
