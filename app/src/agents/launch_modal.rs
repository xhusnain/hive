//! "New agent task" modal: pick a repo and base branch, describe the task,
//! choose how many of each agent to run, and launch them, each in its own
//! git worktree and tab.

use std::collections::HashMap;
use std::path::PathBuf;

use hive_core::ui::Icon;
use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::color::internal_colors;
use hive_orchestrator::config::{DEFAULT_REVIEW_ROUNDS, MAX_WORKERS};
use hive_orchestrator::{Role, Team, TeamDef};
use hiveui::elements::{
    Border, ChildView, ConstrainedBox, Container, CornerRadius, CrossAxisAlignment, Element,
    Expanded, Flex, Hoverable, MainAxisAlignment, MainAxisSize, MouseStateHandle, Padding,
    ParentElement, Radius, Shrinkable, Text, Wrap,
};
use hiveui::fonts::{Properties, Weight};
use hiveui::keymap::FixedBinding;
use hiveui::platform::Cursor;
use hiveui::ui_components::checkbox::Checkbox;
use hiveui::ui_components::components::{Coords, UiComponent, UiComponentStyles};
use hiveui::{AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle};

use crate::agents::launch::{
    LaunchAgent, LaunchRequest, MAX_AGENTS_PER_KIND, MAX_AGENTS_PER_LAUNCH,
};
use crate::agents::orchestrator::TeamRequest;
use crate::ai::persisted_workspace::PersistedWorkspace;
use crate::editor::{EditorView, Event as EditorEvent, SingleLineEditorOptions, TextOptions};
use crate::modal::ModalAction;
use crate::settings::HiveAgentSettings;
use crate::tab_configs::branch_picker::BranchPicker;
use crate::tab_configs::repo_picker::{RepoPicker, RepoPickerEvent};
use crate::view_components::action_button::{
    ActionButton, ButtonSize, DisabledTheme, NakedTheme, PrimaryTheme,
};

const PADDING_X: f32 = 24.;
const SECTION_GAP: f32 = 16.;
const LABEL_GAP: f32 = 4.;
const TITLE_FONT_SIZE: f32 = 16.;
const CHECKBOX_SIZE: f32 = 16.;
const CLOSE_ICON_SIZE: f32 = 14.;
const COUNT_WIDTH: f32 = 24.;

pub fn init(app: &mut AppContext) {
    use hiveui::keymap::macros::*;
    app.register_fixed_bindings(vec![FixedBinding::new(
        "escape",
        AgentLaunchModalAction::Cancel,
        id!("AgentLaunchModal"),
    )]);
}

pub enum AgentLaunchModalEvent {
    Close,
    Launch(LaunchRequest),
    StartTeam(TeamRequest),
    /// "+ Add new repo..." in the repo picker; the workspace opens a folder
    /// picker and calls [`AgentLaunchModal::on_new_repo_selected`].
    PickNewRepo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchMode {
    SideBySide,
    Team,
}

#[derive(Clone, Copy, Debug)]
pub enum AgentLaunchModalAction {
    Cancel,
    Launch,
    ToggleWorktrees,
    Increment(usize),
    Decrement(usize),
    SetMode(LaunchMode),
    PickTeam(usize),
    SetLead(usize),
    SetReviewer(Option<usize>),
    SaveTeam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ChipKey {
    Mode(LaunchMode),
    Team(usize),
    Lead(usize),
    Reviewer(Option<usize>),
}

pub struct AgentLaunchModal {
    repo_picker: ViewHandle<RepoPicker>,
    branch_picker: ViewHandle<BranchPicker>,
    task_editor: ViewHandle<EditorView>,
    mode: LaunchMode,
    agents: Vec<LaunchAgent>,
    counts: Vec<u8>,
    worker_counts: Vec<u8>,
    lead: usize,
    reviewer: Option<usize>,
    teams: Vec<TeamDef>,
    team: Option<usize>,
    config_problems: Vec<String>,
    team_name_editor: ViewHandle<EditorView>,
    save_team_button: ViewHandle<ActionButton>,
    team_notice: Option<String>,
    chip_states: HashMap<ChipKey, MouseStateHandle>,
    use_worktrees: bool,
    selected_repo: Option<String>,
    selected_branch: Option<String>,
    minus_buttons: Vec<ViewHandle<ActionButton>>,
    plus_buttons: Vec<ViewHandle<ActionButton>>,
    cancel_button: ViewHandle<ActionButton>,
    launch_button: ViewHandle<ActionButton>,
    launch_button_disabled: ViewHandle<ActionButton>,
    checkbox_mouse_state: MouseStateHandle,
    close_mouse_state: MouseStateHandle,
}

impl AgentLaunchModal {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        let repo_picker = Self::build_repo_picker(None, ctx);
        let branch_picker = Self::build_branch_picker(None, ctx);
        let task_editor = Self::build_task_editor(ctx);
        let team_name_editor = Self::build_team_name_editor(ctx);

        let cancel_button = ctx.add_view(|_| {
            ActionButton::new("Cancel", NakedTheme)
                .on_click(|ctx| ctx.dispatch_typed_action(AgentLaunchModalAction::Cancel))
        });
        let launch_button = ctx.add_view(|_| {
            ActionButton::new("Launch", PrimaryTheme)
                .on_click(|ctx| ctx.dispatch_typed_action(AgentLaunchModalAction::Launch))
        });
        let launch_button_disabled = ctx.add_view(|_| ActionButton::new("Launch", DisabledTheme));
        let save_team_button = ctx.add_view(|_| {
            ActionButton::new("Save team", NakedTheme)
                .with_size(ButtonSize::Small)
                .on_click(|ctx| ctx.dispatch_typed_action(AgentLaunchModalAction::SaveTeam))
        });

        let mut modal = Self {
            repo_picker,
            branch_picker,
            task_editor,
            mode: LaunchMode::SideBySide,
            agents: Vec::new(),
            counts: Vec::new(),
            worker_counts: Vec::new(),
            lead: 0,
            reviewer: None,
            teams: Vec::new(),
            team: None,
            config_problems: Vec::new(),
            team_name_editor,
            save_team_button,
            team_notice: None,
            chip_states: HashMap::new(),
            use_worktrees: *HiveAgentSettings::as_ref(ctx).worktree_per_agent,
            selected_repo: None,
            selected_branch: None,
            minus_buttons: Vec::new(),
            plus_buttons: Vec::new(),
            cancel_button,
            launch_button,
            launch_button_disabled,
            checkbox_mouse_state: Default::default(),
            close_mouse_state: Default::default(),
        };
        modal.reload_config(ctx);
        modal.refresh_launch_label(ctx);
        modal
    }

    fn reload_config(&mut self, ctx: &mut ViewContext<Self>) {
        let (config, problems) = LaunchAgent::config();
        let previous: Vec<(String, u8)> = self
            .agents
            .iter()
            .zip(self.counts.iter())
            .map(|(agent, count)| (agent.slug().to_owned(), *count))
            .collect();
        self.agents = config.agents.into_iter().map(LaunchAgent).collect();
        self.counts = self
            .agents
            .iter()
            .enumerate()
            .map(|(index, agent)| {
                previous
                    .iter()
                    .find(|(id, _)| id == agent.slug())
                    .map(|(_, count)| *count)
                    .unwrap_or(u8::from(index == 0 && previous.is_empty()))
            })
            .collect();
        self.teams = config.teams;
        self.config_problems = problems;
        let stepper = |icon: Icon, action: AgentLaunchModalAction, ctx: &mut ViewContext<Self>| {
            ctx.add_view(move |_| {
                ActionButton::new("", NakedTheme)
                    .with_icon(icon)
                    .with_size(ButtonSize::Small)
                    .on_click(move |ctx| ctx.dispatch_typed_action(action))
            })
        };
        self.minus_buttons = (0..self.agents.len())
            .map(|i| stepper(Icon::Minus, AgentLaunchModalAction::Decrement(i), ctx))
            .collect();
        self.plus_buttons = (0..self.agents.len())
            .map(|i| stepper(Icon::Plus, AgentLaunchModalAction::Increment(i), ctx))
            .collect();
        match self.team.filter(|i| *i < self.teams.len()) {
            Some(index) => self.pick_team(index),
            None if !self.teams.is_empty() => self.pick_team(0),
            None => {
                self.worker_counts = vec![0; self.agents.len()];
                self.lead = 0;
                self.reviewer = None;
            }
        }
    }

    fn agent_index(&self, id: &str) -> Option<usize> {
        self.agents.iter().position(|agent| agent.slug() == id)
    }

    fn pick_team(&mut self, index: usize) {
        let Some(team) = self.teams.get(index).cloned() else {
            return;
        };
        self.team = Some(index);
        self.lead = self.agent_index(&team.lead).unwrap_or(0);
        self.reviewer = team.reviewer.as_deref().and_then(|id| self.agent_index(id));
        self.worker_counts = vec![0; self.agents.len()];
        for worker in &team.workers {
            if let Some(i) = self.agent_index(worker) {
                self.worker_counts[i] = self.worker_counts[i].saturating_add(1);
            }
        }
    }

    fn workers_total(&self) -> usize {
        self.worker_counts.iter().map(|n| *n as usize).sum()
    }

    fn current_team_def(&self, name: String) -> Option<TeamDef> {
        let lead = self.agents.get(self.lead)?.slug().to_owned();
        let workers: Vec<String> = self
            .agents
            .iter()
            .zip(self.worker_counts.iter())
            .flat_map(|(agent, count)| {
                std::iter::repeat_n(agent.slug().to_owned(), *count as usize)
            })
            .collect();
        if workers.is_empty() {
            return None;
        }
        let review_rounds = self
            .team
            .and_then(|i| self.teams.get(i))
            .map(|t| t.review_rounds)
            .unwrap_or(DEFAULT_REVIEW_ROUNDS);
        Some(TeamDef {
            name,
            lead,
            workers,
            reviewer: self
                .reviewer
                .and_then(|i| self.agents.get(i))
                .map(|a| a.slug().to_owned()),
            review_rounds,
            builtin: false,
        })
    }

    fn team_matches_preset(&self) -> bool {
        let Some(preset) = self.team.and_then(|i| self.teams.get(i)) else {
            return false;
        };
        self.current_team_def(preset.name.clone())
            .is_some_and(|team| {
                team.lead == preset.lead && team.reviewer == preset.reviewer && {
                    let mut a = team.workers.clone();
                    let mut b = preset.workers.clone();
                    a.sort();
                    b.sort();
                    a == b
                }
            })
    }

    fn build_team_name_editor(ctx: &mut ViewContext<Self>) -> ViewHandle<EditorView> {
        let text = TextOptions::ui_font_size(Appearance::as_ref(ctx));
        let editor = ctx.add_typed_action_view(|ctx| {
            let mut editor = EditorView::single_line(
                SingleLineEditorOptions {
                    text,
                    ..Default::default()
                },
                ctx,
            );
            editor.set_placeholder_text("Name this team to save it", ctx);
            editor
        });
        ctx.subscribe_to_view(&editor, |me, _, event, ctx| match event {
            EditorEvent::Enter => me.save_team(ctx),
            EditorEvent::Escape => ctx.emit(AgentLaunchModalEvent::Close),
            EditorEvent::Edited(_) => ctx.notify(),
            _ => {}
        });
        editor
    }

    fn save_team(&mut self, ctx: &mut ViewContext<Self>) {
        let name = self
            .team_name_editor
            .as_ref(ctx)
            .buffer_text(ctx)
            .trim()
            .to_owned();
        if name.is_empty() {
            self.team_notice = Some("Type a name for the team first".to_owned());
            ctx.notify();
            return;
        }
        let Some(team) = self.current_team_def(name.clone()) else {
            self.team_notice = Some("Add at least one worker first".to_owned());
            ctx.notify();
            return;
        };
        let Some(dir) = LaunchAgent::config_dir() else {
            return;
        };
        match hive_orchestrator::config::save_team(&dir, &team) {
            Ok(()) => {
                self.team_name_editor
                    .update(ctx, |e, ctx| e.clear_buffer_and_reset_undo_stack(ctx));
                self.reload_config(ctx);
                if let Some(index) = self.teams.iter().position(|t| t.name == name) {
                    self.pick_team(index);
                }
                self.team_notice = Some(format!("Saved '{name}' to agents.toml"));
            }
            Err(error) => self.team_notice = Some(error),
        }
        ctx.notify();
    }

    fn chip_state(&self, key: ChipKey) -> MouseStateHandle {
        self.chip_states.get(&key).cloned().unwrap_or_default()
    }

    fn ensure_chip_states(&mut self) {
        let mut keys = vec![
            ChipKey::Mode(LaunchMode::SideBySide),
            ChipKey::Mode(LaunchMode::Team),
            ChipKey::Reviewer(None),
        ];
        keys.extend((0..self.teams.len()).map(ChipKey::Team));
        keys.extend((0..self.agents.len()).map(ChipKey::Lead));
        keys.extend((0..self.agents.len()).map(|i| ChipKey::Reviewer(Some(i))));
        for key in keys {
            self.chip_states.entry(key).or_default();
        }
    }

    fn build_repo_picker(
        default: Option<String>,
        ctx: &mut ViewContext<Self>,
    ) -> ViewHandle<RepoPicker> {
        let picker = ctx.add_typed_action_view(|ctx| RepoPicker::new(default, ctx));
        ctx.subscribe_to_view(&picker, |me, _, event, ctx| match event {
            RepoPickerEvent::Selected(value) => {
                me.selected_repo = Some(value.clone());
                me.selected_branch = None;
                me.branch_picker.update(ctx, |picker, ctx| {
                    picker.refetch_branches(PathBuf::from(value.as_str()), ctx);
                });
                ctx.notify();
            }
            RepoPickerEvent::RequestAddRepo => ctx.emit(AgentLaunchModalEvent::PickNewRepo),
        });
        picker
    }

    fn build_branch_picker(
        cwd: Option<PathBuf>,
        ctx: &mut ViewContext<Self>,
    ) -> ViewHandle<BranchPicker> {
        let picker = ctx.add_typed_action_view(move |ctx| BranchPicker::new(cwd, None, ctx));
        ctx.subscribe_to_view(&picker, |me, _, value, ctx| {
            me.selected_branch = Some(value.clone());
            ctx.notify();
        });
        picker
    }

    fn build_task_editor(ctx: &mut ViewContext<Self>) -> ViewHandle<EditorView> {
        let text = TextOptions::ui_font_size(Appearance::as_ref(ctx));
        let editor = ctx.add_typed_action_view(|ctx| {
            let mut editor = EditorView::single_line(
                SingleLineEditorOptions {
                    text,
                    ..Default::default()
                },
                ctx,
            );
            editor.set_placeholder_text("What should the agents do?", ctx);
            editor
        });
        ctx.subscribe_to_view(&editor, |me, _, event, ctx| match event {
            EditorEvent::Enter => me.try_launch(ctx),
            EditorEvent::Escape => ctx.emit(AgentLaunchModalEvent::Close),
            EditorEvent::Edited(_) => ctx.notify(),
            _ => {}
        });
        editor
    }

    /// Called by the workspace before showing the modal.
    pub fn on_open(&mut self, cwd: Option<PathBuf>, mode: LaunchMode, ctx: &mut ViewContext<Self>) {
        self.mode = mode;
        self.team_notice = None;
        self.reload_config(ctx);
        self.ensure_chip_states();
        self.refresh_launch_label(ctx);
        self.selected_repo = None;
        self.selected_branch = None;
        // Each task starts from the default set on the Agents settings page.
        self.use_worktrees = *HiveAgentSettings::as_ref(ctx).worktree_per_agent;
        self.task_editor
            .update(ctx, |e, ctx| e.clear_buffer_and_reset_undo_stack(ctx));

        let cwd = cwd.or_else(|| {
            PersistedWorkspace::as_ref(ctx)
                .workspaces()
                .next()
                .map(|ws| ws.path.clone())
        });
        let default_repo = cwd.as_ref().map(|p| p.to_string_lossy().to_string());
        self.repo_picker = Self::build_repo_picker(default_repo, ctx);
        self.branch_picker = Self::build_branch_picker(cwd, ctx);

        ctx.focus(&self.task_editor);
        ctx.notify();
    }

    /// Called by the workspace after the user adds a repo with the folder picker.
    pub fn on_new_repo_selected(&mut self, path: PathBuf, ctx: &mut ViewContext<Self>) {
        self.selected_repo = Some(path.to_string_lossy().to_string());
        self.repo_picker.update(ctx, |picker, ctx| {
            picker.refresh_and_select(path.clone(), ctx);
        });
        self.selected_branch = None;
        self.branch_picker
            .update(ctx, |picker, ctx| picker.refetch_branches(path, ctx));
        ctx.notify();
    }

    fn total(&self) -> usize {
        self.counts.iter().map(|n| *n as usize).sum()
    }

    fn repo(&self, app: &AppContext) -> Option<String> {
        self.selected_repo
            .clone()
            .or_else(|| self.repo_picker.as_ref(app).selected_value(app))
    }

    fn base(&self, app: &AppContext) -> Option<String> {
        self.selected_branch
            .clone()
            .or_else(|| self.branch_picker.as_ref(app).selected_value(app))
    }

    fn can_launch(&self, app: &AppContext) -> bool {
        let task = self.task_editor.as_ref(app).buffer_text(app);
        if task.trim().is_empty() || self.repo(app).is_none() {
            return false;
        }
        match self.mode {
            LaunchMode::SideBySide => {
                self.total() > 0 && (!self.use_worktrees || self.base(app).is_some())
            }
            LaunchMode::Team => self.workers_total() > 0 && self.base(app).is_some(),
        }
    }

    fn refresh_launch_label(&mut self, ctx: &mut ViewContext<Self>) {
        let label = match (self.mode, self.total(), self.workers_total()) {
            (LaunchMode::Team, _, 1) => "Start team with 1 worker".to_string(),
            (LaunchMode::Team, _, n) => format!("Start team with {n} workers"),
            (LaunchMode::SideBySide, 1, _) => "Launch 1 agent".to_string(),
            (LaunchMode::SideBySide, n, _) => format!("Launch {n} agents"),
        };
        for button in [&self.launch_button, &self.launch_button_disabled] {
            let label = label.clone();
            button.update(ctx, |b, ctx| b.set_label(label, ctx));
        }
    }

    fn try_launch(&mut self, ctx: &mut ViewContext<Self>) {
        if !self.can_launch(ctx) {
            return;
        }
        let (Some(repo), base) = (self.repo(ctx), self.base(ctx)) else {
            return;
        };
        let task_text = self
            .task_editor
            .as_ref(ctx)
            .buffer_text(ctx)
            .trim()
            .to_string();
        if self.mode == LaunchMode::Team {
            let name = if self.team_matches_preset() {
                self.team
                    .and_then(|i| self.teams.get(i))
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| "Custom team".to_owned())
            } else {
                "Custom team".to_owned()
            };
            let Some(def) = self.current_team_def(name) else {
                return;
            };
            let (config, _) = LaunchAgent::config();
            match Team::resolve(&def, &config) {
                Ok(team) => ctx.emit(AgentLaunchModalEvent::StartTeam(TeamRequest {
                    repo: PathBuf::from(repo),
                    base: base.unwrap_or_else(|| "HEAD".to_string()),
                    task: task_text,
                    team,
                })),
                Err(error) => {
                    self.team_notice = Some(error);
                    ctx.notify();
                }
            }
            return;
        }
        let request = LaunchRequest {
            repo: PathBuf::from(repo),
            base: base.unwrap_or_else(|| "HEAD".to_string()),
            task: self
                .task_editor
                .as_ref(ctx)
                .buffer_text(ctx)
                .trim()
                .to_string(),
            agents: self
                .agents
                .iter()
                .cloned()
                .zip(self.counts.iter().copied())
                .filter(|(_, n)| *n > 0)
                .collect(),
            use_worktrees: self.use_worktrees,
        };
        ctx.emit(AgentLaunchModalEvent::Launch(request));
    }

    fn label(text: &str, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        Container::new(
            Text::new_inline(
                text.to_string(),
                appearance.ui_font_family(),
                appearance.ui_font_size(),
            )
            .with_color(theme.sub_text_color(theme.background()).into())
            .finish(),
        )
        .with_margin_bottom(LABEL_GAP)
        .finish()
    }

    fn render_header(&self, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        let title = Text::new_inline(
            match self.mode {
                LaunchMode::SideBySide => "New agent task".to_string(),
                LaunchMode::Team => "New team task".to_string(),
            },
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
        let close =
            hiveui::elements::Hoverable::new(self.close_mouse_state.clone(), move |_| close_icon)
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

    fn render_agent_row(&self, index: usize, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        let agent = &self.agents[index];
        let count = match self.mode {
            LaunchMode::SideBySide => self.counts[index],
            LaunchMode::Team => self.worker_counts.get(index).copied().unwrap_or(0),
        };
        let text_color = if count > 0 {
            theme.main_text_color(theme.background())
        } else {
            theme.sub_text_color(theme.background())
        };
        let name = Text::new_inline(
            agent.display_name().to_string(),
            appearance.ui_font_family(),
            appearance.ui_font_size(),
        )
        .with_color(text_color.into())
        .finish();
        let count_text = ConstrainedBox::new(
            Text::new_inline(
                count.to_string(),
                appearance.ui_font_family(),
                appearance.ui_font_size(),
            )
            .with_color(text_color.into())
            .finish(),
        )
        .with_width(COUNT_WIDTH)
        .finish();

        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(4.)
            .with_child(Expanded::new(1., name).finish())
            .with_child(ChildView::new(&self.minus_buttons[index]).finish())
            .with_child(Container::new(count_text).with_padding_left(8.).finish())
            .with_child(ChildView::new(&self.plus_buttons[index]).finish())
            .finish()
    }

    fn chip(
        &self,
        key: ChipKey,
        label: String,
        selected: bool,
        action: AgentLaunchModalAction,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let font = appearance.ui_font_family();
        let text_color = if selected {
            theme.main_text_color(theme.accent())
        } else {
            theme.main_text_color(theme.background())
        };
        let background = if selected {
            theme.accent()
        } else {
            internal_colors::fg_overlay_2(theme)
        };
        let hover = internal_colors::fg_overlay_3(theme);
        Hoverable::new(self.chip_state(key), move |state| {
            Container::new(
                Text::new_inline(label.clone(), font, 13.)
                    .with_color(text_color.into())
                    .with_style(Properties::default().weight(Weight::Medium))
                    .finish(),
            )
            .with_padding(Padding::default().with_horizontal(10.).with_vertical(5.))
            .with_corner_radius(CornerRadius::with_all(Radius::Pixels(8.)))
            .with_background(if state.is_hovered() && !selected {
                hover
            } else {
                background
            })
            .finish()
        })
        .on_click(move |ctx, _, _| ctx.dispatch_typed_action(action))
        .with_cursor(Cursor::PointingHand)
        .finish()
    }

    fn chip_row(chips: Vec<Box<dyn Element>>) -> Box<dyn Element> {
        Wrap::row()
            .with_spacing(6.)
            .with_run_spacing(6.)
            .with_main_axis_alignment(MainAxisAlignment::Start)
            .with_main_axis_size(MainAxisSize::Min)
            .with_children(chips)
            .finish()
    }

    fn section(label: &str, child: Box<dyn Element>, appearance: &Appearance) -> Box<dyn Element> {
        Container::new(
            Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_child(Self::label(label, appearance))
                .with_child(child)
                .finish(),
        )
        .with_margin_top(SECTION_GAP)
        .finish()
    }

    fn note(text: String, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        Container::new(
            Text::new(text, appearance.ui_font_family(), 12.)
                .with_color(theme.sub_text_color(theme.background()).into())
                .finish(),
        )
        .with_margin_top(6.)
        .finish()
    }

    fn render_mode_switch(&self, appearance: &Appearance) -> Box<dyn Element> {
        Self::chip_row(vec![
            self.chip(
                ChipKey::Mode(LaunchMode::SideBySide),
                "Side by side".to_owned(),
                self.mode == LaunchMode::SideBySide,
                AgentLaunchModalAction::SetMode(LaunchMode::SideBySide),
                appearance,
            ),
            self.chip(
                ChipKey::Mode(LaunchMode::Team),
                "Team".to_owned(),
                self.mode == LaunchMode::Team,
                AgentLaunchModalAction::SetMode(LaunchMode::Team),
                appearance,
            ),
        ])
    }

    fn render_team(&self, body: &mut Flex, appearance: &Appearance) {
        if !self.teams.is_empty() {
            let matches = self.team_matches_preset();
            let chips = self
                .teams
                .iter()
                .enumerate()
                .map(|(index, team)| {
                    self.chip(
                        ChipKey::Team(index),
                        team.name.clone(),
                        matches && self.team == Some(index),
                        AgentLaunchModalAction::PickTeam(index),
                        appearance,
                    )
                })
                .collect();
            body.add_child(Self::section("Team", Self::chip_row(chips), appearance));
        }

        let leads = self
            .agents
            .iter()
            .enumerate()
            .filter(|(_, agent)| agent.0.can(Role::Lead))
            .map(|(index, agent)| {
                self.chip(
                    ChipKey::Lead(index),
                    agent.display_name().to_owned(),
                    self.lead == index,
                    AgentLaunchModalAction::SetLead(index),
                    appearance,
                )
            })
            .collect();
        body.add_child(Self::section(
            "Lead · splits the task and resolves merge conflicts",
            Self::chip_row(leads),
            appearance,
        ));

        let mut workers = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.);
        for (index, agent) in self.agents.iter().enumerate() {
            if agent.0.can(Role::Worker) {
                workers.add_child(self.render_agent_row(index, appearance));
            }
        }
        body.add_child(Self::section(
            "Workers · each does one part in its own worktree",
            workers.finish(),
            appearance,
        ));

        let mut reviewers = vec![self.chip(
            ChipKey::Reviewer(None),
            "No reviewer".to_owned(),
            self.reviewer.is_none(),
            AgentLaunchModalAction::SetReviewer(None),
            appearance,
        )];
        reviewers.extend(
            self.agents
                .iter()
                .enumerate()
                .filter(|(_, agent)| agent.0.can(Role::Reviewer))
                .map(|(index, agent)| {
                    self.chip(
                        ChipKey::Reviewer(Some(index)),
                        agent.display_name().to_owned(),
                        self.reviewer == Some(index),
                        AgentLaunchModalAction::SetReviewer(Some(index)),
                        appearance,
                    )
                }),
        );
        body.add_child(Self::section(
            "Reviewer · checks every part before it is merged",
            Self::chip_row(reviewers),
            appearance,
        ));

        let save_row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.)
            .with_child(
                Expanded::new(
                    1.,
                    appearance
                        .ui_builder()
                        .text_input(self.team_name_editor.clone())
                        .build()
                        .finish(),
                )
                .finish(),
            )
            .with_child(ChildView::new(&self.save_team_button).finish())
            .finish();
        body.add_child(
            Container::new(save_row)
                .with_margin_top(SECTION_GAP)
                .finish(),
        );
        if let Some(notice) = &self.team_notice {
            body.add_child(Self::note(notice.clone(), appearance));
        }
        body.add_child(Self::note(
            "The approved parts are merged on one team branch. You review it and merge it yourself."
                .to_owned(),
            appearance,
        ));
    }

    fn render_worktree_checkbox(&self, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        let label_color = theme.sub_text_color(theme.background());
        let zero = Coords::uniform(0.);
        let unchecked = UiComponentStyles {
            font_size: Some(CHECKBOX_SIZE),
            border_width: Some(1.),
            border_color: Some(label_color.into()),
            border_radius: Some(CornerRadius::with_all(Radius::Pixels(2.))),
            margin: Some(zero),
            ..Default::default()
        };
        let checked = UiComponentStyles {
            font_size: Some(CHECKBOX_SIZE),
            background: Some(theme.accent_button_color().into()),
            font_color: Some(theme.main_text_color(theme.accent_button_color()).into()),
            border_width: Some(1.),
            border_color: Some(theme.accent_button_color().into()),
            border_radius: Some(CornerRadius::with_all(Radius::Pixels(2.))),
            margin: Some(zero),
            ..Default::default()
        };
        let checkbox = Checkbox::new(
            self.checkbox_mouse_state.clone(),
            unchecked,
            None,
            Some(checked),
            None,
        )
        .check(self.use_worktrees)
        .build()
        .on_click(|ctx, _, _| ctx.dispatch_typed_action(AgentLaunchModalAction::ToggleWorktrees))
        .with_cursor(Cursor::PointingHand)
        .finish();

        Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.)
            .with_child(checkbox)
            .with_child(
                Text::new_inline(
                    "Give each agent its own worktree and branch".to_string(),
                    appearance.ui_font_family(),
                    appearance.ui_font_size(),
                )
                .with_color(label_color.into())
                .finish(),
            )
            .finish()
    }
}

impl Entity for AgentLaunchModal {
    type Event = AgentLaunchModalEvent;
}

impl View for AgentLaunchModal {
    fn ui_name() -> &'static str {
        "AgentLaunchModal"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let theme = appearance.theme();

        let mut body = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch);

        body.add_child(self.render_mode_switch(appearance));
        body.add_child(
            Container::new(Self::label("Task", appearance))
                .with_margin_top(SECTION_GAP)
                .finish(),
        );
        body.add_child(
            appearance
                .ui_builder()
                .text_input(self.task_editor.clone())
                .build()
                .finish(),
        );

        body.add_child(
            Container::new(Self::label("Repository", appearance))
                .with_margin_top(SECTION_GAP)
                .finish(),
        );
        body.add_child(ChildView::new(&self.repo_picker).finish());

        if self.use_worktrees || self.mode == LaunchMode::Team {
            body.add_child(
                Container::new(Self::label("Start from branch", appearance))
                    .with_margin_top(SECTION_GAP)
                    .finish(),
            );
            body.add_child(ChildView::new(&self.branch_picker).finish());
        }

        match self.mode {
            LaunchMode::SideBySide => {
                let mut agents = Flex::column()
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .with_spacing(2.);
                for index in 0..self.agents.len() {
                    agents.add_child(self.render_agent_row(index, appearance));
                }
                body.add_child(Self::section(
                    "Agents · each does the whole task",
                    agents.finish(),
                    appearance,
                ));
                body.add_child(
                    Container::new(self.render_worktree_checkbox(appearance))
                        .with_margin_top(SECTION_GAP)
                        .finish(),
                );
            }
            LaunchMode::Team => self.render_team(&mut body, appearance),
        }

        for problem in &self.config_problems {
            body.add_child(Self::note(problem.clone(), appearance));
        }

        let body = Container::new(body.finish())
            .with_padding(
                Padding::uniform(0.)
                    .with_left(PADDING_X)
                    .with_right(PADDING_X)
                    .with_bottom(SECTION_GAP),
            )
            .finish();

        let launch = if self.can_launch(app) {
            ChildView::new(&self.launch_button).finish()
        } else {
            ChildView::new(&self.launch_button_disabled).finish()
        };
        let footer = Container::new(
            Container::new(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_main_axis_alignment(MainAxisAlignment::End)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(8.)
                    .with_child(ChildView::new(&self.cancel_button).finish())
                    .with_child(launch)
                    .finish(),
            )
            .with_padding(
                Padding::uniform(12.)
                    .with_left(PADDING_X)
                    .with_right(PADDING_X),
            )
            .finish(),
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

impl TypedActionView for AgentLaunchModal {
    type Action = AgentLaunchModalAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match *action {
            AgentLaunchModalAction::Cancel => ctx.emit(AgentLaunchModalEvent::Close),
            AgentLaunchModalAction::Launch => self.try_launch(ctx),
            AgentLaunchModalAction::ToggleWorktrees => {
                self.use_worktrees = !self.use_worktrees;
                ctx.notify();
            }
            AgentLaunchModalAction::Increment(i) => {
                match self.mode {
                    LaunchMode::SideBySide => {
                        if self.counts[i] < MAX_AGENTS_PER_KIND
                            && self.total() < MAX_AGENTS_PER_LAUNCH
                        {
                            self.counts[i] += 1;
                        }
                    }
                    LaunchMode::Team => {
                        if self.worker_counts[i] < MAX_AGENTS_PER_KIND
                            && self.workers_total() < MAX_WORKERS
                        {
                            self.worker_counts[i] += 1;
                        }
                    }
                }
                self.refresh_launch_label(ctx);
                ctx.notify();
            }
            AgentLaunchModalAction::Decrement(i) => {
                let counts = match self.mode {
                    LaunchMode::SideBySide => &mut self.counts,
                    LaunchMode::Team => &mut self.worker_counts,
                };
                if counts[i] > 0 {
                    counts[i] -= 1;
                }
                self.refresh_launch_label(ctx);
                ctx.notify();
            }
            AgentLaunchModalAction::SetMode(mode) => {
                self.mode = mode;
                self.team_notice = None;
                self.refresh_launch_label(ctx);
                ctx.notify();
            }
            AgentLaunchModalAction::PickTeam(index) => {
                self.pick_team(index);
                self.team_notice = None;
                self.refresh_launch_label(ctx);
                ctx.notify();
            }
            AgentLaunchModalAction::SetLead(index) => {
                self.lead = index;
                ctx.notify();
            }
            AgentLaunchModalAction::SetReviewer(index) => {
                self.reviewer = index;
                ctx.notify();
            }
            AgentLaunchModalAction::SaveTeam => self.save_team(ctx),
        }
    }
}
