//! Hive's local identity.
//!
//! Hive has no accounts and no sign-in. Each person is identified on their own
//! machine only: the display name comes from the operating-system account
//! (the full name, falling back to the login name), and the id is a random
//! UUID created once and stored in the local preferences.

use hive_core::user_preferences::GetUserPreferences;

use super::UserUid;
use super::anonymous_id::get_or_create_anonymous_id;
use super::user::{PrincipalType, User, UserMetadata};

/// Name shown when the operating system gives no usable name.
const FALLBACK_NAME: &str = "Developer";

/// Builds the local user for this machine.
pub fn local_user(ctx: &dyn GetUserPreferences) -> User {
    let id = get_or_create_anonymous_id(ctx);
    User {
        local_id: UserUid::new(&format!("local-{id}")),
        metadata: UserMetadata {
            email: String::new(),
            display_name: Some(system_display_name()),
            photo_url: None,
        },
        is_onboarded: true,
        needs_sso_link: false,
        anonymous_user_type: None,
        is_on_work_domain: false,
        linked_at: None,
        personal_object_limits: None,
        principal_type: PrincipalType::User,
        global_skills: Vec::new(),
    }
}

/// The name of the person using this machine, taken from the operating system.
pub fn system_display_name() -> String {
    full_name_from_os()
        .or_else(login_name_from_env)
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}

/// The full name from the account's passwd record (the first comma-separated
/// part of the GECOS field), e.g. "Jane Doe".
#[cfg(unix)]
fn full_name_from_os() -> Option<String> {
    let user = nix::unistd::User::from_uid(nix::unistd::getuid()).ok()??;
    let gecos = user.gecos.to_string_lossy().into_owned();
    let full_name = gecos.split(',').next().unwrap_or_default().trim();
    if !full_name.is_empty() {
        return Some(full_name.to_owned());
    }
    (!user.name.is_empty()).then_some(user.name)
}

#[cfg(not(unix))]
fn full_name_from_os() -> Option<String> {
    None
}

fn login_name_from_env() -> Option<String> {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .map(|name| name.trim().to_owned())
        .find(|name| !name.is_empty())
}

#[cfg(test)]
#[path = "local_user_tests.rs"]
mod tests;
