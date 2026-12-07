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

/// A coding agent CLI the launcher knows how to start with a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchAgent {
    Claude,
    Codex,
    Gemini,
}

impl LaunchAgent {
    pub const ALL: [LaunchAgent; 3] =
        [LaunchAgent::Claude, LaunchAgent::Codex, LaunchAgent::Gemini];

    pub fn display_name(self) -> &'static str {
        match self {
            LaunchAgent::Claude => "Claude Code",
            LaunchAgent::Codex => "Codex",
            LaunchAgent::Gemini => "Gemini CLI",
        }
    }

    /// Short lowercase name used in branch names and tab titles.
    pub fn slug(self) -> &'static str {
        match self {
            LaunchAgent::Claude => "claude",
            LaunchAgent::Codex => "codex",
            LaunchAgent::Gemini => "gemini",
        }
    }

    /// The executable and the arguments that come before the prompt.
    /// Each CLI starts an interactive session with the prompt as its first turn.
    fn argv_prefix(self) -> &'static [&'static str] {
        match self {
            LaunchAgent::Claude => &["claude"],
            LaunchAgent::Codex => &["codex"],
            LaunchAgent::Gemini => &["gemini", "-i"],
        }
    }

    /// The shell command that starts this agent on `task`.
    pub fn command(self, task: &str) -> String {
        let task = single_line(task);
        let mut parts: Vec<String> = self.argv_prefix().iter().map(|s| s.to_string()).collect();
        if !task.is_empty() {
            parts.push(quote_for_shell(&task));
        }
        parts.join(" ")
    }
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

impl LaunchRequest {
    pub fn total_agents(&self) -> usize {
        self.agents.iter().map(|(_, n)| *n as usize).sum()
    }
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

    for &(agent, count) in &request.agents {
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
                agent,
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

/// Collapses newlines and runs of whitespace so the command stays one line.
fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Quotes one argument for the user's shell.
#[cfg(not(windows))]
fn quote_for_shell(arg: &str) -> String {
    // POSIX single quotes; also valid in fish.
    shell_words::quote(arg).into_owned()
}

/// Quotes one argument for PowerShell, the default shell on Windows.
#[cfg(windows)]
fn quote_for_shell(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "''"))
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
    warp_util::git::run_git_command(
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
