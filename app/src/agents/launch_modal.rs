//! "New agent task" modal: pick a repo and base branch, describe the task,
//! choose how many of each agent to run, and launch them, each in its own
//! git worktree and tab.

use std::path::PathBuf;

use hive_core::ui::Icon;
use hive_core::ui::appearance::Appearance;
use hiveui::elements::{
    Border, ChildView, ConstrainedBox, Container, CornerRadius, CrossAxisAlignment, Element,
    Expanded, Flex, MainAxisAlignment, MainAxisSize, MouseStateHandle, Padding, ParentElement,
    Radius, Shrinkable, Text,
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
    /// "+ Add new repo..." in the repo picker; the workspace opens a folder
    /// picker and calls [`AgentLaunchModal::on_new_repo_selected`].
    PickNewRepo,
}

#[derive(Clone, Copy, Debug)]
pub enum AgentLaunchModalAction {
    Cancel,
    Launch,
    ToggleWorktrees,
    Increment(usize),
    Decrement(usize),
}

pub struct AgentLaunchModal {
    repo_picker: ViewHandle<RepoPicker>,
    branch_picker: ViewHandle<BranchPicker>,
    task_editor: ViewHandle<EditorView>,
    /// How many of each [`LaunchAgent::ALL`] to start.
    counts: [u8; LaunchAgent::ALL.len()],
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

        let stepper = |icon: Icon, action: AgentLaunchModalAction, ctx: &mut ViewContext<Self>| {
            ctx.add_view(move |_| {
                ActionButton::new("", NakedTheme)
                    .with_icon(icon)
                    .with_size(ButtonSize::Small)
                    .on_click(move |ctx| ctx.dispatch_typed_action(action))
            })
        };
        let minus_buttons = (0..LaunchAgent::ALL.len())
            .map(|i| stepper(Icon::Minus, AgentLaunchModalAction::Decrement(i), ctx))
            .collect();
        let plus_buttons = (0..LaunchAgent::ALL.len())
            .map(|i| stepper(Icon::Plus, AgentLaunchModalAction::Increment(i), ctx))
            .collect();

        let cancel_button = ctx.add_view(|_| {
            ActionButton::new("Cancel", NakedTheme)
                .on_click(|ctx| ctx.dispatch_typed_action(AgentLaunchModalAction::Cancel))
        });
        let launch_button = ctx.add_view(|_| {
            ActionButton::new("Launch", PrimaryTheme)
                .on_click(|ctx| ctx.dispatch_typed_action(AgentLaunchModalAction::Launch))
        });
        let launch_button_disabled = ctx.add_view(|_| ActionButton::new("Launch", DisabledTheme));

        let mut modal = Self {
            repo_picker,
            branch_picker,
            task_editor,
            counts: [1, 0, 0],
            use_worktrees: *HiveAgentSettings::as_ref(ctx).worktree_per_agent,
            selected_repo: None,
            selected_branch: None,
            minus_buttons,
            plus_buttons,
            cancel_button,
            launch_button,
            launch_button_disabled,
            checkbox_mouse_state: Default::default(),
            close_mouse_state: Default::default(),
        };
        modal.refresh_launch_label(ctx);
        modal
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
    pub fn on_open(&mut self, cwd: Option<PathBuf>, ctx: &mut ViewContext<Self>) {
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
        self.total() > 0
            && !task.trim().is_empty()
            && self.repo(app).is_some()
            && (!self.use_worktrees || self.base(app).is_some())
    }

    fn refresh_launch_label(&mut self, ctx: &mut ViewContext<Self>) {
        let label = match self.total() {
            1 => "Launch 1 agent".to_string(),
            n => format!("Launch {n} agents"),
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
        let request = LaunchRequest {
            repo: PathBuf::from(repo),
            base: base.unwrap_or_else(|| "HEAD".to_string()),
            task: self
                .task_editor
                .as_ref(ctx)
                .buffer_text(ctx)
                .trim()
                .to_string(),
            agents: LaunchAgent::ALL
                .iter()
                .copied()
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
            "New agent task".to_string(),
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
        let agent = LaunchAgent::ALL[index];
        let count = self.counts[index];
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

        body.add_child(Self::label("Task", appearance));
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

        if self.use_worktrees {
            body.add_child(
                Container::new(Self::label("Start from branch", appearance))
                    .with_margin_top(SECTION_GAP)
                    .finish(),
            );
            body.add_child(ChildView::new(&self.branch_picker).finish());
        }

        body.add_child(
            Container::new(Self::label("Agents", appearance))
                .with_margin_top(SECTION_GAP)
                .finish(),
        );
        let mut agents = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.);
        for index in 0..LaunchAgent::ALL.len() {
            agents.add_child(self.render_agent_row(index, appearance));
        }
        body.add_child(agents.finish());

        body.add_child(
            Container::new(self.render_worktree_checkbox(appearance))
                .with_margin_top(SECTION_GAP)
                .finish(),
        );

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
                if self.counts[i] < MAX_AGENTS_PER_KIND && self.total() < MAX_AGENTS_PER_LAUNCH {
                    self.counts[i] += 1;
                    self.refresh_launch_label(ctx);
                    ctx.notify();
                }
            }
            AgentLaunchModalAction::Decrement(i) => {
                if self.counts[i] > 0 {
                    self.counts[i] -= 1;
                    self.refresh_launch_label(ctx);
                    ctx.notify();
                }
            }
        }
    }
}
