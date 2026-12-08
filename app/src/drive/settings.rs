use settings::macros::define_settings_group;
use settings::{RespectUserSyncSetting, SupportedPlatforms, SyncToCloud};
use hive_features::FeatureFlag;

use super::DriveSortOrder;

pub const HAS_AUTO_OPENED_WELCOME_FOLDER: &str = "HasAutoOpenedWelcomeFolder";

define_settings_group!(HiveDriveSettings, settings: [
    sorting_choice: HiveDriveSortingChoice {
        type: DriveSortOrder,
        default: DriveSortOrder::ByObjectType,
        supported_platforms: SupportedPlatforms::ALL,
        sync_to_cloud: SyncToCloud::Globally(RespectUserSyncSetting::Yes),
        surface: settings::SettingSurfaces::GUI,
        private: false,
        toml_path: "hive_drive.sorting_choice",
        description: "The sort order for items in Drive.",
    },
    sharing_onboarding_block_shown: HiveDriveSharingOnboardingBlockShown {
        type: bool,
        default: false,
        supported_platforms: SupportedPlatforms::ALL,
        sync_to_cloud: SyncToCloud::Globally(RespectUserSyncSetting::Yes),
        surface: settings::SettingSurfaces::GUI,
        private: true,
    },
    // Controls whether Hive Drive appears in the tools panel, command palette, and command search.
    enable_hive_drive: EnableHiveDrive {
        type: bool,
        default: true,
        supported_platforms: SupportedPlatforms::ALL,
        sync_to_cloud: SyncToCloud::Globally(RespectUserSyncSetting::Yes),
        surface: settings::SettingSurfaces::GUI,
        private: false,
        toml_path: "hive_drive.enabled",
        description: "Whether Drive is enabled.",
    },
]);

impl HiveDriveSettings {
    /// Returns whether Hive Drive is available for the current auth state.
    ///
    /// This is intentionally separate from the stored `enable_hive_drive`
    /// preference. Logged-out and anonymous users can retain their onboarding
    /// preference so Hive Drive appears automatically after signup, while the
    /// feature remains unavailable until then.
    pub fn is_hive_drive_available(app: &hiveui::AppContext) -> bool {
        use hiveui::SingletonEntity as _;
        !FeatureFlag::SkipFirebaseAnonymousUser.is_enabled()
            || !hive_server_auth::auth_state::AuthStateProvider::as_ref(app)
                .get()
                .is_anonymous_or_logged_out()
    }
    /// Returns whether Hive Drive should be considered enabled.
    /// Returns `false` when the user is anonymous or fully logged out,
    /// regardless of the user setting.
    pub fn is_hive_drive_enabled(app: &hiveui::AppContext) -> bool {
        use hiveui::SingletonEntity as _;
        *Self::as_ref(app).enable_hive_drive && Self::is_hive_drive_available(app)
    }
}
