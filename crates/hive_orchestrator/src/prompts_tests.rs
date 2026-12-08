use super::*;
use crate::run::tests::team;
use crate::run::{Run, Task, TaskState};

fn run() -> Run {
    let mut run = Run::new(
        "9-x".into(),
        "Add search".into(),
        "/repo".into(),
        "main".into(),
        "abc123".into(),
        team(),
        9,
    );
    let worker = run.team.workers[0].clone();
    run.tasks = vec![
        Task {
            n: 1,
            title: "Index".into(),
            details: "Build the index".into(),
            worker: worker.clone(),
            branch: "hive/add-search/1-index".into(),
            worktree: "/wt/1".into(),
            state: TaskState::Working,
            rounds: 0,
            changes: None,
        },
        Task {
            n: 2,
            title: "UI".into(),
            details: String::new(),
            worker,
            branch: "hive/add-search/2-ui".into(),
            worktree: "/wt/2".into(),
            state: TaskState::Working,
            rounds: 0,
            changes: None,
        },
    ];
    run
}

#[test]
fn briefs_name_the_files_hive_watches() {
    let run = run();
    let lead = lead_brief(&run);
    assert!(lead.contains(".hive/plan.json"));
    assert!(lead.contains("at most 2 parts"));
    assert!(lead_launch().contains(".hive/lead.md"));

    let task = task_brief(&run, &run.tasks[0]);
    assert!(task.contains(".hive/result.md"));
    assert!(task.contains("hive/add-search/1-index"));
    assert!(task.contains("Part 2: UI"));
    assert!(!task.contains("- Part 1:"));

    let review = review_brief(&run, &run.tasks[1], "");
    assert!(review.contains("git diff abc123"));
    assert!(review.contains("APPROVED"));
    assert!(review.contains("(The worker left no summary.)"));

    let merge = merge_brief(&run, &run.tasks[1], "hive/add-search/team");
    assert!(merge.contains(".hive/merge.md"));
}

#[test]
fn launch_prompts_are_one_line() {
    for prompt in [
        lead_launch(),
        nudge_plan("bad"),
        worker_launch(),
        reviewer_launch(),
        merge_launch(),
        changes_message(),
    ] {
        assert!(!prompt.contains('\n'));
    }
}
