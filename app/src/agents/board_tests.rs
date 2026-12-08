use hive_orchestrator::Config;
use hive_orchestrator::run::Changes;

use super::*;

fn run(status: RunStatus) -> Run {
    let config = Config::default();
    let team =
        hive_orchestrator::Team::resolve(config.team("Claude team").unwrap(), &config).unwrap();
    let mut run = Run::new(
        "1-x".into(),
        "x".into(),
        "/repo".into(),
        "main".into(),
        "abc".into(),
        team,
        1,
    );
    run.status = status;
    let worker = run.team.workers[0].clone();
    run.tasks.push(Task {
        n: 1,
        title: "A".into(),
        details: String::new(),
        worker,
        branch: "b".into(),
        worktree: "/nonexistent-hive/wt".into(),
        state: TaskState::Reviewing,
        rounds: 0,
        changes: Some(Changes {
            files: 2,
            insertions: 10,
            deletions: 1,
        }),
    });
    run
}

fn labels(actions: Vec<(&'static str, RunBoardAction)>) -> Vec<&'static str> {
    actions.into_iter().map(|(label, _)| label).collect()
}

#[test]
fn task_buttons_follow_the_state() {
    let mut r = run(RunStatus::Working);
    assert_eq!(
        labels(task_actions(&r, &r.tasks[0])),
        vec!["Approve", "Ask for changes", "Stop"]
    );
    r.tasks[0].state = TaskState::Failed("x".into());
    assert_eq!(labels(task_actions(&r, &r.tasks[0])), vec!["Retry"]);
    r.status = RunStatus::Merging;
    r.tasks[0].state = TaskState::Merged;
    assert!(task_actions(&r, &r.tasks[0]).is_empty());
}

#[test]
fn run_buttons_follow_the_status() {
    let mut r = run(RunStatus::Working);
    assert_eq!(labels(run_actions(&r)), vec!["Pause", "Stop run", "Log"]);
    r.paused = true;
    assert_eq!(labels(run_actions(&r))[0], "Resume");
    r.status = RunStatus::Done;
    assert_eq!(
        labels(run_actions(&r)),
        vec!["Review and merge", "Run again", "Clean up", "Forget", "Log"]
    );
    r.cleaned = true;
    assert!(!labels(run_actions(&r)).contains(&"Clean up"));
}

#[test]
fn change_and_token_labels() {
    let mut r = run(RunStatus::Working);
    assert_eq!(changes_label(&r.tasks[0]).unwrap(), "+10 −1 in 2 files");
    assert_eq!(tokens_line(&r), None);
    r.tokens.insert(
        "Claude Code".into(),
        hive_orchestrator::tokens::Tokens {
            input: 1000,
            output: 500,
            cache_read: 0,
            cache_write: 0,
        },
    );
    assert_eq!(tokens_line(&r).unwrap(), "Tokens · Claude Code 2k");
}
