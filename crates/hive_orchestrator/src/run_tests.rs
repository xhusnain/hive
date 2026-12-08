use super::*;
use crate::config::Config;

pub(crate) fn team() -> Team {
    let config = Config::default();
    Team::resolve(config.team("Claude and Codex").unwrap(), &config).unwrap()
}

#[test]
fn team_summary_counts_workers() {
    let config = Config::default();
    let team = Team::resolve(config.team("Claude team").unwrap(), &config).unwrap();
    assert_eq!(
        team.summary(),
        "Lead Claude Code · Workers 2× Claude Code · Reviewer Claude Code"
    );
}

#[test]
fn resolve_rejects_unknown_agents() {
    let def = TeamDef {
        name: "x".into(),
        lead: "nobody".into(),
        workers: vec!["claude".into()],
        reviewer: None,
        review_rounds: 1,
        builtin: false,
    };
    assert!(Team::resolve(&def, &Config::default()).is_err());
}

#[test]
fn new_run_logs_its_start_and_round_trips() {
    let run = Run::new(
        run_id(100, "Add dark mode!"),
        "Add dark mode!".into(),
        "/repo".into(),
        "main".into(),
        "abc".into(),
        team(),
        100,
    );
    assert_eq!(run.id, "100-add-dark-mode");
    assert_eq!(run.status, RunStatus::Starting);
    assert_eq!(run.events.len(), 1);
    let json = serde_json::to_string(&run).unwrap();
    let back: Run = serde_json::from_str(&json).unwrap();
    assert_eq!(back, run);
}

#[test]
fn slug_is_branch_safe() {
    assert_eq!(slug("Fix the login bug!", 32), "fix-the-login-bug");
    assert_eq!(slug("***", 32), "task");
    assert!(slug("a very long title that keeps going and going", 12).len() <= 12);
}
