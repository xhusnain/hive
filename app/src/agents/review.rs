//! Review and merge for agent runs: what each agent changed, which files more
//! than one agent touched, and merging or discarding an agent's worktree.
//!
//! A launch with worktrees saves a [`RunRecord`] under the repo's git folder
//! (`<git common dir>/hive-runs/<id>.json`), so it never shows up in commits.
//! The pure parts (records, parsing, overlap) are tested; the git operations
//! live in [`ops`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Folder inside the git common dir that holds run records.
const RUNS_DIR: &str = "hive-runs";
/// The most runs the review window lists per repo, newest first.
pub const MAX_RUNS_PER_REPO: usize = 5;

/// What happened to one agent's work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Open,
    Merged,
    Discarded,
}

/// One agent of a run: its branch and worktree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunAgent {
    /// Display name, e.g. "Claude Code".
    pub agent: String,
    pub branch: String,
    pub worktree: PathBuf,
    #[serde(default)]
    pub state: AgentState,
}

/// One launch: a task given to several agents, each on its own branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub task: String,
    /// The main checkout the run was launched from.
    pub repo: PathBuf,
    /// The branch (or commit-ish) the worktrees started from.
    pub base: String,
    /// The commit `base` pointed at when the run started; diffs compare to it.
    pub base_sha: String,
    /// Unix seconds.
    pub created_at: u64,
    pub agents: Vec<RunAgent>,
}

impl RunRecord {
    /// Whether any agent's work still waits for a decision.
    pub fn has_open_agents(&self) -> bool {
        self.agents.iter().any(|a| a.state == AgentState::Open)
    }

    pub fn short_base_sha(&self) -> &str {
        &self.base_sha[..self.base_sha.len().min(7)]
    }
}

/// A run id that sorts by time: `<unix secs>-<task slug>`.
pub fn run_id(created_at: u64, task: &str) -> String {
    format!("{created_at}-{}", crate::agents::launch::task_slug(task))
}

/// The commit message used when Merge commits an agent's uncommitted work.
pub fn commit_message(task: &str, agent: &str) -> String {
    let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut subject: String = task.chars().take(60).collect();
    if task.chars().count() > 60 {
        subject.push('…');
    }
    if subject.is_empty() {
        subject = "Agent work".to_string();
    }
    format!("{subject}\n\nWork by {agent}, committed by Hive's review window.")
}

/// The command a "View diff" tab runs in the agent's worktree: what's not
/// committed, then the full diff against the run's base commit.
pub fn diff_command(base_sha: &str) -> String {
    format!("git status --short && git diff {base_sha}")
}

/// Whether `name` is safe to put in a shell command unquoted.
fn is_plain_ref(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
}

/// The command a "Pull request" tab runs in the agent's worktree: push the
/// branch, then open a pull request with the GitHub CLI. It runs in a visible
/// tab so sign-in prompts and errors are shown. `None` for a branch name that
/// isn't safe to type into a shell.
pub fn pull_request_command(branch: &str, base: &str) -> Option<String> {
    if !is_plain_ref(branch) {
        return None;
    }
    let mut command = format!("git push -u origin {branch} && gh pr create --fill --head {branch}");
    if is_plain_ref(base) {
        command.push_str(&format!(" --base {base}"));
    }
    Some(command)
}

/// Ignored files (not folders) from `git ls-files --others --ignored
/// --exclude-standard --directory`: things like `.env` that Discard would
/// delete and git can't bring back. Folders such as `node_modules/` are left
/// out because they can be rebuilt.
pub fn ignored_files(output: &str) -> Vec<String> {
    parse_file_list(output)
        .into_iter()
        .filter(|path| !path.ends_with('/'))
        .collect()
}

/// The git common dir for `repo`, found without running git: `.git` itself
/// for a main checkout, or the folder `.git`'s `gitdir:` line points at (and
/// its `commondir`) for a linked worktree.
pub fn git_common_dir(repo: &Path) -> Option<PathBuf> {
    let dot_git = repo.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let contents = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = contents
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))?
        .trim();
    let gitdir = repo.join(gitdir);
    match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => Some(gitdir.join(common.trim())),
        Err(_) => Some(gitdir),
    }
}

fn runs_dir(repo: &Path) -> Option<PathBuf> {
    git_common_dir(repo).map(|dir| dir.join(RUNS_DIR))
}

/// Writes (or overwrites) a run record.
pub fn save_run(record: &RunRecord) -> Result<(), String> {
    let dir = runs_dir(&record.repo)
        .ok_or_else(|| format!("{} is not a git repository", record.repo.display()))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let json = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", record.id));
    std::fs::write(&path, json).map_err(|e| format!("Can't write {}: {e}", path.display()))
}

/// The newest runs of `repo` that still have open agents, newest first.
pub fn load_open_runs(repo: &Path) -> Vec<RunRecord> {
    let Some(dir) = runs_dir(repo) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut runs: Vec<RunRecord> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|json| serde_json::from_str::<RunRecord>(&json).ok())
        .filter(RunRecord::has_open_agents)
        .collect();
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    runs.truncate(MAX_RUNS_PER_REPO);
    runs
}

/// One changed file. Line counts are `None` for binary files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub insertions: Option<u32>,
    pub deletions: Option<u32>,
}

/// Everything one agent changed relative to the run's base commit, committed
/// or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChanges {
    /// Tracked files that differ from the base commit.
    pub files: Vec<FileChange>,
    /// New files git doesn't track yet (and doesn't ignore).
    pub untracked: Vec<String>,
}

impl AgentChanges {
    pub fn file_count(&self) -> usize {
        self.files.len() + self.untracked.len()
    }

    pub fn insertions(&self) -> u32 {
        self.files.iter().filter_map(|f| f.insertions).sum()
    }

    pub fn deletions(&self) -> u32 {
        self.files.iter().filter_map(|f| f.deletions).sum()
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .map(|f| f.path.as_str())
            .chain(self.untracked.iter().map(String::as_str))
    }

    /// "3 files · +40 −12", or "No changes".
    pub fn summary(&self) -> String {
        let files = self.file_count();
        if files == 0 {
            return "No changes".to_string();
        }
        format!(
            "{files} file{} · +{} −{}",
            if files == 1 { "" } else { "s" },
            self.insertions(),
            self.deletions()
        )
    }
}

/// Parses `git diff --numstat --no-renames` output.
pub fn parse_numstat(output: &str) -> Vec<FileChange> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let insertions = parts.next()?;
            let deletions = parts.next()?;
            let path = parts.next()?.trim();
            if path.is_empty() {
                return None;
            }
            Some(FileChange {
                path: path.to_string(),
                insertions: insertions.parse().ok(),
                deletions: deletions.parse().ok(),
            })
        })
        .collect()
}

/// Parses `git ls-files --others --exclude-standard` output.
pub fn parse_file_list(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Files changed by more than one agent: path → indexes of those agents.
pub fn overlaps<'a>(
    changes: impl IntoIterator<Item = (usize, &'a AgentChanges)>,
) -> BTreeMap<String, Vec<usize>> {
    let mut by_path: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, change) in changes {
        for path in change.paths() {
            let agents = by_path.entry(path.to_string()).or_default();
            if !agents.contains(&index) {
                agents.push(index);
            }
        }
    }
    by_path.retain(|_, agents| agents.len() > 1);
    by_path
}

/// Seconds → "just now", "5m ago", "3h ago", "2d ago".
pub fn age_label(created_at: u64, now: u64) -> String {
    let secs = now.saturating_sub(created_at);
    match secs {
        0..60 => "just now".to_string(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Git operations: reading an agent's changes, merging and discarding.
#[cfg(feature = "local_fs")]
pub mod ops {
    use std::path::Path;

    use warp_util::git::run_git_command;

    use super::{
        AgentChanges, AgentState, RunRecord, commit_message, parse_file_list, parse_numstat,
        save_run,
    };

    async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
        run_git_command(dir, args).await.map_err(|e| e.to_string())
    }

    /// The commit `base` names right now.
    pub async fn resolve_commit(repo: &Path, base: &str) -> Result<String, String> {
        let spec = format!("{base}^{{commit}}");
        git(repo, &["rev-parse", "--verify", spec.as_str()])
            .await
            .map(|out| out.trim().to_string())
    }

    /// What the agent in `worktree` changed since `base_sha`.
    pub async fn agent_changes(worktree: &Path, base_sha: &str) -> Result<AgentChanges, String> {
        if !worktree.exists() {
            return Err("Its worktree is gone".to_string());
        }
        let numstat = git(worktree, &["diff", "--numstat", "--no-renames", base_sha]).await?;
        let untracked = git(worktree, &["ls-files", "--others", "--exclude-standard"]).await?;
        Ok(AgentChanges {
            files: parse_numstat(&numstat),
            untracked: parse_file_list(&untracked),
        })
    }

    /// Commits whatever the agent left uncommitted in its worktree, if anything.
    pub async fn commit_pending(record: &RunRecord, index: usize) -> Result<(), String> {
        let agent = record.agents.get(index).ok_or("Unknown agent")?;
        if !agent.worktree.exists() {
            return Ok(());
        }
        let pending = git(&agent.worktree, &["status", "--porcelain"]).await?;
        if pending.trim().is_empty() {
            return Ok(());
        }
        git(&agent.worktree, &["add", "-A"]).await?;
        let message = commit_message(&record.task, &agent.agent);
        git(
            &agent.worktree,
            &["commit", "--quiet", "-m", message.as_str()],
        )
        .await
        .map(|_| ())
        .map_err(|e| format!("Couldn't commit {}'s work: {e}", agent.agent))
    }

    /// Ignored files in the agent's worktree that Discard would delete.
    pub async fn ignored_files(worktree: &Path) -> Result<Vec<String>, String> {
        let out = git(
            worktree,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
            ],
        )
        .await?;
        Ok(super::ignored_files(&out))
    }

    /// Commits the agent's uncommitted work in its worktree, then merges its
    /// branch into the run's base branch in the main checkout. Refuses when
    /// the main checkout is on another branch or has uncommitted changes, and
    /// backs out cleanly on a conflict. Returns a line for the user.
    pub async fn merge_agent(mut record: RunRecord, index: usize) -> Result<String, String> {
        let agent = record.agents.get(index).cloned().ok_or("Unknown agent")?;
        let repo = record.repo.clone();
        let base = record.base.clone();

        if git(
            &repo,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{base}"),
            ],
        )
        .await
        .is_err()
        {
            return Err(format!(
                "{base} is not a branch, so there is nothing to merge into. Merge {} by hand.",
                agent.branch
            ));
        }
        let current = git(&repo, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .await
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if current != base {
            return Err(format!(
                "{} is on {}. Switch it to {base} first.",
                repo.display(),
                if current.is_empty() {
                    "a detached HEAD"
                } else {
                    &current
                }
            ));
        }
        let dirty = git(&repo, &["status", "--porcelain", "--untracked-files=no"]).await?;
        if !dirty.trim().is_empty() {
            return Err(format!(
                "{} has uncommitted changes. Commit or stash them first.",
                repo.display()
            ));
        }

        commit_pending(&record, index).await?;

        let range = format!("{base}..{}", agent.branch);
        let ahead = git(&repo, &["rev-list", "--count", range.as_str()]).await?;
        if ahead.trim() == "0" {
            return Err(format!("{} has nothing new to merge.", agent.branch));
        }

        let message = format!("Merge {} ({})", agent.branch, agent.agent);
        let merged = git(
            &repo,
            &[
                "merge",
                "--no-ff",
                "--no-edit",
                "-m",
                message.as_str(),
                agent.branch.as_str(),
            ],
        )
        .await;
        // `run_git_command` treats exit code 1 with output as success, which
        // is how `git merge` reports a conflict, so check for one directly.
        let in_progress = git(&repo, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])
            .await
            .is_ok();
        if merged.is_err() || in_progress {
            let _ = git(&repo, &["merge", "--abort"]).await;
            return Err(format!(
                "{} conflicts with {base}. Nothing was changed; merge it by hand with: git merge {}",
                agent.branch, agent.branch
            ));
        }

        record.agents[index].state = AgentState::Merged;
        save_run(&record)?;
        Ok(format!("Merged {} into {base}", agent.branch))
    }

    /// Removes the agent's worktree (with any uncommitted work) and branch.
    pub async fn discard_agent(mut record: RunRecord, index: usize) -> Result<String, String> {
        let agent = record.agents.get(index).cloned().ok_or("Unknown agent")?;
        let repo = record.repo.clone();
        if agent.worktree.exists() {
            let path = agent.worktree.to_string_lossy();
            git(&repo, &["worktree", "remove", "--force", path.as_ref()])
                .await
                .map_err(|e| format!("Couldn't remove the worktree: {e}"))?;
        }
        let branch_ref = format!("refs/heads/{}", agent.branch);
        if git(
            &repo,
            &["show-ref", "--verify", "--quiet", branch_ref.as_str()],
        )
        .await
        .is_ok()
        {
            git(&repo, &["branch", "-D", agent.branch.as_str()])
                .await
                .map_err(|e| format!("Couldn't delete {}: {e}", agent.branch))?;
        }
        record.agents[index].state = AgentState::Discarded;
        save_run(&record)?;
        Ok(format!("Discarded {}", agent.branch))
    }
}

#[cfg(not(feature = "local_fs"))]
pub mod ops {
    use std::path::Path;

    use super::{AgentChanges, RunRecord};

    const UNSUPPORTED: &str = "Review needs local file system support";

    pub async fn resolve_commit(_repo: &Path, _base: &str) -> Result<String, String> {
        Err(UNSUPPORTED.to_string())
    }
    pub async fn agent_changes(_worktree: &Path, _base_sha: &str) -> Result<AgentChanges, String> {
        Err(UNSUPPORTED.to_string())
    }
    pub async fn merge_agent(_record: RunRecord, _index: usize) -> Result<String, String> {
        Err(UNSUPPORTED.to_string())
    }
    pub async fn commit_pending(_record: &RunRecord, _index: usize) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }
    pub async fn ignored_files(_worktree: &Path) -> Result<Vec<String>, String> {
        Err(UNSUPPORTED.to_string())
    }
    pub async fn discard_agent(_record: RunRecord, _index: usize) -> Result<String, String> {
        Err(UNSUPPORTED.to_string())
    }
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
