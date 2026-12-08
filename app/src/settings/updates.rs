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
       description: "Whether Hive checks GitHub once a day for new changes to Hive and shows a banner when there are some. Nothing is downloaded or installed until you choose Update.",
   },
]);
