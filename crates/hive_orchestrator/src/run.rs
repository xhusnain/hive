use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::{AgentDef, Config, MAX_WORKERS, TeamDef};
use crate::tokens::Tokens;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub name: String,
    pub lead: AgentDef,
    pub workers: Vec<AgentDef>,
    #[serde(default)]
    pub reviewer: Option<AgentDef>,
    pub review_rounds: u8,
}

impl Team {
    pub fn resolve(def: &TeamDef, config: &Config) -> Result<Team, String> {
        let find = |id: &str| {
            config
                .agent(id)
                .cloned()
                .ok_or_else(|| format!("Unknown agent '{id}'"))
        };
        let workers = def
            .workers
            .iter()
            .take(MAX_WORKERS)
            .map(|id| find(id))
            .collect::<Result<Vec<_>, _>>()?;
        if workers.is_empty() {
            return Err("The team has no workers".to_owned());
        }
        Ok(Team {
            name: def.name.clone(),
            lead: find(&def.lead)?,
            workers,
            reviewer: def.reviewer.as_deref().map(find).transpose()?,
            review_rounds: def.review_rounds.max(1),
        })
    }

    pub fn summary(&self) -> String {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for worker in &self.workers {
            match counts.iter_mut().find(|(name, _)| *name == worker.name) {
                Some((_, n)) => *n += 1,
                None => counts.push((worker.name.clone(), 1)),
            }
        }
        let workers: Vec<String> = counts
            .into_iter()
            .map(|(name, n)| if n > 1 { format!("{n}× {name}") } else { name })
            .collect();
        let mut out = format!("Lead {} · Workers {}", self.lead.name, workers.join(", "));
        if let Some(reviewer) = &self.reviewer {
            out.push_str(&format!(" · Reviewer {}", reviewer.name));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "reason")]
pub enum RunStatus {
    Starting,
    Preparing,
    Planning,
    Working,
    Merging,
    Done,
    Failed(String),
    Stopped,
}

impl RunStatus {
    pub fn is_finished(&self) -> bool {
        matches!(
            self,
            RunStatus::Done | RunStatus::Failed(_) | RunStatus::Stopped
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            RunStatus::Starting | RunStatus::Preparing => "Starting",
            RunStatus::Planning => "Planning",
            RunStatus::Working => "Working",
            RunStatus::Merging => "Merging",
            RunStatus::Done => "Done",
            RunStatus::Failed(_) => "Failed",
            RunStatus::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "reason")]
pub enum TaskState {
    Todo,
    Preparing,
    Working,
    Reviewing,
    Approved,
    Merging,
    Resolving,
    Checking,
    Merged,
    Failed(String),
    Stopped,
}

impl TaskState {
    pub fn label(&self) -> &'static str {
        match self {
            TaskState::Todo | TaskState::Preparing => "To do",
            TaskState::Working => "Working",
            TaskState::Reviewing => "In review",
            TaskState::Approved => "Approved",
            TaskState::Merging | TaskState::Resolving | TaskState::Checking => "Merging",
            TaskState::Merged => "Merged",
            TaskState::Failed(_) => "Failed",
            TaskState::Stopped => "Stopped",
        }
    }

    pub fn is_settled(&self) -> bool {
        matches!(
            self,
            TaskState::Approved | TaskState::Failed(_) | TaskState::Stopped
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub files: usize,
    pub insertions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub n: usize,
    pub title: String,
    pub details: String,
    pub worker: AgentDef,
    pub branch: String,
    pub worktree: PathBuf,
    pub state: TaskState,
    #[serde(default)]
    pub rounds: u8,
    #[serde(default)]
    pub changes: Option<Changes>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integration {
    pub branch: String,
    pub worktree: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEvent {
    pub at: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub task: String,
    pub repo: PathBuf,
    pub base: String,
    pub base_sha: String,
    pub created_at: u64,
    pub team: Team,
    pub status: RunStatus,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub integration: Option<Integration>,
    #[serde(default)]
    pub plan_retries: u8,
    #[serde(default)]
    pub events: Vec<RunEvent>,
    #[serde(default)]
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub tokens: BTreeMap<String, Tokens>,
    #[serde(default)]
    pub cleaned: bool,
}

impl Run {
    pub fn new(
        id: String,
        task: String,
        repo: PathBuf,
        base: String,
        base_sha: String,
        team: Team,
        now: u64,
    ) -> Run {
        let mut run = Run {
            id,
            task,
            repo,
            base,
            base_sha,
            created_at: now,
            team,
            status: RunStatus::Starting,
            paused: false,
            tasks: Vec::new(),
            integration: None,
            plan_retries: 0,
            events: Vec::new(),
            finished_at: None,
            tokens: BTreeMap::new(),
            cleaned: false,
        };
        run.log(now, format!("Run started with {}", run.team.summary()));
        run
    }

    pub fn log(&mut self, at: u64, text: impl Into<String>) {
        self.events.push(RunEvent {
            at,
            text: text.into(),
        });
    }

    pub fn task(&self, n: usize) -> Option<&Task> {
        self.tasks.iter().find(|t| t.n == n)
    }

    pub fn task_mut(&mut self, n: usize) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.n == n)
    }

    pub fn is_active(&self) -> bool {
        !self.status.is_finished()
    }

    pub fn progress(&self) -> (usize, usize) {
        let done = self
            .tasks
            .iter()
            .filter(|t| matches!(t.state, TaskState::Approved | TaskState::Merged))
            .count();
        (done, self.tasks.len())
    }

    pub fn total_tokens(&self) -> Tokens {
        self.tokens
            .values()
            .fold(Tokens::default(), |acc, t| acc.plus(t))
    }

    pub fn status_line(&self) -> String {
        let (done, total) = self.progress();
        let mut line = match &self.status {
            RunStatus::Starting | RunStatus::Preparing => "Starting".to_owned(),
            RunStatus::Planning => format!("{} is planning", self.team.lead.name),
            RunStatus::Working => format!("{done} of {total} parts approved"),
            RunStatus::Merging => {
                let merged = self
                    .tasks
                    .iter()
                    .filter(|t| t.state == TaskState::Merged)
                    .count();
                format!("Merging {merged} of {done}")
            }
            RunStatus::Done => format!("Done · {done} of {total} parts merged"),
            RunStatus::Failed(reason) => format!("Failed · {reason}"),
            RunStatus::Stopped => "Stopped".to_owned(),
        };
        if self.paused && self.is_active() {
            line.push_str(" · paused");
        }
        line
    }
}

pub fn run_id(created_at: u64, task: &str) -> String {
    format!("{created_at}-{}", slug(task, 32))
}

pub fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                if out.len() + 1 >= max {
                    break;
                }
                out.push('-');
            }
            dash = false;
            if out.len() >= max {
                break;
            }
            out.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    if out.is_empty() {
        "task".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
pub(crate) mod tests;
