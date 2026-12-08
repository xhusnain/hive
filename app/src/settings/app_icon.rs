use ::settings::macros::define_settings_group;
use ::settings::{SupportedPlatforms, SyncToCloud};
use enum_iterator::Sequence;
use serde::{Deserialize, Serialize};

/// The app icon to use (mac-only).
///
/// Hive ships a single app icon, so only [`AppIcon::Default`] has an effect. The other variants
/// are kept so that existing settings files still parse; they are treated as the default.
#[derive(
    Default,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Serialize,
    Deserialize,
    Sequence,
    schemars::JsonSchema,
    settings_value::SettingsValue,
)]
#[schemars(
    description = "Unused: Hive has a single app icon.",
    rename_all = "snake_case"
)]
pub enum AppIcon {
    /// Current default: White glyph on blue/black gradient blackground, set in Dec 2024.
    #[default]
    #[schemars(description = "Default")]
    Default,
    #[schemars(description = "Aurora")]
    Aurora,
    #[schemars(description = "Classic 1")]
    Classic1,
    #[schemars(description = "Classic 2")]
    Classic2,
    #[schemars(description = "Classic 3")]
    Classic3,
    #[schemars(description = "Comets")]
    Comets,
    /// Cow icon, for Code on Hive launch.
    #[schemars(description = "Cow")]
    Cow,
    #[schemars(description = "Glass Sky")]
    GlassSky,
    #[schemars(description = "Glitch")]
    Glitch,
    /// White glyph on black background with blue/green glow on the side, set in Oct 2024 brand refresh.
    #[schemars(description = "Glow")]
    Glow,
    #[schemars(description = "Holographic")]
    Holographic,
    #[schemars(description = "Mono")]
    Mono,
    #[schemars(description = "Neon")]
    Neon,
    /// Blue/green glyph on black background.
    #[schemars(description = "Original")]
    Original,
    #[schemars(description = "Starburst")]
    Starburst,
    #[schemars(description = "Sticker")]
    Sticker,
    /// Previous default icon with solid blue background.
    #[schemars(description = "Hive 1")]
    HiveOne,
}

impl std::fmt::Display for AppIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = match &self {
            AppIcon::Default => "Default",
            AppIcon::Aurora => "Aurora",
            AppIcon::Classic1 => "Classic 1",
            AppIcon::Classic2 => "Classic 2",
            AppIcon::Classic3 => "Classic 3",
            AppIcon::Comets => "Comets",
            AppIcon::GlassSky => "Glass Sky",
            AppIcon::Glitch => "Glitch",
            AppIcon::Cow => "Cow",
            AppIcon::Glow => "Glow",
            AppIcon::Holographic => "Holographic",
            AppIcon::Mono => "Mono",
            AppIcon::Neon => "Neon",
            AppIcon::Original => "Original",
            AppIcon::Starburst => "Starburst",
            AppIcon::Sticker => "Sticker",
            AppIcon::HiveOne => "Hive 1",
        };
        write!(f, "{value}")
    }
}

define_settings_group!(AppIconSettings, settings: [
    app_icon: AppIconState {
        type: AppIcon,
        default: AppIcon::Default,
        supported_platforms: SupportedPlatforms::MAC,
        sync_to_cloud: SyncToCloud::Never,
        surface: settings::SettingSurfaces::GUI,
        private: false,
        storage_key: "AppIcon",
        toml_path: "appearance.icon.app_icon",
        description: "Unused: Hive has a single app icon.",
    },
    show_dock_icon: ShowDockIconState {
        type: bool,
        default: true,
        supported_platforms: SupportedPlatforms::MAC,
        sync_to_cloud: SyncToCloud::Never,
        surface: settings::SettingSurfaces::GUI,
        private: false,
        storage_key: "ShowDockIcon",
        toml_path: "appearance.icon.show_dock_icon",
        description: "Whether Hive is shown in the macOS Dock and Cmd-Tab switcher.",
    },
]);
