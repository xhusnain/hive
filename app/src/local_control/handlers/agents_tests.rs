use ::local_control::protocol::{AgentCount, AgentStartParams};

use super::*;

fn params(repo: &str, agents: Vec<(&str, u8)>) -> AgentStartParams {
    AgentStartParams {
        repo: repo.to_string(),
        base: None,
        task: "fix the login bug".to_string(),
        agents: agents
            .into_iter()
            .map(|(agent, count)| AgentCount {
                agent: agent.to_string(),
                count,
            })
            .collect(),
        worktrees: true,
    }
}

fn temp_repo() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

#[test]
fn input_bytes_flattens_lines_and_presses_enter() {
    assert_eq!(
        input_bytes(" yes\nplease ", true, &[]).unwrap(),
        b"yes please\r"
    );
    assert_eq!(input_bytes("y", false, &[]).unwrap(), b"y");
    assert!(input_bytes("  \n", true, &[]).is_err());
}

#[test]
fn input_bytes_presses_keys_instead_of_enter() {
    let keys = |names: &[&str]| names.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    assert_eq!(
        input_bytes("", true, &keys(&["down", "Enter"])).unwrap(),
        b"\x1b[B\r"
    );
    assert_eq!(input_bytes("ok", true, &keys(&["esc"])).unwrap(), b"ok\x1b");
    assert!(input_bytes("", true, &keys(&["f13"])).is_err());
}

#[test]
fn agent_ids_are_numbers() {
    assert_eq!(parse_agent_id(" 42 ").unwrap(), EntityId::from_usize(42));
    assert!(parse_agent_id("claude").is_err());
}

#[test]
fn launch_request_maps_agents_and_defaults_base() {
    let request = launch_request(params(
        &temp_repo(),
        vec![("Claude", 2), ("codex", 0), ("gemini", 1)],
    ))
    .unwrap();
    assert_eq!(
        request.agents,
        vec![
            (LaunchAgent::claude(), 2),
            (LaunchAgent::builtin("gemini"), 1)
        ]
    );
    assert_eq!(request.base, "HEAD");
    assert!(request.use_worktrees);
}

#[test]
fn launch_request_caps_and_rejects() {
    let capped = launch_request(params(&temp_repo(), vec![("claude", 9)])).unwrap();
    assert_eq!(
        capped.agents,
        vec![(LaunchAgent::claude(), MAX_AGENTS_PER_KIND)]
    );
    assert!(
        launch_request(params(
            &temp_repo(),
            vec![("claude", 4), ("codex", 4), ("gemini", 1)]
        ))
        .is_err()
    );
    assert!(launch_request(params(&temp_repo(), vec![("cursor", 1)])).is_err());
    assert!(launch_request(params(&temp_repo(), vec![("claude", 0)])).is_err());
    assert!(launch_request(params("relative/path", vec![("claude", 1)])).is_err());
    let mut empty_task = params(&temp_repo(), vec![("claude", 1)]);
    empty_task.task = "  ".to_string();
    assert!(launch_request(empty_task).is_err());
}

#[test]
fn start_params_default_worktrees_on() {
    let parsed: AgentStartParams = serde_json::from_value(serde_json::json!({
        "repo": "/tmp", "task": "t", "agents": [{"agent": "claude", "count": 1}]
    }))
    .unwrap();
    assert!(parsed.worktrees);
    assert_eq!(parsed.base, None);
}
