use super::*;
use crate::engine::Verdict;
use crate::run::tests::team;
use crate::run::{Run, RunStatus, Task, TaskState};

fn run_in(repo: &Path) -> Run {
    Run::new(
        "7-x".into(),
        "x".into(),
        repo.to_path_buf(),
        "main".into(),
        "abc".into(),
        team(),
        7,
    )
}

#[test]
fn save_and_load_run() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_in(dir.path());
    let path = save_run(&run).unwrap();
    assert_eq!(path, dir.path().join(".hive/runs/7-x/run.json"));
    assert_eq!(load_run(&path).unwrap(), run);
}

#[test]
fn observes_plan_results_reviews_and_merges() {
    let dir = tempfile::tempdir().unwrap();
    let mut run = run_in(dir.path());
    run.status = RunStatus::Planning;
    assert_eq!(observe(&run).plan, None);
    let team = dir.path().join("team");
    run.integration = Some(crate::run::Integration {
        branch: "team".into(),
        worktree: team.clone(),
    });
    assert_eq!(observe(&run).plan, None);
    write(&handoff(&team, PLAN_FILE), "[{\"title\":\"A\"}]").unwrap();
    assert_eq!(observe(&run).plan.unwrap().unwrap().len(), 1);

    let worktree = dir.path().join("wt1");
    let worker = run.team.workers[0].clone();
    run.status = RunStatus::Working;
    run.tasks = vec![
        Task {
            n: 1,
            title: "A".into(),
            details: String::new(),
            worker: worker.clone(),
            branch: "b1".into(),
            worktree: worktree.clone(),
            state: TaskState::Working,
            rounds: 0,
            changes: None,
        },
        Task {
            n: 2,
            title: "B".into(),
            details: String::new(),
            worker,
            branch: "b2".into(),
            worktree: worktree.clone(),
            state: TaskState::Reviewing,
            rounds: 0,
            changes: None,
        },
    ];
    write(&handoff(&worktree, RESULT_FILE), "done").unwrap();
    write(&handoff(&worktree, REVIEW_FILE), "APPROVED\nok").unwrap();
    let seen = observe(&run);
    assert!(seen.results.contains(&1));
    assert!(!seen.results.contains(&2));
    assert_eq!(seen.reviews.get(&2), Some(&Verdict::Approved("ok".into())));

    run.status = RunStatus::Merging;
    run.integration = Some(crate::run::Integration {
        branch: "team".into(),
        worktree: worktree.clone(),
    });
    assert!(!observe(&run).merge_resolved);
    write(&handoff(&worktree, MERGE_FILE), "fixed").unwrap();
    assert!(observe(&run).merge_resolved);
}

#[test]
fn archive_numbers_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("review.md");
    let archive_dir = dir.path().join("a");
    std::fs::write(&file, "1").unwrap();
    assert_eq!(
        archive(&file, &archive_dir, "review").unwrap(),
        archive_dir.join("review-1.md")
    );
    std::fs::write(&file, "2").unwrap();
    assert_eq!(
        archive(&file, &archive_dir, "review").unwrap(),
        archive_dir.join("review-2.md")
    );
    assert!(!file.exists());
    assert!(archive(&file, &archive_dir, "review").is_none());
}

#[test]
fn exclude_is_added_once() {
    let dir = tempfile::tempdir().unwrap();
    exclude_hive_dir(dir.path()).unwrap();
    exclude_hive_dir(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join("info/exclude")).unwrap();
    assert_eq!(text.matches("/.hive/").count(), 1);
}

#[test]
fn index_keeps_unique_paths() {
    let dir = tempfile::tempdir().unwrap();
    add_to_index(dir.path(), Path::new("/a/run.json")).unwrap();
    add_to_index(dir.path(), Path::new("/a/run.json")).unwrap();
    add_to_index(dir.path(), Path::new("/b/run.json")).unwrap();
    assert_eq!(load_index(dir.path()).len(), 2);
}
