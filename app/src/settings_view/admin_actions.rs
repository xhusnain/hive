use cloud_objects::ids::ServerId;
use hive_core::channel::ChannelState;
use hiveui::AppContext;

/// Shared admin panel actions and utilities for settings views
pub struct AdminActions;

impl AdminActions {
    /// Generate the admin panel URL for a given team
    pub fn admin_panel_link_for_team(team_uid: ServerId) -> String {
        format!("{}/admin/{}", ChannelState::server_root_url(), team_uid)
    }

    pub fn admin_panel_link_for_workspace() -> String {
        format!("{}/admin", ChannelState::server_root_url())
    }
    pub fn workspace_teams_admin_panel_link() -> String {
        format!("{}/admin/workspace/teams", ChannelState::server_root_url())
    }

    /// Open the admin panel for a specific team
    pub fn open_admin_panel(team_uid: ServerId, ctx: &mut AppContext) {
        let url = Self::admin_panel_link_for_team(team_uid);
        ctx.open_url(&url);
    }

    pub fn open_workspace_admin_panel(ctx: &mut AppContext) {
        let url = Self::admin_panel_link_for_workspace();
        ctx.open_url(&url);
    }

    /// Open the support email link
    pub fn contact_support(ctx: &mut AppContext) {
        ctx.open_url("https://github.com/xhusnain/hive/issues");
    }

    /// Open the contact sales page
    pub fn contact_sales(ctx: &mut AppContext) {
        ctx.open_url("https://github.com/xhusnain/hive#readme");
    }
}

#[cfg(test)]
#[path = "admin_actions_tests.rs"]
mod tests;
