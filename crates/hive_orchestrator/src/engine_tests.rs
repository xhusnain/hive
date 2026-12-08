use std::path::PathBuf;

use super::*;
use crate::run::Run;
use crate::run::tests::team;

fn new_run() -> Run {
    Run::new(
        "1-task".into(),
        "Add search".into(),
        "/repo".into(),
        "main".into(),
        "abc123".into(),
        team(),
        1,
    )
}

fn path(branch: &str) -> PathBuf {
    PathBuf::from("/wt").join(branch.replace('/', "-"))
}

fn planned(titles: &[&str]) -> Observed {
    Observed {
        plan: Some(Ok(titles
            .iter()
            .map(|t| PlannedTask {
                title: t.to_string(),
                details: format!("do {t}"),
            })
            .collect())),
        ..Default::default()
    }
}

fn team_worktree() -> Integration {
    Integration {
        branch: "hive/add-search/team".into(),
        worktree: "/wt/team".into(),
    }
}

fn planning_run() -> Run {
    let mut run = new_run();
    assert_eq!(
        step(&mut run, &Observed::default(), 2, path),
        vec![Action::PrepareTeam]
    );
    assert!(step(&mut run, &Observed::default(), 2, path).is_empty());
    assert_eq!(
        apply(&mut run, Outcome::TeamReady(Ok(team_worktree())), 2),
        vec![Action::StartLead]
    );
    assert_eq!(run.status, RunStatus::Planning);
    run
}

fn working_run(titles: &[&str]) -> Run {
    let mut run = planning_run();
    let actions = step(&mut run, &planned(titles), 3, path);
    assert_eq!(actions.len(), run.tasks.len());
    for task in run.tasks.clone() {
        assert_eq!(
            apply(&mut run, Outcome::TaskPrepared(task.n, Ok(())), 4),
            vec![Action::StartWorker(task.n)]
        );
    }
    run
}

#[test]
fn plan_parsing_accepts_fences_and_arrays() {
    let fenced = "```json\n{\"tasks\": [{\"title\": \"A\", \"details\": \"x\"}]}\n```";
    assert_eq!(parse_plan(fenced).unwrap().len(), 1);
    assert_eq!(
        parse_plan("[{\"title\": \"A\"}, {\"title\": \"B\"}]")
            .unwrap()
            .len(),
        2
    );
    assert!(parse_plan("{\"tasks\": []}").is_err());
    assert!(parse_plan("not json").is_err());
}

#[test]
fn verdict_parsing() {
    assert_eq!(
        parse_verdict("\nAPPROVED\nLooks good"),
        Some(Verdict::Approved("Looks good".into()))
    );
    assert_eq!(
        parse_verdict("# CHANGES REQUESTED\n- fix x"),
        Some(Verdict::Changes("- fix x".into()))
    );
    assert_eq!(parse_verdict("thinking..."), None);
    assert_eq!(parse_verdict(""), None);
}

#[test]
fn plan_becomes_tasks_with_round_robin_workers() {
    let run = working_run(&["Backend", "Frontend"]);
    assert_eq!(run.status, RunStatus::Working);
    assert_eq!(run.tasks[0].worker.id, "codex");
    assert_eq!(run.tasks[1].worker.id, "claude");
    assert_eq!(run.tasks[0].branch, "hive/1-task/1-backend");
    assert_eq!(
        run.tasks[0].worktree,
        PathBuf::from("/wt/hive-1-task-1-backend")
    );
    assert_eq!(integration_branch(&run), "hive/1-task/team");
    assert!(run.tasks.iter().all(|t| t.state == TaskState::Working));
}

#[test]
fn extra_parts_fold_into_the_last_one() {
    let run = working_run(&["A", "B", "C"]);
    assert_eq!(run.tasks.len(), 2);
    assert!(run.tasks[1].details.contains("Also: C"));
}

#[test]
fn bad_plan_nudges_the_lead_then_fails() {
    let mut run = planning_run();
    let bad = Observed {
        plan: Some(Err("plan.json is not valid".into())),
        ..Default::default()
    };
    for _ in 0..MAX_PLAN_RETRIES {
        assert!(matches!(
            step(&mut run, &bad, 3, path)[..],
            [Action::NudgeLead(_)]
        ));
    }
    assert_eq!(step(&mut run, &bad, 4, path), vec![Action::StopAgents]);
    assert!(matches!(run.status, RunStatus::Failed(_)));
}

#[test]
fn result_review_merge_happy_path() {
    let mut run = working_run(&["A", "B"]);
    let results = Observed {
        results: [1, 2].into(),
        ..Default::default()
    };
    assert_eq!(
        step(&mut run, &results, 5, path),
        vec![Action::StartReviewer(1), Action::StartReviewer(2)]
    );
    let reviews = Observed {
        reviews: [
            (1, Verdict::Approved(String::new())),
            (2, Verdict::Approved(String::new())),
        ]
        .into(),
        ..Default::default()
    };
    assert!(step(&mut run, &reviews, 6, path).is_empty());
    assert_eq!(run.status, RunStatus::Merging);
    assert_eq!(
        step(&mut run, &Observed::default(), 9, path),
        vec![Action::MergeTask(1)]
    );
    assert!(step(&mut run, &Observed::default(), 9, path).is_empty());
    apply(&mut run, Outcome::Merge(1, MergeOutcome::Merged), 10);
    assert_eq!(
        step(&mut run, &Observed::default(), 11, path),
        vec![Action::MergeTask(2)]
    );
    apply(&mut run, Outcome::Merge(2, MergeOutcome::Merged), 12);
    assert_eq!(
        step(&mut run, &Observed::default(), 13, path),
        vec![Action::Finish]
    );
    assert_eq!(run.status, RunStatus::Done);
    assert_eq!(run.finished_at, Some(13));
    assert_eq!(run.progress(), (2, 2));
}

#[test]
fn changes_go_back_to_the_worker_until_rounds_run_out() {
    let mut run = working_run(&["A"]);
    run.team.review_rounds = 2;
    let result = Observed {
        results: [1].into(),
        ..Default::default()
    };
    let changes = Observed {
        reviews: [(1, Verdict::Changes("fix".into()))].into(),
        ..Default::default()
    };
    step(&mut run, &result, 5, path);
    assert_eq!(
        step(&mut run, &changes, 6, path),
        vec![Action::SendChanges { n: 1, note: None }]
    );
    assert_eq!(run.tasks[0].state, TaskState::Working);
    step(&mut run, &result, 7, path);
    assert_eq!(step(&mut run, &changes, 8, path), vec![Action::StopAgents]);
    assert!(matches!(run.tasks[0].state, TaskState::Failed(_)));
    assert!(matches!(run.status, RunStatus::Failed(_)));
}

#[test]
fn no_reviewer_means_results_are_approved() {
    let mut run = planning_run();
    run.team.reviewer = None;
    step(&mut run, &planned(&["A"]), 3, path);
    apply(&mut run, Outcome::TaskPrepared(1, Ok(())), 4);
    let result = Observed {
        results: [1].into(),
        ..Default::default()
    };
    assert!(step(&mut run, &result, 5, path).is_empty());
    assert_eq!(run.status, RunStatus::Merging);
}

#[test]
fn conflicts_go_to_the_lead_and_are_checked() {
    let mut run = working_run(&["A"]);
    approve(&mut run, 1, 5);
    step(&mut run, &Observed::default(), 7, path);
    assert_eq!(
        apply(&mut run, Outcome::Merge(1, MergeOutcome::Conflict), 8),
        vec![Action::StartLeadMerge(1)]
    );
    assert!(step(&mut run, &Observed::default(), 9, path).is_empty());
    let resolved = Observed {
        merge_resolved: true,
        ..Default::default()
    };
    assert_eq!(
        step(&mut run, &resolved, 10, path),
        vec![Action::CheckMerge(1)]
    );
    assert!(step(&mut run, &resolved, 10, path).is_empty());
    assert_eq!(
        apply(&mut run, Outcome::Merge(1, MergeOutcome::Conflict), 11),
        vec![Action::StartLeadMerge(1)]
    );
    step(&mut run, &resolved, 12, path);
    apply(&mut run, Outcome::Merge(1, MergeOutcome::Merged), 13);
    assert_eq!(
        step(&mut run, &Observed::default(), 14, path),
        vec![Action::Finish]
    );
}

#[test]
fn pause_holds_every_step() {
    let mut run = working_run(&["A"]);
    set_paused(&mut run, true, 5);
    let result = Observed {
        results: [1].into(),
        ..Default::default()
    };
    assert!(step(&mut run, &result, 6, path).is_empty());
    set_paused(&mut run, false, 7);
    assert_eq!(
        step(&mut run, &result, 8, path),
        vec![Action::StartReviewer(1)]
    );
}

#[test]
fn manual_controls() {
    let mut run = working_run(&["A", "B"]);
    assert_eq!(
        request_changes(&mut run, 1, "rename it".into(), 5),
        vec![Action::SendChanges {
            n: 1,
            note: Some("rename it".into())
        }]
    );
    assert_eq!(stop_task(&mut run, 2, 6), vec![Action::StopTask(2)]);
    assert_eq!(retry(&mut run, 2, true, 7), vec![Action::StartWorker(2)]);
    assert_eq!(run.task(2).unwrap().state, TaskState::Working);
    stop_task(&mut run, 2, 8);
    assert!(approve(&mut run, 1, 9).is_empty());
    assert_eq!(run.status, RunStatus::Merging);
    assert_eq!(stop(&mut run, 10), vec![Action::StopAgents]);
}

#[test]
fn team_branch_failure_fails_the_run() {
    let mut run = new_run();
    step(&mut run, &Observed::default(), 2, path);
    assert!(apply(&mut run, Outcome::TeamReady(Err("no git".into())), 3).is_empty());
    assert!(matches!(run.status, RunStatus::Failed(_)));
}

#[test]
fn stop_ends_the_run() {
    let mut run = working_run(&["A"]);
    assert_eq!(stop(&mut run, 5), vec![Action::StopAgents]);
    assert_eq!(run.status, RunStatus::Stopped);
    assert!(step(&mut run, &Observed::default(), 6, path).is_empty());
}

#[test]
fn failed_preparation_settles_the_task() {
    let mut run = planning_run();
    step(&mut run, &planned(&["A"]), 3, path);
    assert_eq!(
        apply(&mut run, Outcome::TaskPrepared(1, Err("no git".into())), 4),
        vec![Action::StopAgents]
    );
    assert!(matches!(run.status, RunStatus::Failed(_)));
}

#[test]
fn resume_restarts_work_that_was_in_flight() {
    let mut run = working_run(&["A", "B"]);
    run.tasks[0].state = TaskState::Preparing;
    run.tasks[1].state = TaskState::Checking;
    let actions = resume(&mut run, 9);
    assert_eq!(
        actions,
        vec![Action::PrepareTask(1), Action::StartLeadMerge(2)]
    );
    assert_eq!(run.tasks[1].state, TaskState::Resolving);

    let mut run = new_run();
    step(&mut run, &Observed::default(), 2, path);
    assert_eq!(run.status, RunStatus::Preparing);
    resume(&mut run, 3);
    assert_eq!(
        step(&mut run, &Observed::default(), 4, path),
        vec![Action::PrepareTeam]
    );
}
