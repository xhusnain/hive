use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hive-review-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn record(repo: &Path, id: &str, created_at: u64, states: &[AgentState]) -> RunRecord {
    RunRecord {
        id: id.to_string(),
        task: "Fix the login bug".to_string(),
        repo: repo.to_path_buf(),
        base: "main".to_string(),
        base_sha: "0123456789abcdef".to_string(),
        created_at,
        agents: states
            .iter()
            .enumerate()
            .map(|(i, &state)| RunAgent {
                agent: "Claude Code".to_string(),
                branch: format!("fix-claude-{i}"),
                worktree: repo.join(format!("wt-{i}")),
                state,
            })
            .collect(),
    }
}

#[test]
fn numstat_counts_lines_and_binaries() {
    let out = "10\t2\tsrc/a.rs\n-\t-\tlogo.png\n0\t5\tsrc/old.rs\n";
    let files = parse_numstat(out);
    assert_eq!(files.len(), 3);
    assert_eq!(files[1].insertions, None);
    let changes = AgentChanges {
        files,
        untracked: vec!["src/new.rs".to_string()],
    };
    assert_eq!(changes.file_count(), 4);
    assert_eq!(changes.insertions(), 10);
    assert_eq!(changes.deletions(), 7);
    assert_eq!(changes.summary(), "4 files · +10 −7");
    assert_eq!(AgentChanges::default().summary(), "No changes");
}

#[test]
fn overlap_lists_files_touched_by_two_agents() {
    let a = AgentChanges {
        files: parse_numstat("1\t1\tsrc/login.rs\n1\t0\tsrc/a.rs\n"),
        untracked: vec![],
    };
    let b = AgentChanges {
        files: parse_numstat("3\t0\tsrc/login.rs\n"),
        untracked: vec!["src/a.rs".to_string()],
    };
    let c = AgentChanges {
        files: parse_numstat("3\t0\tREADME.md\n"),
        untracked: vec![],
    };
    let overlap = overlaps([(0, &a), (1, &b), (2, &c)]);
    assert_eq!(overlap.len(), 2);
    assert_eq!(overlap["src/login.rs"], vec![0, 1]);
    assert_eq!(overlap["src/a.rs"], vec![0, 1]);
}

#[test]
fn common_dir_of_main_checkout_and_linked_worktree() {
    let root = temp_dir("common");
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git/worktrees/wt")).unwrap();
    std::fs::write(repo.join(".git/worktrees/wt/commondir"), "../..\n").unwrap();
    let wt = root.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(
        wt.join(".git"),
        format!("gitdir: {}\n", repo.join(".git/worktrees/wt").display()),
    )
    .unwrap();

    let main = git_common_dir(&repo).unwrap();
    let linked = git_common_dir(&wt).unwrap();
    assert_eq!(main.canonicalize().unwrap(), linked.canonicalize().unwrap());
    assert!(git_common_dir(&root).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn saved_runs_load_newest_first_and_skip_finished_ones() {
    let repo = temp_dir("runs");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    save_run(&record(&repo, "100-a", 100, &[AgentState::Open])).unwrap();
    save_run(&record(
        &repo,
        "300-c",
        300,
        &[AgentState::Merged, AgentState::Open],
    ))
    .unwrap();
    save_run(&record(&repo, "200-b", 200, &[AgentState::Discarded])).unwrap();

    let runs = load_open_runs(&repo);
    let ids: Vec<&str> = runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["300-c", "100-a"]);
    assert_eq!(runs[0].agents[0].state, AgentState::Merged);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn labels_and_messages() {
    assert_eq!(run_id(42, "Fix the login bug!"), "42-fix-the-login-bug");
    assert_eq!(age_label(1000, 1030), "just now");
    assert_eq!(age_label(1000, 1000 + 300), "5m ago");
    assert_eq!(age_label(1000, 1000 + 7200), "2h ago");
    assert_eq!(age_label(1000, 1000 + 2 * 86400), "2d ago");
    assert!(commit_message("Fix\nthe   bug", "Codex").starts_with("Fix the bug\n\nWork by Codex"));
    assert!(commit_message("", "Codex").starts_with("Agent work"));
    assert_eq!(diff_command("abc"), "git status --short && git diff abc");
}

#[cfg(feature = "local_fs")]
mod git_flow {
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Hive Test",
                "-c",
                "user.email=test@example.com",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Hive Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Hive Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A repo on `main` with one commit and two agent worktrees.
    fn setup(name: &str) -> (PathBuf, RunRecord) {
        let root = temp_dir(name);
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Hive Test"]);
        git(&repo, &["config", "user.email", "test@example.com"]);
        std::fs::write(repo.join("app.txt"), "one\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let base_sha = git(&repo, &["rev-parse", "HEAD"]);
        let mut agents = Vec::new();
        for branch in ["task-claude", "task-codex"] {
            let wt = root.join(branch);
            git(
                &repo,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    branch,
                    wt.to_str().unwrap(),
                    "main",
                ],
            );
            agents.push(RunAgent {
                agent: "Claude Code".to_string(),
                branch: branch.to_string(),
                worktree: wt,
                state: AgentState::Open,
            });
        }
        let record = RunRecord {
            id: "1-task".to_string(),
            task: "Change app".to_string(),
            repo: repo.clone(),
            base: "main".to_string(),
            base_sha,
            created_at: 1,
            agents,
        };
        save_run(&record).unwrap();
        (root, record)
    }

    #[test]
    fn counts_merges_and_discards() {
        let (root, record) = setup("flow");
        let repo = record.repo.clone();
        let claude = record.agents[0].worktree.clone();
        let codex = record.agents[1].worktree.clone();
        std::fs::write(claude.join("app.txt"), "one\ntwo\n").unwrap();
        std::fs::write(claude.join("new.txt"), "new\n").unwrap();
        std::fs::write(codex.join("app.txt"), "uno\n").unwrap();

        std::fs::write(claude.join(".gitignore"), ".env\n").unwrap();
        std::fs::write(claude.join(".env"), "SECRET=1\n").unwrap();
        assert_eq!(
            futures::executor::block_on(ops::ignored_files(&claude)).unwrap(),
            [".env"]
        );
        std::fs::remove_file(claude.join(".gitignore")).unwrap();
        std::fs::remove_file(claude.join(".env")).unwrap();
        let changes =
            futures::executor::block_on(ops::agent_changes(&claude, &record.base_sha)).unwrap();
        assert_eq!(changes.summary(), "2 files · +1 −0");
        let other =
            futures::executor::block_on(ops::agent_changes(&codex, &record.base_sha)).unwrap();
        assert_eq!(overlaps([(0, &changes), (1, &other)]).len(), 1);

        // Merge commits Claude's uncommitted work and merges it into main.
        let msg = futures::executor::block_on(ops::merge_agent(record.clone(), 0)).unwrap();
        assert_eq!(msg, "Merged task-claude into main");
        assert_eq!(
            std::fs::read_to_string(repo.join("app.txt")).unwrap(),
            "one\ntwo\n"
        );
        assert!(repo.join("new.txt").exists());

        // Codex's edit now conflicts: nothing changes and main stays clean.
        let record = load_open_runs(&repo).remove(0);
        assert_eq!(record.agents[0].state, AgentState::Merged);
        let err = futures::executor::block_on(ops::merge_agent(record.clone(), 1)).unwrap_err();
        assert!(err.contains("conflicts"), "{err}");
        assert_eq!(git(&repo, &["status", "--porcelain"]), "");

        // Discard removes the worktree and branch; the run is then finished.
        futures::executor::block_on(ops::discard_agent(record.clone(), 1)).unwrap();
        assert!(!codex.exists());
        assert_eq!(git(&repo, &["branch", "--list", "task-codex"]), "");
        assert!(load_open_runs(&repo).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_refuses_a_dirty_or_wrong_checkout() {
        let (root, record) = setup("refuse");
        let repo = record.repo.clone();
        std::fs::write(record.agents[0].worktree.join("app.txt"), "two\n").unwrap();

        std::fs::write(repo.join("app.txt"), "local edit\n").unwrap();
        let err = futures::executor::block_on(ops::merge_agent(record.clone(), 0)).unwrap_err();
        assert!(err.contains("uncommitted changes"), "{err}");
        git(&repo, &["checkout", "-q", "--", "app.txt"]);

        git(&repo, &["checkout", "-q", "-b", "other"]);
        let err = futures::executor::block_on(ops::merge_agent(record.clone(), 0)).unwrap_err();
        assert!(err.contains("Switch it to main"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn pull_request_command_and_ignored_files() {
    assert_eq!(
        pull_request_command("fix-claude", "main").unwrap(),
        "git push -u origin fix-claude && gh pr create --fill --head fix-claude --base main"
    );
    assert_eq!(
        pull_request_command("fix-claude", "weird branch;rm").unwrap(),
        "git push -u origin fix-claude && gh pr create --fill --head fix-claude"
    );
    assert!(pull_request_command("x; rm -rf /", "main").is_none());
    assert!(pull_request_command("--force", "main").is_none());
    assert_eq!(
        ignored_files(".env\nnode_modules/\ntarget/\nsecrets/key.pem\n"),
        [".env", "secrets/key.pem"]
    );
}
