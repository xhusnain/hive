use std::path::{Path, PathBuf};

use crate::engine::{Observed, parse_plan, parse_verdict};
use crate::run::{Run, RunStatus, TaskState};

pub const HIVE_DIR: &str = ".hive";
pub const RUNS_DIR: &str = "runs";
pub const RUN_FILE: &str = "run.json";
pub const PLAN_FILE: &str = "plan.json";
pub const LEAD_BRIEF: &str = "lead.md";
pub const TASK_FILE: &str = "task.md";
pub const RESULT_FILE: &str = "result.md";
pub const REVIEW_BRIEF: &str = "review-brief.md";
pub const REVIEW_FILE: &str = "review.md";
pub const FEEDBACK_FILE: &str = "feedback.md";
pub const MERGE_BRIEF: &str = "merge-brief.md";
pub const MERGE_FILE: &str = "merge.md";
pub const INDEX_FILE: &str = "runs.json";
const EXCLUDE_LINE: &str = "/.hive/";

pub fn run_dir(repo: &Path, id: &str) -> PathBuf {
    repo.join(HIVE_DIR).join(RUNS_DIR).join(id)
}

pub fn run_dir_relative(id: &str) -> String {
    format!("{HIVE_DIR}/{RUNS_DIR}/{id}")
}

pub fn handoff(worktree: &Path, file: &str) -> PathBuf {
    worktree.join(HIVE_DIR).join(file)
}

pub fn handoff_relative(file: &str) -> String {
    format!("{HIVE_DIR}/{file}")
}

pub fn task_archive(run: &Run, n: usize) -> PathBuf {
    run_dir(&run.repo, &run.id)
        .join("tasks")
        .join(n.to_string())
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Can't create {}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("Can't write {}: {e}", path.display()))
}

pub fn save_run(run: &Run) -> Result<PathBuf, String> {
    let path = run_dir(&run.repo, &run.id).join(RUN_FILE);
    let json = serde_json::to_string_pretty(run).map_err(|e| e.to_string())?;
    write(&path, &json)?;
    Ok(path)
}

pub fn load_run(path: &Path) -> Option<Run> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn archive(from: &Path, dir: &Path, stem: &str) -> Option<PathBuf> {
    if !from.exists() {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    let ext = from
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let target = (1..)
        .map(|k| dir.join(format!("{stem}-{k}{ext}")))
        .find(|p| !p.exists())?;
    std::fs::rename(from, &target)
        .or_else(|_| std::fs::copy(from, &target).and_then(|_| std::fs::remove_file(from)))
        .ok()?;
    Some(target)
}

pub fn copy_into(from: &Path, dir: &Path, name: &str) {
    if from.exists() && std::fs::create_dir_all(dir).is_ok() {
        let _ = std::fs::copy(from, dir.join(name));
    }
}

pub fn observe(run: &Run) -> Observed {
    let mut seen = Observed::default();
    match run.status {
        RunStatus::Planning => {
            let Some(integration) = &run.integration else {
                return seen;
            };
            let path = handoff(&integration.worktree, PLAN_FILE);
            if let Ok(text) = std::fs::read_to_string(&path)
                && !text.trim().is_empty()
            {
                seen.plan = Some(parse_plan(&text));
            }
        }
        RunStatus::Working => {
            for task in &run.tasks {
                match task.state {
                    TaskState::Working => {
                        if handoff(&task.worktree, RESULT_FILE).exists() {
                            seen.results.insert(task.n);
                        }
                    }
                    TaskState::Reviewing => {
                        if let Ok(text) =
                            std::fs::read_to_string(handoff(&task.worktree, REVIEW_FILE))
                            && let Some(verdict) = parse_verdict(&text)
                        {
                            seen.reviews.insert(task.n, verdict);
                        }
                    }
                    _ => {}
                }
            }
        }
        RunStatus::Merging => {
            if let Some(integration) = &run.integration {
                seen.merge_resolved = handoff(&integration.worktree, MERGE_FILE).exists();
            }
        }
        _ => {}
    }
    seen
}

pub fn exclude_hive_dir(git_common_dir: &Path) -> Result<(), String> {
    let path = git_common_dir.join("info").join("exclude");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if text
        .lines()
        .any(|l| l.trim() == EXCLUDE_LINE || l.trim() == ".hive/")
    {
        return Ok(());
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(EXCLUDE_LINE);
    out.push('\n');
    write(&path, &out)
}

pub fn load_index(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(dir.join(INDEX_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<PathBuf>>(&t).ok())
        .unwrap_or_default()
}

pub fn add_to_index(dir: &Path, run_file: &Path) -> Result<(), String> {
    let mut paths = load_index(dir);
    if !paths.iter().any(|p| p == run_file) {
        paths.push(run_file.to_path_buf());
    }
    save_index(dir, &paths)
}

pub fn save_index(dir: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(paths).map_err(|e| e.to_string())?;
    write(&dir.join(INDEX_FILE), &json)
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
