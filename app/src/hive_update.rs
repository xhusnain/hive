//! Tells the user when a newer Hive release is on GitHub.
//!
//! Hive has no auto-updater. Instead, when "Check for updates" is on, this
//! model asks the GitHub releases API for the latest release at startup and
//! then once a day. If that release is newer than the running build, the
//! workspace shows a banner with a download link. Nothing is downloaded or
//! installed automatically, and no user data is sent.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use warp_core::channel::ChannelState;
use warpui::r#async::{SpawnedFutureHandle, Timer};
use warpui::{Entity, ModelContext, SingletonEntity};

use crate::settings::UpdateSettings;

const REPO: &str = "xhusnain/hive";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// A release newer than the running build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableUpdate {
    /// The release tag, e.g. `v0.1.4`.
    pub tag: String,
    /// The release page with notes and every download.
    pub release_url: String,
    /// The direct download for this platform, or the release page when there
    /// is more than one sensible choice (Linux: .deb or AppImage).
    pub download_url: String,
}

pub enum HiveUpdateEvent {
    /// The available update changed (found, dismissed or cleared).
    Changed,
}

pub struct HiveUpdateModel {
    client: Arc<http_client::Client>,
    available: Option<AvailableUpdate>,
    /// The tag the user closed the banner for; that release is not shown again.
    dismissed_tag: Option<String>,
    poll: Option<SpawnedFutureHandle>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

impl HiveUpdateModel {
    pub fn new(ctx: &mut ModelContext<Self>) -> Self {
        let mut model = Self {
            client: Arc::new(http_client::Client::new_external()),
            available: None,
            dismissed_tag: None,
            poll: None,
        };

        ctx.subscribe_to_model(&UpdateSettings::handle(ctx), |me, _, _, ctx| {
            me.apply_setting(ctx);
        });
        model.apply_setting(ctx);
        model
    }

    /// The update to show, unless the user closed the banner for it.
    pub fn update_to_show(&self) -> Option<&AvailableUpdate> {
        self.available
            .as_ref()
            .filter(|update| self.dismissed_tag.as_deref() != Some(update.tag.as_str()))
    }

    /// Hides the banner for the current release until a newer one comes out.
    pub fn dismiss(&mut self, ctx: &mut ModelContext<Self>) {
        if let Some(update) = &self.available {
            self.dismissed_tag = Some(update.tag.clone());
            ctx.emit(HiveUpdateEvent::Changed);
        }
    }

    fn apply_setting(&mut self, ctx: &mut ModelContext<Self>) {
        let enabled = *UpdateSettings::as_ref(ctx).check_for_updates;
        match (enabled, self.poll.is_some()) {
            (true, false) => {
                self.check(ctx);
                self.schedule_next_check(ctx);
            }
            (false, true) => {
                if let Some(poll) = self.poll.take() {
                    poll.abort();
                }
                if self.available.take().is_some() {
                    ctx.emit(HiveUpdateEvent::Changed);
                }
            }
            _ => {}
        }
    }

    fn schedule_next_check(&mut self, ctx: &mut ModelContext<Self>) {
        self.poll = Some(ctx.spawn(
            async {
                Timer::after(CHECK_INTERVAL).await;
            },
            |me, _, ctx| {
                me.check(ctx);
                me.schedule_next_check(ctx);
            },
        ));
    }

    fn check(&mut self, ctx: &mut ModelContext<Self>) {
        // Development builds have no release tag, so there is nothing to compare.
        let Some(current) = ChannelState::app_version().and_then(parse_version) else {
            return;
        };

        let client = self.client.clone();
        ctx.spawn(
            async move { fetch_latest_release(&client).await },
            move |me, result, ctx| match result {
                Ok(release) => {
                    let newer = !release.draft
                        && !release.prerelease
                        && parse_version(&release.tag_name).is_some_and(|latest| latest > current);
                    let available = newer.then(|| AvailableUpdate {
                        download_url: download_url_for_platform(&release),
                        release_url: release.html_url,
                        tag: release.tag_name,
                    });
                    if let Some(update) = &available {
                        log::info!("Update available: {} ({})", update.tag, update.download_url);
                    }
                    if me.available != available {
                        me.available = available;
                        ctx.emit(HiveUpdateEvent::Changed);
                    }
                }
                // Offline or rate-limited: try again at the next check.
                Err(err) => log::info!("Update check failed: {err:#}"),
            },
        );
    }
}

impl Entity for HiveUpdateModel {
    type Event = HiveUpdateEvent;
}

impl SingletonEntity for HiveUpdateModel {}

async fn fetch_latest_release(client: &http_client::Client) -> anyhow::Result<GitHubRelease> {
    let user_agent = format!("Hive/{}", ChannelState::app_version().unwrap_or("dev"));
    let response = client
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    Ok(response.json::<GitHubRelease>().await?)
}

/// Parses `v1.2.3` or `1.2.3` into a comparable tuple. Anything else is `None`.
fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

/// The file names match the ones the release workflow publishes.
fn download_url_for_platform(release: &GitHubRelease) -> String {
    let file = if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            Some("Hive-macOS-apple-silicon.dmg")
        } else {
            Some("Hive-macOS-intel.dmg")
        }
    } else if cfg!(windows) {
        Some("Hive-windows-x64-setup.exe")
    } else {
        None
    };
    match file {
        Some(file) => format!(
            "https://github.com/{REPO}/releases/download/{}/{file}",
            release.tag_name
        ),
        None => release.html_url.clone(),
    }
}

#[cfg(test)]
#[path = "hive_update_tests.rs"]
mod tests;
