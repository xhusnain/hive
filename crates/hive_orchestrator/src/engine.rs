use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::Deserialize;

use crate::run::{Integration, Run, RunStatus, Task, TaskState, slug};

pub const MAX_PLAN_RETRIES: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PlannedTask {
    pub title: String,
    #[serde(default)]
    pub details: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Approved(String),
    Changes(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    pub plan: Option<Result<Vec<PlannedTask>, String>>,
    pub results: BTreeSet<usize>,
    pub reviews: BTreeMap<usize, Verdict>,
    pub merge_resolved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    PrepareTeam,
    StartLead,
    NudgeLead(String),
    PrepareTask(usize),
    StartWorker(usize),
    StartReviewer(usize),
    SendChanges { n: usize, note: Option<String> },
    MergeTask(usize),
    StartLeadMerge(usize),
    CheckMerge(usize),
    StopTask(usize),
    StopAgents,
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged,
    Conflict,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    TeamReady(Result<Integration, String>),
    TaskPrepared(usize, Result<(), String>),
    Merge(usize, MergeOutcome),
    AgentFailedToStart(Option<usize>, String),
}

pub fn parse_plan(text: &str) -> Result<Vec<PlannedTask>, String> {
    let trimmed = text.trim();
    let body = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|rest| rest.trim_end().trim_end_matches("```"))
        .unwrap_or(trimmed)
        .trim();
    #[derive(Deserialize)]
    struct Wrapped {
        tasks: Vec<PlannedTask>,
    }
    let tasks = serde_json::from_str::<Wrapped>(body)
        .map(|w| w.tasks)
        .or_else(|_| serde_json::from_str::<Vec<PlannedTask>>(body))
        .map_err(|e| format!("plan.json is not valid: {e}"))?;
    let tasks: Vec<PlannedTask> = tasks
        .into_iter()
        .filter(|t| !t.title.trim().is_empty())
        .collect();
    if tasks.is_empty() {
        return Err("plan.json has no tasks".to_owned());
    }
    Ok(tasks)
}

pub fn parse_verdict(text: &str) -> Option<Verdict> {
    let mut lines = text.lines().skip_while(|l| l.trim().is_empty());
    let first = lines.next()?.trim().trim_start_matches(['#', '*', ' ']);
    let rest: String = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    let upper = first.to_ascii_uppercase();
    if upper.starts_with("APPROVED") {
        Some(Verdict::Approved(rest))
    } else if upper.starts_with("CHANGES") || upper.starts_with("REJECTED") {
        Some(Verdict::Changes(rest))
    } else {
        None
    }
}

pub fn task_branch(run: &Run, n: usize, title: &str) -> String {
    format!("hive/{}/{n}-{}", run.id, slug(title, 24))
}

pub fn integration_branch(run: &Run) -> String {
    format!("hive/{}/team", run.id)
}

pub fn worktree_name(branch: &str) -> String {
    branch.replace('/', "-")
}

pub fn step(
    run: &mut Run,
    seen: &Observed,
    now: u64,
    worktree_path: impl Fn(&str) -> PathBuf,
) -> Vec<Action> {
    if run.paused || run.status.is_finished() {
        return Vec::new();
    }
    match run.status.clone() {
        RunStatus::Starting => {
            run.status = RunStatus::Preparing;
            vec![Action::PrepareTeam]
        }
        RunStatus::Preparing => Vec::new(),
        RunStatus::Planning => plan_step(run, seen, now, worktree_path),
        RunStatus::Working => work_step(run, seen, now),
        RunStatus::Merging => merge_step(run, seen, now),
        RunStatus::Done | RunStatus::Failed(_) | RunStatus::Stopped => Vec::new(),
    }
}

fn plan_step(
    run: &mut Run,
    seen: &Observed,
    now: u64,
    worktree_path: impl Fn(&str) -> PathBuf,
) -> Vec<Action> {
    match &seen.plan {
        None => Vec::new(),
        Some(Ok(planned)) => {
            let max = run.team.workers.len();
            let mut planned = planned.clone();
            if planned.len() > max {
                let extra: Vec<PlannedTask> = planned.split_off(max);
                if let Some(last) = planned.last_mut() {
                    for task in extra {
                        last.details
                            .push_str(&format!("\n\nAlso: {}. {}", task.title, task.details));
                    }
                }
            }
            let mut taken = std::collections::HashSet::new();
            run.tasks = planned
                .into_iter()
                .enumerate()
                .map(|(i, p)| {
                    let n = i + 1;
                    let mut branch = task_branch(run, n, &p.title);
                    let mut k = 2;
                    while !taken.insert(branch.clone()) {
                        branch = format!("{}-{k}", task_branch(run, n, &p.title));
                        k += 1;
                    }
                    Task {
                        n,
                        title: p.title.trim().to_owned(),
                        details: p.details.trim().to_owned(),
                        worker: run.team.workers[i % run.team.workers.len()].clone(),
                        worktree: worktree_path(&branch),
                        branch,
                        state: TaskState::Preparing,
                        rounds: 0,
                        changes: None,
                    }
                })
                .collect();
            run.status = RunStatus::Working;
            let count = run.tasks.len();
            run.log(
                now,
                format!(
                    "The lead split the task into {count} part{}",
                    if count == 1 { "" } else { "s" }
                ),
            );
            run.tasks.iter().map(|t| Action::PrepareTask(t.n)).collect()
        }
        Some(Err(error)) => {
            if run.plan_retries >= MAX_PLAN_RETRIES {
                let reason = format!("The lead's plan could not be read ({error})");
                fail(run, now, reason);
                return vec![Action::StopAgents];
            }
            run.plan_retries += 1;
            run.log(now, format!("Asked the lead to fix its plan: {error}"));
            vec![Action::NudgeLead(error.clone())]
        }
    }
}

fn work_step(run: &mut Run, seen: &Observed, now: u64) -> Vec<Action> {
    let mut actions = Vec::new();
    let has_reviewer = run.team.reviewer.is_some();
    let rounds_allowed = run.team.review_rounds;
    let mut log = Vec::new();
    for task in &mut run.tasks {
        match task.state {
            TaskState::Working if seen.results.contains(&task.n) => {
                if has_reviewer {
                    task.state = TaskState::Reviewing;
                    log.push(format!("Part {} is ready for review", task.n));
                    actions.push(Action::StartReviewer(task.n));
                } else {
                    task.state = TaskState::Approved;
                    log.push(format!("Part {} is done", task.n));
                }
            }
            TaskState::Reviewing => match seen.reviews.get(&task.n) {
                Some(Verdict::Approved(_)) => {
                    task.state = TaskState::Approved;
                    log.push(format!("The reviewer approved part {}", task.n));
                }
                Some(Verdict::Changes(_)) => {
                    task.rounds += 1;
                    if task.rounds >= rounds_allowed {
                        let reason = format!("Not approved after {} reviews", task.rounds);
                        log.push(format!("Part {} failed: {reason}", task.n));
                        task.state = TaskState::Failed(reason);
                    } else {
                        task.state = TaskState::Working;
                        log.push(format!("The reviewer asked for changes to part {}", task.n));
                        actions.push(Action::SendChanges {
                            n: task.n,
                            note: None,
                        });
                    }
                }
                None => {}
            },
            _ => {}
        }
    }
    for line in log {
        run.log(now, line);
    }
    if !run.tasks.is_empty() && run.tasks.iter().all(|t| t.state.is_settled()) {
        actions.extend(start_merging(run, now));
    }
    actions
}

fn start_merging(run: &mut Run, now: u64) -> Vec<Action> {
    let approved = run
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Approved)
        .count();
    if approved == 0 {
        fail(run, now, "No part was approved".to_owned());
        return vec![Action::StopAgents];
    }
    run.status = RunStatus::Merging;
    run.log(
        now,
        format!(
            "Merging {approved} approved part{}",
            if approved == 1 { "" } else { "s" }
        ),
    );
    Vec::new()
}

fn merge_step(run: &mut Run, seen: &Observed, now: u64) -> Vec<Action> {
    if let Some(task) = run
        .tasks
        .iter_mut()
        .find(|t| t.state == TaskState::Resolving)
    {
        if seen.merge_resolved {
            task.state = TaskState::Checking;
            return vec![Action::CheckMerge(task.n)];
        }
        return Vec::new();
    }
    if run
        .tasks
        .iter()
        .any(|t| matches!(t.state, TaskState::Merging | TaskState::Checking))
    {
        return Vec::new();
    }
    if let Some(task) = run
        .tasks
        .iter_mut()
        .find(|t| t.state == TaskState::Approved)
    {
        task.state = TaskState::Merging;
        return vec![Action::MergeTask(task.n)];
    }
    let merged = run
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Merged)
        .count();
    if merged == 0 {
        fail(run, now, "No part could be merged".to_owned());
        return vec![Action::StopAgents];
    }
    run.status = RunStatus::Done;
    run.finished_at = Some(now);
    let branch = run
        .integration
        .as_ref()
        .map(|i| i.branch.clone())
        .unwrap_or_default();
    run.log(now, format!("Done. The team's work is on {branch}"));
    vec![Action::Finish]
}

fn fail(run: &mut Run, now: u64, reason: String) {
    run.log(now, format!("Run failed: {reason}"));
    run.status = RunStatus::Failed(reason);
    run.finished_at = Some(now);
}

pub fn apply(run: &mut Run, outcome: Outcome, now: u64) -> Vec<Action> {
    match outcome {
        Outcome::TaskPrepared(n, result) => {
            let Some(task) = run.task_mut(n) else {
                return Vec::new();
            };
            if task.state != TaskState::Preparing {
                return Vec::new();
            }
            match result {
                Ok(()) => {
                    task.state = TaskState::Working;
                    let line = format!("{} started part {n}: {}", task.worker.name, task.title);
                    run.log(now, line);
                    vec![Action::StartWorker(n)]
                }
                Err(error) => {
                    task.state = TaskState::Failed(error.clone());
                    run.log(now, format!("Part {n} could not start: {error}"));
                    if run.status == RunStatus::Working
                        && run.tasks.iter().all(|t| t.state.is_settled())
                    {
                        return start_merging(run, now);
                    }
                    Vec::new()
                }
            }
        }
        Outcome::TeamReady(result) => {
            if run.status != RunStatus::Preparing {
                return Vec::new();
            }
            match result {
                Ok(integration) => {
                    run.integration = Some(integration);
                    run.status = RunStatus::Planning;
                    let lead = run.team.lead.name.clone();
                    run.log(now, format!("{lead} is splitting the task into parts"));
                    vec![Action::StartLead]
                }
                Err(error) => {
                    fail(
                        run,
                        now,
                        format!("Could not create the team branch: {error}"),
                    );
                    Vec::new()
                }
            }
        }
        Outcome::Merge(n, result) => {
            let Some(task) = run.task_mut(n) else {
                return Vec::new();
            };
            if !matches!(task.state, TaskState::Merging | TaskState::Checking) {
                return Vec::new();
            }
            let first_conflict = task.state == TaskState::Merging;
            match result {
                MergeOutcome::Merged => {
                    task.state = TaskState::Merged;
                    run.log(now, format!("Merged part {n}"));
                    Vec::new()
                }
                MergeOutcome::Conflict => {
                    task.state = TaskState::Resolving;
                    let lead = run.team.lead.name.clone();
                    let line = if first_conflict {
                        format!("Part {n} conflicts with earlier parts; {lead} is resolving it")
                    } else {
                        format!("Part {n} still has conflicts; asked {lead} again")
                    };
                    run.log(now, line);
                    vec![Action::StartLeadMerge(n)]
                }
                MergeOutcome::Failed(error) => {
                    task.state = TaskState::Failed(error.clone());
                    run.log(now, format!("Part {n} could not be merged: {error}"));
                    Vec::new()
                }
            }
        }
        Outcome::AgentFailedToStart(n, error) => {
            match n {
                Some(n) => {
                    if let Some(task) = run.task_mut(n) {
                        task.state = TaskState::Failed(error.clone());
                    }
                    run.log(now, format!("Part {n}: {error}"));
                }
                None => {
                    fail(run, now, error);
                    return vec![Action::StopAgents];
                }
            }
            Vec::new()
        }
    }
}

pub fn approve(run: &mut Run, n: usize, now: u64) -> Vec<Action> {
    let Some(task) = run.task_mut(n) else {
        return Vec::new();
    };
    if !matches!(task.state, TaskState::Working | TaskState::Reviewing) {
        return Vec::new();
    }
    task.state = TaskState::Approved;
    run.log(now, format!("You approved part {n}"));
    if run.status == RunStatus::Working && run.tasks.iter().all(|t| t.state.is_settled()) {
        return start_merging(run, now);
    }
    Vec::new()
}

pub fn request_changes(run: &mut Run, n: usize, note: String, now: u64) -> Vec<Action> {
    if run.status != RunStatus::Working {
        return Vec::new();
    }
    let Some(task) = run.task_mut(n) else {
        return Vec::new();
    };
    if !matches!(
        task.state,
        TaskState::Working | TaskState::Reviewing | TaskState::Approved
    ) {
        return Vec::new();
    }
    task.state = TaskState::Working;
    run.log(now, format!("You asked for changes to part {n}"));
    vec![Action::SendChanges {
        n,
        note: Some(note),
    }]
}

pub fn retry(run: &mut Run, n: usize, worktree_exists: bool, now: u64) -> Vec<Action> {
    if !matches!(run.status, RunStatus::Working) {
        return Vec::new();
    }
    let Some(task) = run.task_mut(n) else {
        return Vec::new();
    };
    if !matches!(task.state, TaskState::Failed(_) | TaskState::Stopped) {
        return Vec::new();
    }
    task.rounds = 0;
    run.log(now, format!("You restarted part {n}"));
    let task = run.task_mut(n).expect("task exists");
    if worktree_exists {
        task.state = TaskState::Working;
        vec![Action::StartWorker(n)]
    } else {
        task.state = TaskState::Preparing;
        vec![Action::PrepareTask(n)]
    }
}

pub fn stop_task(run: &mut Run, n: usize, now: u64) -> Vec<Action> {
    let Some(task) = run.task_mut(n) else {
        return Vec::new();
    };
    if !matches!(
        task.state,
        TaskState::Todo | TaskState::Preparing | TaskState::Working | TaskState::Reviewing
    ) {
        return Vec::new();
    }
    task.state = TaskState::Stopped;
    run.log(now, format!("You stopped part {n}"));
    let mut actions = vec![Action::StopTask(n)];
    if run.status == RunStatus::Working && run.tasks.iter().all(|t| t.state.is_settled()) {
        actions.extend(start_merging(run, now));
    }
    actions
}

pub fn resume(run: &mut Run, now: u64) -> Vec<Action> {
    if run.status.is_finished() {
        return Vec::new();
    }
    if run.status == RunStatus::Preparing {
        run.status = RunStatus::Starting;
    }
    let mut actions = Vec::new();
    for task in &mut run.tasks {
        match task.state {
            TaskState::Preparing => actions.push(Action::PrepareTask(task.n)),
            TaskState::Merging => task.state = TaskState::Approved,
            TaskState::Checking | TaskState::Resolving => {
                task.state = TaskState::Resolving;
                actions.push(Action::StartLeadMerge(task.n));
            }
            _ => {}
        }
    }
    run.log(now, "Picked up again after Hive restarted");
    actions
}

pub fn set_paused(run: &mut Run, paused: bool, now: u64) {
    if run.paused == paused || run.status.is_finished() {
        return;
    }
    run.paused = paused;
    run.log(now, if paused { "Paused" } else { "Resumed" });
}

pub fn stop(run: &mut Run, now: u64) -> Vec<Action> {
    if run.status.is_finished() {
        return Vec::new();
    }
    run.status = RunStatus::Stopped;
    run.finished_at = Some(now);
    run.log(now, "You stopped the run");
    vec![Action::StopAgents]
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
