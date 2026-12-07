use settings::macros::define_settings_group;
use settings::{SupportedPlatforms, SyncToCloud};

define_settings_group!(UpdateSettings, settings: [
   check_for_updates: CheckForUpdates {
       type: bool,
       default: true,
       supported_platforms: SupportedPlatforms::ALL,
       sync_to_cloud: SyncToCloud::Never,
       surface: settings::SettingSurfaces::GUI,
       private: false,
       toml_path: "general.check_for_updates",
       description: "Whether Hive checks GitHub once a day for a newer release and shows a banner when one is available. Nothing is downloaded or installed automatically.",
   },
]);
