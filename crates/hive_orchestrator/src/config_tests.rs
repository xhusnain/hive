use super::*;

#[test]
fn defaults_have_builtin_agents_and_teams() {
    let config = Config::default();
    assert!(config.agent("claude").is_some());
    assert_eq!(
        config.agent("gemini").unwrap().prompt_flag.as_deref(),
        Some("-i")
    );
    assert!(config.team("Claude team").is_some());
}

#[test]
fn parses_custom_agents_and_teams() {
    let text = r#"
[[agent]]
id = "aider"
name = "Aider"
command = "aider"
args = ["--yes-always"]
prompt_flag = "--message"
roles = ["worker"]

[[team]]
name = "Mixed"
lead = "claude"
workers = ["aider", "codex"]
reviewer = "claude"
review_rounds = 2
"#;
    let (config, problems) = Config::parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    let aider = config.agent("aider").unwrap();
    assert!(aider.can(Role::Worker));
    assert!(!aider.can(Role::Lead));
    assert_eq!(
        aider.argv("fix it"),
        vec!["aider", "--yes-always", "--message", "fix it"]
    );
    let team = config.team("Mixed").unwrap();
    assert_eq!(team.workers, vec!["aider", "codex"]);
    assert_eq!(team.review_rounds, 2);
    assert_eq!(
        config
            .agents_for(Role::Lead)
            .filter(|a| a.id == "aider")
            .count(),
        0
    );
}

#[test]
fn custom_agent_overrides_builtin() {
    let (config, problems) = Config::parse(
        "[[agent]]\nid = \"claude\"\nname = \"Claude (auto)\"\ncommand = \"claude\"\nargs = [\"--dangerously-skip-permissions\"]\n",
    );
    assert!(problems.is_empty());
    let claude = config.agent("claude").unwrap();
    assert_eq!(claude.name, "Claude (auto)");
    assert!(!claude.builtin);
    assert_eq!(config.agents.iter().filter(|a| a.id == "claude").count(), 1);
}

#[test]
fn reports_problems_and_keeps_defaults() {
    let (config, problems) = Config::parse("[[agent]\nbroken");
    assert_eq!(problems.len(), 1);
    assert_eq!(config, Config::default());

    let (config, problems) = Config::parse(
        "[[agent]]\nid = \"bad id\"\nname = \"x\"\ncommand = \"x\"\n\n[[team]]\nname = \"T\"\nlead = \"nobody\"\nworkers = [\"claude\"]\n",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(config.team("T").is_none());
}

#[test]
fn argv_collapses_prompt_whitespace() {
    let claude = Config::default().agent("claude").unwrap().clone();
    assert_eq!(claude.argv("a\n  b"), vec!["claude", "a b"]);
    assert_eq!(claude.argv("  "), vec!["claude"]);
}

#[test]
fn saves_a_team_and_reads_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let team = TeamDef {
        name: "Night shift".to_owned(),
        lead: "claude".to_owned(),
        workers: vec!["codex".to_owned(), "codex".to_owned()],
        reviewer: Some("claude".to_owned()),
        review_rounds: 2,
        builtin: false,
    };
    save_team(dir.path(), &team).unwrap();
    let (config, problems) = Config::load(dir.path());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.team("Night shift").unwrap().workers.len(), 2);
    assert!(save_team(dir.path(), &team).is_err());
}

#[test]
fn missing_file_is_not_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let (config, problems) = Config::load(dir.path());
    assert!(problems.is_empty());
    assert_eq!(config, Config::default());
}
