//! The Agents settings page: Hive's multi-agent orchestrator in one place.
//!
//! Starting agents on a task, how launched agents run (their own worktree,
//! surviving a quit), sharing a session with a teammate, and letting scripts
//! drive agents through the `hive agents` command.

use hive_core::ui::appearance::Appearance;
use hive_errors::report_if_error;
use hiveui::elements::{Element, MouseStateHandle};
use hiveui::ui_components::button::ButtonVariant;
use hiveui::ui_components::components::UiComponent;
use hiveui::ui_components::switch::SwitchStateHandle;
use hiveui::{AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle};
use settings::{Setting as _, ToggleableSetting as _};

use super::settings_page::{
    Category, LocalOnlyIconState, MatchData, PageTitle, PageType, SettingsPageMeta,
    SettingsPageViewHandle, SettingsWidget, render_body_item,
};
use super::{SettingsSection, ToggleState};
use hive_features::FeatureFlag;

use crate::settings::{HiveAgentSettings, LocalControlMode, LocalControlSettings};
use crate::workspace::WorkspaceAction;

#[derive(Clone, Debug, PartialEq)]
pub enum AgentsPageAction {
    ToggleWorktreePerAgent,
    ToggleKeepRunning,
    ToggleScripting,
    #[cfg(target_os = "macos")]
    InstallHiveCommand,
}

pub struct AgentsPageView {
    page: PageType<Self>,
    #[cfg(target_os = "macos")]
    installing_command: bool,
}

impl AgentsPageView {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        ctx.subscribe_to_model(&HiveAgentSettings::handle(ctx), |_, _, _, ctx| ctx.notify());
        // Scripting settings exist only in builds with `hive agents` support.
        let scripting_enabled = FeatureFlag::HiveControlCli.is_enabled();
        let mut scripting: Vec<Box<dyn SettingsWidget<View = Self>>> = Vec::new();
        if scripting_enabled {
            ctx.subscribe_to_model(&LocalControlSettings::handle(ctx), |_, _, _, ctx| {
                ctx.notify()
            });
            scripting.push(Box::new(ScriptingWidget::default()));
        }
        #[cfg(target_os = "macos")]
        scripting.push(Box::new(HiveCommandWidget::default()));

        let mut categories = vec![
            Category::new(
                "Task launcher",
                vec![
                    Box::new(NewTaskWidget::default()) as Box<dyn SettingsWidget<View = Self>>,
                    Box::new(WorktreeWidget::default()),
                ],
            ),
            Category::new(
                "Teams",
                vec![
                    Box::new(TeamWidget::default()) as Box<dyn SettingsWidget<View = Self>>,
                    Box::new(TeamFileWidget::default()),
                    Box::new(SwitcherWidget),
                ],
            ),
            Category::new(
                "Running agents",
                vec![
                    Box::new(KeepRunningWidget::default()) as Box<dyn SettingsWidget<View = Self>>,
                    Box::new(StatusInfoWidget),
                ],
            ),
            Category::new(
                "Sharing",
                vec![Box::new(ShareInfoWidget) as Box<dyn SettingsWidget<View = Self>>],
            ),
        ];
        if !scripting.is_empty() {
            categories.push(Category::new("Scripting", scripting));
        }

        Self {
            page: PageType::new_categorized(categories, Some(PageTitle::new("Agents"))),
            #[cfg(target_os = "macos")]
            installing_command: false,
        }
    }

    #[cfg(target_os = "macos")]
    fn install_hive_command(&mut self, ctx: &mut ViewContext<Self>) {
        use crate::view_components::DismissibleToast;
        use crate::workspace::{ToastStack, cli_install};
        if self.installing_command || cli_install::is_hive_command_installed() {
            return;
        }
        self.installing_command = true;
        ctx.notify();
        let window_id = ctx.window_id();
        ctx.spawn(
            async { cli_install::install_oz() },
            move |view, result, ctx| {
                view.installing_command = false;
                let toast = match result {
                Ok(()) => DismissibleToast::success(
                    "The hive command is installed. You can now run hive agents from any terminal."
                        .to_owned(),
                ),
                Err(error) => {
                    DismissibleToast::error(format!("Couldn't install the hive command: {error}"))
                }
            };
                ToastStack::handle(ctx).update(ctx, |toasts, ctx| {
                    toasts.add_ephemeral_toast(toast, window_id, ctx);
                });
                ctx.notify();
            },
        );
    }
}

impl Entity for AgentsPageView {
    type Event = ();
}

impl TypedActionView for AgentsPageView {
    type Action = AgentsPageAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match action {
            AgentsPageAction::ToggleWorktreePerAgent => {
                HiveAgentSettings::handle(ctx).update(ctx, |settings, ctx| {
                    report_if_error!(settings.worktree_per_agent.toggle_and_save_value(ctx));
                });
            }
            AgentsPageAction::ToggleKeepRunning => {
                HiveAgentSettings::handle(ctx).update(ctx, |settings, ctx| {
                    report_if_error!(
                        settings
                            .keep_agents_running_after_quit
                            .toggle_and_save_value(ctx)
                    );
                });
            }
            AgentsPageAction::ToggleScripting => {
                let next = match LocalControlSettings::as_ref(ctx).mode() {
                    LocalControlMode::Enabled => LocalControlMode::Disabled,
                    LocalControlMode::Disabled => LocalControlMode::Enabled,
                };
                LocalControlSettings::handle(ctx).update(ctx, |settings, ctx| {
                    report_if_error!(settings.local_control_mode.set_value(next, ctx));
                });
            }
            #[cfg(target_os = "macos")]
            AgentsPageAction::InstallHiveCommand => self.install_hive_command(ctx),
        }
        ctx.notify();
    }
}

impl View for AgentsPageView {
    fn ui_name() -> &'static str {
        "AgentsSettingsPage"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        self.page.render(self, app)
    }
}

impl SettingsPageMeta for AgentsPageView {
    fn section() -> SettingsSection {
        SettingsSection::Agents
    }

    fn should_render(&self, _ctx: &AppContext) -> bool {
        true
    }

    fn update_filter(&mut self, query: &str, ctx: &mut ViewContext<Self>) -> MatchData {
        self.page.update_filter(query, ctx)
    }

    fn scroll_to_widget(&mut self, widget_id: &'static str) {
        self.page.scroll_to_widget(widget_id)
    }

    fn clear_highlighted_widget(&mut self) {
        self.page.clear_highlighted_widget();
    }
}

impl From<ViewHandle<AgentsPageView>> for SettingsPageViewHandle {
    fn from(view_handle: ViewHandle<AgentsPageView>) -> Self {
        SettingsPageViewHandle::Agents(view_handle)
    }
}

/// A switch bound to a boolean, dispatching `action` when clicked.
fn switch(
    appearance: &Appearance,
    state: &SwitchStateHandle,
    checked: bool,
    action: AgentsPageAction,
) -> Box<dyn Element> {
    appearance
        .ui_builder()
        .switch(state.clone())
        .check(checked)
        .build()
        .on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone()))
        .finish()
}

/// A row with a label, a description and `control` on the right.
fn row(
    appearance: &Appearance,
    label: &str,
    description: &str,
    control: Box<dyn Element>,
) -> Box<dyn Element> {
    render_body_item::<AgentsPageAction>(
        label.to_owned(),
        None,
        LocalOnlyIconState::Hidden,
        ToggleState::Enabled,
        appearance,
        control,
        Some(description.to_owned()),
    )
}

fn empty() -> Box<dyn Element> {
    hiveui::elements::Empty::new().finish()
}

#[derive(Default)]
struct NewTaskWidget {
    button: MouseStateHandle,
}

impl SettingsWidget for NewTaskWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "new agent task launcher start agents claude codex gemini orchestrator parallel"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        let button = appearance
            .ui_builder()
            .button(ButtonVariant::Accent, self.button.clone())
            .with_text_label("New agent task".to_owned())
            .build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(WorkspaceAction::OpenAgentLauncher))
            .finish();
        row(
            appearance,
            "Start agents on a task",
            "Run Claude Code, Codex or Gemini CLI side by side on one task, each in its own tab. \
             Shortcut: ⌘⌥N (Ctrl+Alt+N on Linux).",
            button,
        )
    }
}

#[derive(Default)]
struct TeamWidget {
    button: MouseStateHandle,
}

impl SettingsWidget for TeamWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "team orchestrate orchestrator lead worker reviewer split merge task board"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        let button = appearance
            .ui_builder()
            .button(ButtonVariant::Accent, self.button.clone())
            .with_text_label("Start a team".to_owned())
            .build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(WorkspaceAction::OpenTeamLauncher))
            .finish();
        row(
            appearance,
            "Run a task as a team",
            "A lead splits the task into parts, each worker does one part in its own worktree, \
             and a reviewer checks every part before it is merged on one team branch. Follow it \
             on the task board in the Agents panel. Shortcut: ⌘⌥K (Ctrl+Alt+K on Linux).",
            button,
        )
    }
}

#[derive(Default)]
struct TeamFileWidget {
    button: MouseStateHandle,
}

impl SettingsWidget for TeamFileWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "agents.toml custom agent command args aider team preset roles"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        let button = appearance
            .ui_builder()
            .button(ButtonVariant::Secondary, self.button.clone())
            .with_text_label("Edit agents.toml".to_owned())
            .build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(WorkspaceAction::OpenAgentsConfig))
            .finish();
        row(
            appearance,
            "Your agents and teams",
            "Add any CLI agent (its command, arguments and which roles it may take) and save team \
             presets in ~/.hive/agents.toml. Claude Code, Codex and Gemini CLI are built in.",
            button,
        )
    }
}

struct SwitcherWidget;

impl SettingsWidget for SwitcherWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "switch agent jump keyboard switcher find"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        row(
            appearance,
            "Switch between agents",
            "Press ⌘⌥A (Ctrl+Alt+A on Linux), type part of an agent's name, task or status, and \
             press Enter to jump to it.",
            empty(),
        )
    }
}

#[derive(Default)]
struct WorktreeWidget {
    switch: SwitchStateHandle,
}

impl SettingsWidget for WorktreeWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "worktree branch git ports env isolate agents"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let checked = *HiveAgentSettings::as_ref(app).worktree_per_agent;
        row(
            appearance,
            "Give each agent its own worktree",
            "Each agent works on its own git branch, with a copy of your .env files and its own \
             10 ports (PORT, HIVE_PORT_RANGE), so agents never edit the same files or clash on \
             dev servers. You can still change this for each task.",
            switch(
                appearance,
                &self.switch,
                checked,
                AgentsPageAction::ToggleWorktreePerAgent,
            ),
        )
    }
}

#[derive(Default)]
struct KeepRunningWidget {
    switch: SwitchStateHandle,
}

impl SettingsWidget for KeepRunningWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "keep agents running quit close restart background reattach"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let checked = *HiveAgentSettings::as_ref(app).keep_agents_running_after_quit;
        let description = if cfg!(unix) {
            "Agents from the task launcher keep working when you quit or update Hive, and come \
             back in their tabs when Hive opens. Closing an agent's tab still stops it."
        } else {
            "Not available on Windows yet."
        };
        row(
            appearance,
            "Keep agents running when Hive quits",
            description,
            switch(
                appearance,
                &self.switch,
                checked,
                AgentsPageAction::ToggleKeepRunning,
            ),
        )
    }
}

struct StatusInfoWidget;

impl SettingsWidget for StatusInfoWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "agent status panel needs input permission next agent shortcut"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        row(
            appearance,
            "Agent status",
            "Every tab shows what its agent is doing: working, waiting for permission, asking a \
             question or done. The Agents panel lists them all; ⌘⇧J (Ctrl+Shift+J) jumps to the \
             next agent that needs you.",
            empty(),
        )
    }
}

struct ShareInfoWidget;

impl SettingsWidget for ShareInfoWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "share teammate tailscale join watch session"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        row(
            appearance,
            "Share an agent with a teammate",
            "Run hive share in a Hive terminal to share your running agent (or hive share --shell \
             for a new shell) over Tailscale. Your teammate runs the hive join line it prints. They \
             can only watch unless you add --write.",
            empty(),
        )
    }
}

#[derive(Default)]
struct ScriptingWidget {
    switch: SwitchStateHandle,
}

impl SettingsWidget for ScriptingWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "scripting scripts hive agents command automation control"
    }

    fn render(
        &self,
        _: &AgentsPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let checked = LocalControlSettings::as_ref(app).mode() == LocalControlMode::Enabled;
        row(
            appearance,
            "Let scripts control agents",
            "Lets the hive agents command list, start and type into agents in this Hive. Only \
             your own user account can use it.",
            switch(
                appearance,
                &self.switch,
                checked,
                AgentsPageAction::ToggleScripting,
            ),
        )
    }
}

#[cfg(target_os = "macos")]
#[derive(Default)]
struct HiveCommandWidget {
    button: MouseStateHandle,
}

#[cfg(target_os = "macos")]
impl SettingsWidget for HiveCommandWidget {
    type View = AgentsPageView;

    fn search_terms(&self) -> &str {
        "install hive command terminal path cli"
    }

    fn render(
        &self,
        view: &AgentsPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        let installed = crate::workspace::cli_install::is_hive_command_installed();
        let label = if view.installing_command {
            "Installing…"
        } else if installed {
            "Installed"
        } else {
            "Install"
        };
        let mut button = appearance
            .ui_builder()
            .button(ButtonVariant::Secondary, self.button.clone())
            .with_text_label(label.to_owned());
        let disabled = view.installing_command || installed;
        if disabled {
            button = button.disabled();
        }
        let button = button.build();
        let button = if disabled {
            button.finish()
        } else {
            button
                .on_click(|ctx, _, _| {
                    ctx.dispatch_typed_action(AgentsPageAction::InstallHiveCommand)
                })
                .finish()
        };
        row(
            appearance,
            "The hive command outside Hive",
            "Hive terminals already have the hive command. Install it to use hive agents and \
             hive share from other terminals too.",
            button,
        )
    }
}
