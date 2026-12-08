//! What's new in Hive since this copy was built, and how to update.
//!
//! Hive is installed by building it from source with `install.sh`, which
//! stamps the build with its git commit (`HIVE_COMMIT`). This model asks
//! GitHub which commits on `main` came after that one and keeps the list for
//! the Updates settings page and the update banner. When "Check for updates"
//! is on it checks at startup and then once a day; the Updates page can
//! always check on demand. Updating runs the install command in a new tab.
//! Nothing is downloaded or installed until the user chooses Update, and no
//! user data is sent: only GitHub's public API is read.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use warpui::r#async::{SpawnedFutureHandle, Timer};
use warpui::{Entity, ModelContext, SingletonEntity};

use crate::settings::UpdateSettings;

const REPO: &str = "xhusnain/hive";
const BRANCH: &str = "main";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The most changes listed; GitHub returns up to 250 per comparison.
const MAX_LISTED: usize = 50;

/// The command that installs or updates Hive (see install.sh).
pub const INSTALL_COMMAND: &str =
    "curl -fsSL https://raw.githubusercontent.com/xhusnain/hive/main/install.sh | bash";

/// The commit this copy of Hive was built from, when the installer recorded it.
pub fn installed_commit() -> Option<&'static str> {
    option_env!("HIVE_COMMIT")
        .filter(|sha| sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit()))
}

/// One change on `main`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Short commit id.
    pub id: String,
    /// The first line of the commit message.
    pub title: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Not checked yet.
    NotChecked,
    Checking,
    /// This copy has every change on `main`.
    UpToDate,
    /// Changes on `main` that this copy doesn't have, newest first.
    /// `total` can be larger than `changes.len()`.
    Available {
        changes: Vec<Change>,
        total: usize,
    },
    /// This copy wasn't built by the installer, so it can't be compared;
    /// `recent` lists the latest changes on `main` instead.
    Unknown {
        recent: Vec<Change>,
    },
    Failed(String),
}

pub enum HiveUpdatesEvent {
    Changed,
}

pub struct HiveUpdatesModel {
    client: Arc<http_client::Client>,
    status: UpdateStatus,
    /// The newest change the user closed the banner for.
    dismissed: Option<String>,
    poll: Option<SpawnedFutureHandle>,
}

impl HiveUpdatesModel {
    pub fn new(ctx: &mut ModelContext<Self>) -> Self {
        let mut model = Self {
            client: Arc::new(http_client::Client::new_external()),
            status: UpdateStatus::NotChecked,
            dismissed: None,
            poll: None,
        };
        ctx.subscribe_to_model(&UpdateSettings::handle(ctx), |me, _, _, ctx| {
            me.apply_setting(ctx);
        });
        model.apply_setting(ctx);
        model
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    /// The number of new changes to announce in the banner, unless the user
    /// closed it for the newest of them.
    pub fn banner_count(&self) -> Option<usize> {
        match &self.status {
            UpdateStatus::Available { changes, total } => {
                let newest = changes.first().map(|change| change.id.as_str());
                (newest != self.dismissed.as_deref()).then_some(*total)
            }
            _ => None,
        }
    }

    /// Hides the banner until there is a newer change.
    pub fn dismiss_banner(&mut self, ctx: &mut ModelContext<Self>) {
        if let UpdateStatus::Available { changes, .. } = &self.status {
            self.dismissed = changes.first().map(|change| change.id.clone());
            ctx.emit(HiveUpdatesEvent::Changed);
        }
    }

    fn apply_setting(&mut self, ctx: &mut ModelContext<Self>) {
        let enabled = *UpdateSettings::as_ref(ctx).check_for_updates;
        match (enabled, self.poll.is_some()) {
            (true, false) => {
                self.check_now(ctx);
                self.schedule_next_check(ctx);
            }
            (false, true) => {
                if let Some(poll) = self.poll.take() {
                    poll.abort();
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
                me.check_now(ctx);
                me.schedule_next_check(ctx);
            },
        ));
    }

    /// Asks GitHub what changed since this copy was built.
    pub fn check_now(&mut self, ctx: &mut ModelContext<Self>) {
        if self.status == UpdateStatus::Checking {
            return;
        }
        self.status = UpdateStatus::Checking;
        ctx.emit(HiveUpdatesEvent::Changed);
        let client = self.client.clone();
        ctx.spawn(
            async move { fetch_status(&client, installed_commit()).await },
            |me, result, ctx| {
                me.status = match result {
                    Ok(status) => status,
                    Err(err) => {
                        log::info!("Update check failed: {err:#}");
                        UpdateStatus::Failed(
                            "Couldn't reach GitHub. Check your internet connection and try again."
                                .to_owned(),
                        )
                    }
                };
                ctx.emit(HiveUpdatesEvent::Changed);
            },
        );
    }
}

impl Entity for HiveUpdatesModel {
    type Event = HiveUpdatesEvent;
}

impl SingletonEntity for HiveUpdatesModel {}

#[derive(Deserialize)]
struct GitHubCommit {
    sha: String,
    html_url: String,
    commit: GitHubCommitDetail,
}

#[derive(Deserialize)]
struct GitHubCommitDetail {
    message: String,
    committer: Option<GitHubSignature>,
}

#[derive(Deserialize)]
struct GitHubSignature {
    date: Option<String>,
}

#[derive(Deserialize)]
struct GitHubComparison {
    #[serde(default)]
    ahead_by: usize,
    #[serde(default)]
    commits: Vec<GitHubCommit>,
}

fn to_change(commit: GitHubCommit) -> Change {
    Change {
        id: commit.sha.chars().take(7).collect(),
        title: commit
            .commit
            .message
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned(),
        date: commit
            .commit
            .committer
            .and_then(|signature| signature.date)
            .map(|date| date.chars().take(10).collect())
            .unwrap_or_default(),
        url: commit.html_url,
    }
}

/// Turns a comparison of `installed...main` into a status.
fn status_from_comparison(comparison: GitHubComparison) -> UpdateStatus {
    if comparison.ahead_by == 0 {
        return UpdateStatus::UpToDate;
    }
    // GitHub lists the comparison's commits oldest first.
    let changes: Vec<Change> = comparison
        .commits
        .into_iter()
        .rev()
        .take(MAX_LISTED)
        .map(to_change)
        .collect();
    UpdateStatus::Available {
        total: comparison.ahead_by.max(changes.len()),
        changes,
    }
}

async fn fetch_status(
    client: &http_client::Client,
    installed: Option<&str>,
) -> anyhow::Result<UpdateStatus> {
    let user_agent = format!("Hive/{}", installed.unwrap_or("dev"));
    let get = |url: String| {
        client
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", user_agent.clone())
            .timeout(REQUEST_TIMEOUT)
    };
    match installed {
        Some(sha) => {
            let comparison = get(format!(
                "https://api.github.com/repos/{REPO}/compare/{sha}...{BRANCH}"
            ))
            .send()
            .await?
            .error_for_status()?
            .json::<GitHubComparison>()
            .await?;
            Ok(status_from_comparison(comparison))
        }
        None => {
            let commits = get(format!(
                "https://api.github.com/repos/{REPO}/commits?sha={BRANCH}&per_page=15"
            ))
            .send()
            .await?
            .error_for_status()?
            .json::<Vec<GitHubCommit>>()
            .await?;
            Ok(UpdateStatus::Unknown {
                recent: commits.into_iter().map(to_change).collect(),
            })
        }
    }
}

#[cfg(test)]
#[path = "hive_updates_tests.rs"]
mod tests;
