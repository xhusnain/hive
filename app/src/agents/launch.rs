//! Launch logic for the agent task launcher: turns "run this task with
//! 2× Claude and 1× Codex" into one worktree and one tab per agent.
//!
//! Everything here is pure (except [`create_worktree`]) so it can be tested
//! without a UI.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The most agents one launch may start, across all kinds.
pub const MAX_AGENTS_PER_LAUNCH: usize = 8;
/// The most agents of one kind one launch may start.
pub const MAX_AGENTS_PER_KIND: u8 = 4;
/// Longest task slug used in a branch name.
const MAX_SLUG_CHARS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAgent(pub hive_orchestrator::AgentDef);

impl LaunchAgent {
    pub fn builtin(id: &str) -> LaunchAgent {
        hive_orchestrator::config::builtin_agents()
            .into_iter()
            .find(|agent| agent.id == id)
            .map(LaunchAgent)
            .expect("built-in agent")
    }

    pub fn claude() -> LaunchAgent {
        LaunchAgent::builtin("claude")
    }

    pub fn config_dir() -> Option<PathBuf> {
        hive_core::paths::hive_home_config_dir()
    }

    pub fn config() -> (hive_orchestrator::Config, Vec<String>) {
        match LaunchAgent::config_dir() {
            Some(dir) => hive_orchestrator::Config::load(&dir),
            None => (hive_orchestrator::Config::default(), Vec::new()),
        }
    }

    pub fn configured() -> Vec<LaunchAgent> {
        LaunchAgent::config()
            .0
            .agents
            .into_iter()
            .map(LaunchAgent)
            .collect()
    }

    pub fn find(id: &str) -> Option<LaunchAgent> {
        LaunchAgent::configured()
            .into_iter()
            .find(|agent| agent.slug().eq_ignore_ascii_case(id.trim()))
    }

    pub fn display_name(&self) -> &str {
        &self.0.name
    }

    pub fn slug(&self) -> &str {
        &self.0.id
    }

    pub fn command(&self, task: &str) -> String {
        self.0
            .argv(task)
            .iter()
            .enumerate()
            .map(|(index, arg)| {
                if index == 0 && is_plain_word(arg) {
                    arg.clone()
                } else {
                    quote_for_shell(arg)
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn is_plain_word(arg: &str) -> bool {
    !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// What the user asked for in the launcher.
#[derive(Clone, Debug)]
pub struct LaunchRequest {
    pub repo: PathBuf,
    /// Branch (or any commit-ish) the worktrees start from.
    pub base: String,
    pub task: String,
    /// How many of each agent to start. Zero counts are ignored.
    pub agents: Vec<(LaunchAgent, u8)>,
    /// Give each agent its own git worktree and branch. When false, every
    /// agent runs in `repo` itself.
    pub use_worktrees: bool,
}

/// One agent to start: where, under which branch, and with what command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSlot {
    pub agent: LaunchAgent,
    /// The new branch, when the slot gets its own worktree.
    pub branch: Option<String>,
    /// Directory the agent runs in (the worktree, or the repo itself).
    pub cwd: PathBuf,
    pub title: String,
    pub command: String,
}

/// Turns a request into slots. `existing_branches` keeps new branch names
/// unique; `worktree_path` maps a branch name to its worktree directory.
pub fn plan(
    request: &LaunchRequest,
    existing_branches: &HashSet<String>,
    worktree_path: impl Fn(&str) -> PathBuf,
) -> Vec<LaunchSlot> {
    let slug = task_slug(&request.task);
    let mut taken: HashSet<String> = existing_branches.clone();
    let mut slots = Vec::new();

    for (agent, count) in &request.agents {
        let count = *count;
        let count = count.min(MAX_AGENTS_PER_KIND);
        for i in 1..=count {
            if slots.len() >= MAX_AGENTS_PER_LAUNCH {
                return slots;
            }
            let stem = if count > 1 {
                format!("{slug}-{}-{i}", agent.slug())
            } else {
                format!("{slug}-{}", agent.slug())
            };
            let (branch, cwd) = if request.use_worktrees {
                let branch = unique_name(&stem, &taken, |name| worktree_path(name).exists());
                taken.insert(branch.clone());
                let cwd = worktree_path(&branch);
                (Some(branch), cwd)
            } else {
                (None, request.repo.clone())
            };
            let title = match &branch {
                Some(branch) => branch.clone(),
                None if count > 1 => format!("{} {i}", agent.slug()),
                None => agent.slug().to_string(),
            };
            slots.push(LaunchSlot {
                agent: agent.clone(),
                branch,
                cwd,
                title,
                command: agent.command(&request.task),
            });
        }
    }
    slots
}

/// A short, branch-safe slug from the first words of the task:
/// "Fix the login bug!" → "fix-the-login-bug". Falls back to "task".
pub fn task_slug(task: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for c in task.chars() {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                if slug.len() + 1 >= MAX_SLUG_CHARS {
                    break;
                }
                slug.push('-');
            }
            pending_dash = false;
            if slug.len() >= MAX_SLUG_CHARS {
                break;
            }
            slug.push(c.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if slug.is_empty() {
        "task".to_string()
    } else {
        slug
    }
}

/// `stem`, or `stem-2`, `stem-3`… — the first name not taken.
fn unique_name(stem: &str, taken: &HashSet<String>, also_taken: impl Fn(&str) -> bool) -> String {
    if !taken.contains(stem) && !also_taken(stem) {
        return stem.to_string();
    }
    (2..)
        .map(|n| format!("{stem}-{n}"))
        .find(|name| !taken.contains(name) && !also_taken(name))
        .expect("an unused name always exists")
}

/// Quotes one argument for the user's shell.
#[cfg(not(windows))]
pub fn quote_for_shell(arg: &str) -> String {
    // POSIX single quotes; also valid in fish.
    shell_words::quote(arg).into_owned()
}

/// Quotes one argument for PowerShell, the default shell on Windows.
#[cfg(windows)]
pub fn quote_for_shell(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "''"))
}

/// First port of the first agent's block; each agent gets [`PORT_BLOCK`]
/// ports from its base (4100–4109, 4110–4119, ...).
pub const PORT_RANGE_START: u16 = 4100;
/// Ports reserved for each agent.
pub const PORT_BLOCK: u16 = 10;
/// Blocks tried before giving up (4100–6099).
const PORT_BLOCKS_TRIED: u16 = 200;

/// Picks `count` port blocks whose ports are all free, by base port.
/// `is_free` checks one port. Returns fewer when not enough are free.
pub fn pick_port_blocks(count: usize, is_free: impl Fn(u16) -> bool) -> Vec<u16> {
    (0..PORT_BLOCKS_TRIED)
        .map(|i| PORT_RANGE_START + i * PORT_BLOCK)
        .filter(|base| (*base..*base + PORT_BLOCK).all(&is_free))
        .take(count)
        .collect()
}

/// Whether nothing listens on `port` on this machine.
#[cfg(not(target_family = "wasm"))]
pub fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Environment for one agent: its own ports, and where it runs.
pub fn agent_env(slot: &LaunchSlot, port_base: Option<u16>) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Some(base) = port_base {
        env.push(("PORT".to_owned(), base.to_string()));
        env.push(("HIVE_PORT_BASE".to_owned(), base.to_string()));
        env.push((
            "HIVE_PORT_RANGE".to_owned(),
            format!("{base}-{}", base + PORT_BLOCK - 1),
        ));
    }
    env.push(("HIVE_AGENT".to_owned(), slot.title.clone()));
    if let Some(branch) = &slot.branch {
        env.push(("HIVE_BRANCH".to_owned(), branch.clone()));
    }
    env.push(("HIVE_WORKTREE".to_owned(), slot.cwd.display().to_string()));
    env
}

/// `command` with `env` set for it, in the user's shell.
#[cfg(not(windows))]
pub fn command_with_env(command: &str, env: &[(String, String)]) -> String {
    if env.is_empty() {
        return command.to_owned();
    }
    // `KEY=value command` works in bash, zsh and fish 3.1+. Not `env KEY=value
    // command`: Hive recognises an agent by the command's first word, and
    // skips leading assignments but not `env`.
    let vars: Vec<String> = env
        .iter()
        .map(|(key, value)| format!("{key}={}", quote_for_shell(value)))
        .collect();
    format!("{} {command}", vars.join(" "))
}

/// `command` with `env` set for it, in PowerShell.
#[cfg(windows)]
pub fn command_with_env(command: &str, env: &[(String, String)]) -> String {
    let mut out: Vec<String> = env
        .iter()
        .map(|(key, value)| format!("$env:{key}={}", quote_for_shell(value)))
        .collect();
    out.push(command.to_owned());
    out.join("; ")
}

/// Whether `name` is a local settings file git doesn't copy into a new
/// worktree: `.env`, `.env.local`, `.envrc`, ...
pub fn is_env_file(name: &str) -> bool {
    name.starts_with(".env") && name != ".env.example" && !name.ends_with(".sample")
}

/// Copies local settings files (see [`is_env_file`]) from the repo root
/// into a new worktree, skipping ones the worktree already has (tracked
/// files). Returns the names copied.
pub fn copy_env_files(repo: &Path, worktree: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(repo) else {
        return Vec::new();
    };
    let mut copied = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        let target = worktree.join(&name);
        if is_file
            && is_env_file(&name)
            && !target.exists()
            && std::fs::copy(entry.path(), &target).is_ok()
        {
            copied.push(name);
        }
    }
    copied.sort();
    copied
}

/// Runs `git worktree add -b <branch> <path> <base>` in `repo`.
#[cfg(feature = "local_fs")]
pub async fn create_worktree(
    repo: &Path,
    base: &str,
    branch: &str,
    path: &Path,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Can't create {}: {e}", parent.display()))?;
    }
    let path_str = path.to_string_lossy();
    hive_util::git::run_git_command(
        repo,
        &["worktree", "add", "-b", branch, path_str.as_ref(), base],
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("git worktree add failed for {branch}: {e}"))
}

#[cfg(not(feature = "local_fs"))]
pub async fn create_worktree(
    _repo: &Path,
    _base: &str,
    _branch: &str,
    _path: &Path,
) -> Result<(), String> {
    Err("Worktrees need local file system support".to_string())
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
