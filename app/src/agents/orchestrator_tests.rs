use hive_orchestrator::Config;

use super::*;

#[test]
fn worktree_paths_have_no_nested_folders() {
    let path = worktree_path(Path::new("/repo"), "hive/1-x/2-ui");
    assert!(path.ends_with("hive-1-x-2-ui"), "{}", path.display());
}

#[test]
fn tokens_are_empty_without_agent_files() {
    let config = Config::default();
    let team = Team::resolve(config.team("Claude team").unwrap(), &config).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let run = Run::new(
        "1-x".into(),
        "x".into(),
        dir.path().to_path_buf(),
        "main".into(),
        "abc".into(),
        team,
        now_secs() + 86_400,
    );
    assert!(run_tokens(&run).is_empty());
}

#[cfg(feature = "local_fs")]
#[test]
fn a_whole_team_run_on_a_real_repo() {
    use hive_orchestrator::engine::{MergeOutcome, Observed};
    use hive_orchestrator::files::{LEAD_BRIEF, RESULT_FILE, REVIEW_FILE, TASK_FILE};

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git_in = |cwd: &Path, args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    git_in(&repo, &["init", "-q", "-b", "main"]);
    git_in(&repo, &["config", "user.email", "t@t"]);
    git_in(&repo, &["config", "user.name", "t"]);
    std::fs::write(repo.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    git_in(&repo, &["add", "-A"]);
    git_in(&repo, &["commit", "-q", "-m", "init"]);
    let base_sha = git_in(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    let common = futures::executor::block_on(ops::git_common_dir(&repo)).unwrap();
    assert!(common.ends_with(".git"), "{}", common.display());
    files::exclude_hive_dir(&common).unwrap();

    let config = Config::default();
    let team = Team::resolve(config.team("Claude team").unwrap(), &config).unwrap();
    let mut run = Run::new(
        "100-demo".into(),
        "Demo".into(),
        repo.clone(),
        "main".into(),
        base_sha.clone(),
        team,
        100,
    );
    let wt = |branch: &str| dir.path().join("wt").join(engine::worktree_name(branch));
    let mut now = 100;
    let mut step = |run: &mut Run, seen: &Observed| {
        now += 1;
        engine::step(run, seen, now, wt)
    };
    let mut advance = |run: &mut Run| {
        let seen = files::observe(run);
        engine::step(run, &seen, 200, |b| {
            dir.path().join("wt").join(engine::worktree_name(b))
        })
    };

    assert_eq!(
        step(&mut run, &Observed::default()),
        vec![Action::PrepareTeam]
    );
    let branch = engine::integration_branch(&run);
    let integration =
        futures::executor::block_on(ops::prepare_team(&run, branch.clone(), wt(&branch))).unwrap();
    assert!(files::handoff(&integration.worktree, LEAD_BRIEF).exists());
    let team_dir = integration.worktree.clone();
    assert_eq!(
        engine::apply(&mut run, Outcome::TeamReady(Ok(integration)), 102),
        vec![Action::StartLead]
    );

    files::write(
        &files::handoff(&team_dir, hive_orchestrator::files::PLAN_FILE),
        r#"{"tasks": [{"title": "Add b", "details": "b.txt"}, {"title": "Edit a", "details": "a.txt"}]}"#,
    )
    .unwrap();
    let actions = advance(&mut run);
    assert_eq!(
        actions,
        vec![Action::PrepareTask(1), Action::PrepareTask(2)]
    );
    for n in [1, 2] {
        futures::executor::block_on(ops::prepare_task(&run, n)).unwrap();
        assert!(files::handoff(&run.task(n).unwrap().worktree, TASK_FILE).exists());
        engine::apply(&mut run, Outcome::TaskPrepared(n, Ok(())), 103);
    }

    let w1 = run.task(1).unwrap().worktree.clone();
    let w2 = run.task(2).unwrap().worktree.clone();
    std::fs::write(w1.join("b.txt"), "b\n").unwrap();
    std::fs::write(w1.join("a.txt"), "one\nTWO from part 1\nthree\n").unwrap();
    std::fs::write(w2.join("a.txt"), "one\nTWO from part 2\nthree\n").unwrap();
    for w in [&w1, &w2] {
        files::write(&files::handoff(w, RESULT_FILE), "done").unwrap();
    }
    assert_eq!(
        advance(&mut run),
        vec![Action::StartReviewer(1), Action::StartReviewer(2)]
    );
    for task in run.tasks.clone() {
        futures::executor::block_on(ops::commit_all(&task.worktree, "part")).unwrap();
        let changes = futures::executor::block_on(ops::changes(&task.worktree, &base_sha)).unwrap();
        assert!(changes.files >= 1);
        files::write(&files::handoff(&task.worktree, REVIEW_FILE), "APPROVED\nok").unwrap();
    }
    assert!(advance(&mut run).is_empty());
    assert_eq!(run.status, hive_orchestrator::RunStatus::Merging);

    assert_eq!(
        step(&mut run, &Observed::default()),
        vec![Action::MergeTask(1)]
    );
    let merged = futures::executor::block_on(ops::merge(&team_dir, run.task(1).unwrap()));
    assert_eq!(merged, MergeOutcome::Merged);
    engine::apply(&mut run, Outcome::Merge(1, merged), 110);

    assert_eq!(
        step(&mut run, &Observed::default()),
        vec![Action::MergeTask(2)]
    );
    let conflict = futures::executor::block_on(ops::merge(&team_dir, run.task(2).unwrap()));
    assert_eq!(conflict, MergeOutcome::Conflict);
    assert_eq!(
        engine::apply(&mut run, Outcome::Merge(2, conflict), 111),
        vec![Action::StartLeadMerge(2)]
    );

    std::fs::write(
        team_dir.join("a.txt"),
        "one\nTWO from parts 1 and 2\nthree\n",
    )
    .unwrap();
    git_in(&team_dir, &["add", "a.txt"]);
    git_in(&team_dir, &["commit", "-q", "--no-edit"]);
    files::write(&files::handoff(&team_dir, MERGE_FILE), "kept both").unwrap();
    assert_eq!(advance(&mut run), vec![Action::CheckMerge(2)]);
    let checked =
        futures::executor::block_on(ops::check_merge(&team_dir, &run.task(2).unwrap().branch));
    assert_eq!(checked, MergeOutcome::Merged);
    engine::apply(&mut run, Outcome::Merge(2, checked), 112);
    assert_eq!(step(&mut run, &Observed::default()), vec![Action::Finish]);
    assert_eq!(run.status, hive_orchestrator::RunStatus::Done);

    let log = git_in(&team_dir, &["log", "--oneline", &branch]);
    assert!(log.contains("Merge part 1"), "{log}");
    let files_on_branch = git_in(&team_dir, &["ls-tree", "-r", "--name-only", &branch]);
    assert!(files_on_branch.contains("b.txt"));
    assert!(!files_on_branch.contains(".hive"), "{files_on_branch}");
    assert_eq!(
        std::fs::read_to_string(team_dir.join("a.txt")).unwrap(),
        "one\nTWO from parts 1 and 2\nthree\n"
    );

    let removed = futures::executor::block_on(ops::clean_up(&run)).unwrap();
    assert_eq!(removed, 2);
    assert!(!w1.exists() && !w2.exists());
    let branches = git_in(&repo, &["branch", "--list"]);
    assert!(branches.contains("team"), "{branches}");
    assert!(!branches.contains("1-add-b"), "{branches}");
}
