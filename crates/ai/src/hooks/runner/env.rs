//! The environment a hook process runs in. It is built in two layers because two parties know the
//! inputs: the runner knows its host, the dispatcher knows the hook and the run. The dispatcher's
//! layer is applied second, and the protected names in it cannot be overridden by anything before
//! it. [`build_environment`] is the whole policy in one call.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::hooks::model::{HOOK_PROTOCOL_VERSION, HookFormat};

/// Variables Hive's own process may carry that a hook must not inherit: every Hive-owned
/// credential Hive reads from its own environment (the CLI API key, the workload token a cloud
/// run uses to fetch its secrets and git-host credentials, and the tracing token); the credentials
/// the server puts in a cloud agent's launch environment (a staging access token, the factory
/// definition repository's clone URL, which can embed a token, and the GitHub token issued for the
/// agent), because a factory's hooks get none of the run's credentials; and the session identity
/// and shell-bootstrap switches an enclosing Hive terminal exports to the shells it starts
/// (present when Hive itself was launched from inside a Hive tab). A Hive-owned credential Hive
/// learns to read from its environment belongs here; third-party keys a worker injected
/// (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) pass through, as they do to the agent's own shell.
pub const HOST_SCRUB_LIST: &[&str] = &[
    "HIVE_API_KEY",
    "HIVE_WORKLOAD_TOKEN",
    "HIVE_CLOUD_AGENT_OTLP_TOKEN",
    "HIVE_CLOUD_AGENT_OTLP_TOKEN_EXPIRES_AT",
    "HIVE_STAGING_IAP_BOOTSTRAP_JWT",
    "HIVE_FACTORY_REPO_CLONE_URL",
    "GITHUB_PERSONAL_ACCESS_TOKEN",
    "HIVE_IS_LOCAL_SHELL_SESSION",
    "HIVE_HONOR_PS1",
    "HIVE_USE_SSH_WRAPPER",
    "HIVE_SSH_REUSE_CONTROL_MASTER",
    "HIVE_SHELL_DEBUG_MODE",
    "HIVE_PROMPT_NODE_VERSION_ENABLED",
    "HIVE_PATH_APPEND",
    "HIVE_INITIAL_WORKING_DIR",
    "HIVE_INITIAL_HISTFILESIZE",
    "HIVE_INITIAL_HISTSIZE",
    "HIVE_TERMINAL_SESSION_UUID",
    "HIVE_FOCUS_URL",
    "HIVE_CLIENT_VERSION",
    "HIVE_CLI_AGENT_PROTOCOL_VERSION",
    "SSH_SOCKET_DIR",
];

/// Name prefixes removed from the host environment. `HIVE_METADATA_*` is where a worker injects
/// run metadata, which managed secrets can be stored under.
pub const HOST_SCRUB_PREFIXES: &[&str] = &["HIVE_METADATA_"];

/// Variables only Hive sets. They are removed from the host environment, dropped from the
/// hook-session environment, and written last, so a hook sees Hive's own value or nothing.
pub const PROTECTED_NAMES: &[&str] = &[
    "HIVE_PROJECT_DIR",
    "HIVE_VERSION",
    "HIVE_HOOK_PROTOCOL_VERSION",
    "HIVE_RUN_ID",
    "HIVE_USER_EMAIL",
    "HIVE_CODE_REMOTE",
    "CURSOR_PROJECT_DIR",
    "CURSOR_VERSION",
    "CURSOR_USER_EMAIL",
    "CURSOR_CODE_REMOTE",
    "CURSOR_TRANSCRIPT_PATH",
    "CLAUDE_PROJECT_DIR",
];

/// What the runner itself knows about the host it runs hooks on.
#[derive(Debug, Clone, Default)]
pub struct RunnerEnvironment {
    /// The runner's own process environment.
    pub variables: Vec<(OsString, OsString)>,
    /// The login shell `PATH` captured by the application, when it has one.
    pub login_path: Option<OsString>,
    /// The home directory to give the hook; when `None`, an inherited `HOME` is left alone.
    pub home: Option<PathBuf>,
    /// The stdin and stdout contract the runner speaks.
    pub protocol_version: u32,
}

/// Who the hook is and which run it belongs to.
#[derive(Debug, Clone)]
pub struct HookIdentity {
    /// The format of the hook's source. Vendor aliases follow it, not where the file lives.
    pub format: HookFormat,
    pub project_dir: PathBuf,
    pub hive_version: String,
    pub run_id: Option<String>,
    pub user_email: Option<String>,
    /// Whether the run's workspace is remote from the user's machine.
    pub remote: bool,
}

#[derive(Debug, Clone)]
pub struct EnvironmentInput {
    pub runner: RunnerEnvironment,
    /// Variables earlier hooks in this conversation asked to set for later ones.
    pub session_env: Vec<(String, String)>,
    pub hook: HookIdentity,
}

/// The complete environment for one hook process: the host layer, then the invocation layer.
pub fn build_environment(input: EnvironmentInput) -> Vec<(OsString, OsString)> {
    let mut variables = host_environment(&input.runner);
    for (name, value) in invocation_environment(&input.hook, &input.session_env) {
        set(&mut variables, name, value);
    }
    variables
}

/// The host layer: the runner's process environment without the scrubbed and protected names,
/// then `HOME`, `PATH`, and the protocol version.
pub fn host_environment(runner: &RunnerEnvironment) -> Vec<(OsString, OsString)> {
    let mut variables = runner
        .variables
        .iter()
        .filter(|(name, _)| !is_scrubbed(name) && !is_protected(name))
        .cloned()
        .collect::<Vec<_>>();
    let mut put = |name: &str, value: OsString| set(&mut variables, name.into(), value);
    if let Some(home) = &runner.home {
        put("HOME", home.clone().into_os_string());
    }
    if let Some(path) = &runner.login_path {
        put("PATH", path.clone());
    }
    put(
        "HIVE_HOOK_PROTOCOL_VERSION",
        runner.protocol_version.to_string().into(),
    );
    variables
}

/// The invocation layer: the hook-session variables, then the protected identity variables and
/// the format's aliases. A session variable with a protected or unusable name is dropped.
pub fn invocation_environment(
    hook: &HookIdentity,
    session_env: &[(String, String)],
) -> Vec<(OsString, OsString)> {
    let mut variables = Vec::new();
    let mut put = |name: &str, value: OsString| set(&mut variables, name.into(), value);
    for (name, value) in session_env {
        if is_protected(OsStr::new(name)) {
            log::warn!("hook-session variable {name} was ignored: Hive sets it");
            continue;
        }
        if !is_usable_name(name) || value.contains('\0') {
            log::warn!("hook-session variable {name:?} was ignored: not a valid variable");
            continue;
        }
        put(name, value.into());
    }

    let project_dir = hook.project_dir.clone().into_os_string();
    put("HIVE_PROJECT_DIR", project_dir.clone());
    put("HIVE_VERSION", hook.hive_version.clone().into());
    put(
        "HIVE_HOOK_PROTOCOL_VERSION",
        HOOK_PROTOCOL_VERSION.to_string().into(),
    );
    if let Some(run_id) = &hook.run_id {
        put("HIVE_RUN_ID", run_id.into());
    }
    if let Some(email) = &hook.user_email {
        put("HIVE_USER_EMAIL", email.into());
    }
    if hook.remote {
        put("HIVE_CODE_REMOTE", "true".into());
    }

    match hook.format {
        HookFormat::Cursor => {
            put("CURSOR_PROJECT_DIR", project_dir.clone());
            put("CURSOR_VERSION", hook.hive_version.clone().into());
            if let Some(email) = &hook.user_email {
                put("CURSOR_USER_EMAIL", email.into());
            }
            if hook.remote {
                put("CURSOR_CODE_REMOTE", "true".into());
            }
            put("CLAUDE_PROJECT_DIR", project_dir);
        }
    }
    variables
}

fn is_scrubbed(name: &OsStr) -> bool {
    HOST_SCRUB_LIST
        .iter()
        .any(|scrubbed| names_match(name, scrubbed))
        || HOST_SCRUB_PREFIXES
            .iter()
            .any(|prefix| name_has_prefix(name, prefix))
}

fn is_protected(name: &OsStr) -> bool {
    PROTECTED_NAMES
        .iter()
        .any(|protected| names_match(name, protected))
}

/// A name the operating system accepts for an environment variable.
fn is_usable_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('=') && !name.contains('\0')
}

/// Replaces any existing variable called `name`, so the list never holds a name twice and callers
/// do not depend on `Command::envs` keeping the last duplicate.
fn set(variables: &mut Vec<(OsString, OsString)>, name: OsString, value: OsString) {
    variables.retain(|(existing, _)| !names_match(existing, &name.to_string_lossy()));
    variables.push((name, value));
}

/// Variable names are case-insensitive on Windows and case-sensitive everywhere else.
fn names_match(name: &OsStr, other: &str) -> bool {
    if cfg!(windows) {
        name.to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(other))
    } else {
        name == other
    }
}

fn name_has_prefix(name: &OsStr, prefix: &str) -> bool {
    name.to_str().is_some_and(|name| {
        if cfg!(windows) {
            name.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        } else {
            name.starts_with(prefix)
        }
    })
}

#[cfg(test)]
#[path = "env_tests.rs"]
mod tests;
