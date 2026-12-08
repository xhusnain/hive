use std::collections::HashSet;
use std::path::PathBuf;

use super::*;

fn request(agents: Vec<(LaunchAgent, u8)>, use_worktrees: bool) -> LaunchRequest {
    LaunchRequest {
        repo: PathBuf::from("/repo"),
        base: "main".to_string(),
        task: "Fix the login bug!".to_string(),
        agents,
        use_worktrees,
    }
}

fn wt(name: &str) -> PathBuf {
    PathBuf::from("/nonexistent-hive-test/worktrees/repo").join(name)
}

#[test]
fn slug_from_task() {
    assert_eq!(task_slug("Fix the login bug!"), "fix-the-login-bug");
    assert_eq!(task_slug("  --  "), "task");
    assert_eq!(task_slug("Añadir README"), "a-adir-readme");
    let long = task_slug("refactor the whole payment module into smaller services please");
    assert!(long.len() <= 32, "{long}");
    assert!(!long.ends_with('-'), "{long}");
}

#[test]
fn commands_quote_the_task() {
    assert_eq!(LaunchAgent::claude().command("fix it"), "claude 'fix it'");
    assert_eq!(LaunchAgent::builtin("gemini").command("go"), "gemini -i go");
    #[cfg(not(windows))]
    assert_eq!(
        LaunchAgent::builtin("codex").command("don't $(rm -rf) \n now"),
        r#"codex 'don'\''t $(rm -rf) now'"#
    );
    assert_eq!(LaunchAgent::claude().command("  "), "claude");
}

#[test]
fn one_worktree_per_agent_with_unique_branches() {
    let existing: HashSet<String> = ["fix-the-login-bug-claude-1".to_string()].into();
    let slots = plan(
        &request(
            vec![
                (LaunchAgent::claude(), 2),
                (LaunchAgent::builtin("codex"), 1),
            ],
            true,
        ),
        &existing,
        wt,
    );
    let branches: Vec<_> = slots.iter().map(|s| s.branch.clone().unwrap()).collect();
    assert_eq!(
        branches,
        vec![
            "fix-the-login-bug-claude-1-2",
            "fix-the-login-bug-claude-2",
            "fix-the-login-bug-codex"
        ]
    );
    assert_eq!(slots[2].cwd, wt("fix-the-login-bug-codex"));
    assert_eq!(slots[2].command, "codex 'Fix the login bug!'");
}

#[test]
fn shared_directory_without_worktrees() {
    let slots = plan(
        &request(
            vec![
                (LaunchAgent::claude(), 1),
                (LaunchAgent::builtin("codex"), 0),
            ],
            false,
        ),
        &HashSet::new(),
        wt,
    );
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].branch, None);
    assert_eq!(slots[0].cwd, PathBuf::from("/repo"));
    assert_eq!(slots[0].title, "claude");
}

#[test]
fn launch_is_capped() {
    let slots = plan(
        &request(
            vec![
                (LaunchAgent::claude(), 9),
                (LaunchAgent::builtin("codex"), 4),
                (LaunchAgent::builtin("gemini"), 4),
            ],
            false,
        ),
        &HashSet::new(),
        wt,
    );
    assert_eq!(slots.len(), MAX_AGENTS_PER_LAUNCH);
    assert_eq!(
        slots
            .iter()
            .filter(|s| s.agent == LaunchAgent::claude())
            .count(),
        MAX_AGENTS_PER_KIND as usize
    );
}

#[cfg(feature = "local_fs")]
#[test]
fn creates_a_worktree_on_a_new_branch() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "-c",
        "user.email=t@t",
        "-c",
        "user.name=t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "init",
    ]);

    let path = dir.path().join("worktrees/repo/fix-claude");
    futures::executor::block_on(create_worktree(&repo, "main", "fix-claude", &path)).unwrap();
    assert!(path.join(".git").exists());

    // The same branch again fails with a readable error instead of panicking.
    let err = futures::executor::block_on(create_worktree(&repo, "main", "fix-claude", &path))
        .unwrap_err();
    assert!(err.contains("fix-claude"), "{err}");
}

#[test]
fn port_blocks_skip_busy_ports() {
    // 4103 is taken, so the first block (4100-4109) is skipped.
    let blocks = pick_port_blocks(3, |port| port != 4103);
    assert_eq!(blocks, vec![4110, 4120, 4130]);
    assert!(pick_port_blocks(2, |_| false).is_empty());
}

#[test]
fn agent_env_has_ports_and_place() {
    let slots = plan(
        &request(vec![(LaunchAgent::builtin("codex"), 1)], true),
        &HashSet::new(),
        wt,
    );
    let env = agent_env(&slots[0], Some(4110));
    let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    assert_eq!(get("PORT"), Some("4110"));
    assert_eq!(get("HIVE_PORT_RANGE"), Some("4110-4119"));
    assert_eq!(get("HIVE_BRANCH"), Some("fix-the-login-bug-codex"));
    assert!(agent_env(&slots[0], None).iter().all(|(k, _)| k != "PORT"));
}

#[cfg(not(windows))]
#[test]
fn command_gets_env_prefix() {
    let env = vec![
        ("PORT".to_owned(), "4110".to_owned()),
        ("HIVE_AGENT".to_owned(), "a b".to_owned()),
    ];
    assert_eq!(
        command_with_env("claude 'x'", &env),
        "PORT=4110 HIVE_AGENT='a b' claude 'x'"
    );
    assert_eq!(command_with_env("claude", &[]), "claude");
}

#[test]
fn env_files_are_copied_once() {
    let root = std::env::temp_dir().join(format!("hive-envcopy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (repo, worktree) = (root.join("repo"), root.join("wt"));
    std::fs::create_dir_all(repo.join(".env.d")).unwrap();
    std::fs::create_dir_all(&worktree).unwrap();
    for name in [".env", ".env.local", ".env.example", "README.md"] {
        std::fs::write(repo.join(name), name).unwrap();
    }
    std::fs::write(worktree.join(".env.local"), "tracked copy").unwrap();
    assert_eq!(copy_env_files(&repo, &worktree), vec![".env".to_owned()]);
    assert_eq!(
        std::fs::read_to_string(worktree.join(".env.local")).unwrap(),
        "tracked copy"
    );
    let _ = std::fs::remove_dir_all(&root);
}
