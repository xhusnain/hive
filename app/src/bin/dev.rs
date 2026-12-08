// On Windows, we don't want to display a console window when the application is running in release
// builds. See https://doc.rust-lang.org/reference/runtime.html#the-windows_subsystem-attribute.
#![cfg_attr(feature = "release_bundle", windows_subsystem = "windows")]

use anyhow::Result;
use hive_core::channel::{Channel, ChannelState};
use hive_features::{DEBUG_FLAGS, DOGFOOD_FLAGS, PREVIEW_FLAGS};

// Simple wrapper around hive::run() for dev channel builds.
fn main() -> Result<()> {
    ChannelState::set(
        ChannelState::new(Channel::Dev, hive_channel_config::load_config!("dev"))
            .with_additional_features(DEBUG_FLAGS)
            .with_additional_features(DOGFOOD_FLAGS)
            .with_additional_features(PREVIEW_FLAGS),
    );

    hive::run()
}
