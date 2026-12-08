use settings::macros::define_settings_group;
use settings::{SupportedPlatforms, SyncToCloud};

define_settings_group!(HiveAgentSettings, settings: [
   keep_agents_running_after_quit: KeepAgentsRunningAfterQuit {
       type: bool,
       default: true,
       supported_platforms: SupportedPlatforms::ALL,
       sync_to_cloud: SyncToCloud::Never,
       surface: settings::SettingSurfaces::GUI,
       private: false,
       toml_path: "agents.keep_running_after_quit",
       description: "Whether agents started from the task launcher keep running when Hive quits, and come back in their tabs when it opens again (macOS and Linux).",
   },
   worktree_per_agent: WorktreePerAgent {
       type: bool,
       default: true,
       supported_platforms: SupportedPlatforms::ALL,
       sync_to_cloud: SyncToCloud::Never,
       surface: settings::SettingSurfaces::GUI,
       private: false,
       toml_path: "agents.worktree_per_agent",
       description: "Whether the task launcher gives each agent its own git worktree and branch by default.",
   },
]);
