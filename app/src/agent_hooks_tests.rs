use serde_json::json;

use super::*;
use crate::terminal::cli_agent_sessions::event::{CLIAgentEventType, parse_event};

fn roundtrip(
    input: serde_json::Value,
) -> Option<crate::terminal::cli_agent_sessions::event::CLIAgentEvent> {
    let notification = claude_notification(&input)?;
    let body = serde_json::to_string(&notification).unwrap();
    parse_event(Some(CLI_AGENT_NOTIFICATION_SENTINEL), &body)
}

#[test]
fn prompt_submit_carries_prompt_and_project() {
    let event = roundtrip(json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "abc",
        "cwd": "/Users/me/code/shop",
        "prompt": "fix the\nlogin bug"
    }))
    .unwrap();
    assert_eq!(event.event, CLIAgentEventType::PromptSubmit);
    assert_eq!(event.agent, crate::terminal::CLIAgent::Claude);
    assert_eq!(event.project.as_deref(), Some("shop"));
    assert_eq!(event.payload.query.as_deref(), Some("fix the login bug"));
    assert_eq!(
        event.payload.plugin_version.as_deref(),
        Some(HIVE_HOOKS_VERSION)
    );
}

#[test]
fn pre_tool_use_becomes_tool_start_with_small_preview() {
    let big = "x".repeat(100_000);
    let event = roundtrip(json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "/repo/src/main.rs", "content": big }
    }))
    .unwrap();
    assert_eq!(event.event, CLIAgentEventType::ToolStart);
    assert_eq!(event.payload.tool_name.as_deref(), Some("Write"));
    assert_eq!(
        event.payload.tool_input_preview.as_deref(),
        Some("/repo/src/main.rs")
    );
    let n = claude_notification(&json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "/a", "content": "x".repeat(100_000) }
    }))
    .unwrap();
    assert!(serde_json::to_string(&n).unwrap().len() < 1000);
}

#[test]
fn ask_user_question_is_reported_as_question_with_text() {
    let event = roundtrip(json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "AskUserQuestion",
        "tool_input": { "questions": [{ "question": "Use Postgres or SQLite?" }] }
    }))
    .unwrap();
    assert_eq!(event.event, CLIAgentEventType::QuestionAsked);
    assert_eq!(
        event.payload.summary.as_deref(),
        Some("Use Postgres or SQLite?")
    );

    // Its permission request is not reported a second time.
    assert!(
        claude_notification(&json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion"
        }))
        .is_none()
    );
}

#[test]
fn permission_request_summarises_the_command() {
    let event = roundtrip(json!({
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": "rm -rf build" }
    }))
    .unwrap();
    assert_eq!(event.event, CLIAgentEventType::PermissionRequest);
    assert_eq!(
        event.payload.summary.as_deref(),
        Some("Wants to run Bash: rm -rf build")
    );
    assert_eq!(
        event.payload.tool_input_preview.as_deref(),
        Some("rm -rf build")
    );
}

#[test]
fn stop_and_failure() {
    let stop = roundtrip(json!({
        "hook_event_name": "Stop",
        "last_assistant_message": "Done. All tests pass."
    }))
    .unwrap();
    assert_eq!(stop.event, CLIAgentEventType::Stop);
    assert_eq!(
        stop.payload.response.as_deref(),
        Some("Done. All tests pass.")
    );

    assert!(
        claude_notification(&json!({
            "hook_event_name": "Stop",
            "stop_hook_active": true
        }))
        .is_none()
    );

    let failure = roundtrip(json!({
        "hook_event_name": "StopFailure",
        "error": "rate_limit"
    }))
    .unwrap();
    assert_eq!(failure.event, CLIAgentEventType::StopFailure);
    assert_eq!(failure.payload.error_type.as_deref(), Some("rate_limit"));
}

#[test]
fn notifications_only_for_idle_and_elicitation() {
    assert!(
        claude_notification(&json!({
            "hook_event_name": "Notification",
            "notification_type": "permission_prompt",
            "message": "Claude needs your permission"
        }))
        .is_none()
    );
    let event = roundtrip(json!({
        "hook_event_name": "Notification",
        "notification_type": "elicitation_dialog",
        "message": "Pick a server"
    }))
    .unwrap();
    assert_eq!(event.event, CLIAgentEventType::QuestionAsked);
    assert_eq!(event.payload.summary.as_deref(), Some("Pick a server"));
}

#[test]
fn unknown_hooks_are_ignored() {
    assert!(claude_notification(&json!({ "hook_event_name": "PreCompact" })).is_none());
    assert!(claude_notification(&json!({ "foo": 1 })).is_none());
}

#[test]
fn truncate_keeps_one_line() {
    assert_eq!(truncate("a\n b\tc", 10), "a b c");
    assert_eq!(truncate("abcdefghij", 5), "abcd…");
}

#[test]
fn settings_hook_commands_call_hive() {
    let settings = claude_settings();
    let command = settings["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(command.starts_with("\"${HIVE_BIN:-"));
    assert!(command.ends_with("--agent-hook claude"));
    assert_eq!(settings["hooks"]["PreToolUse"][0]["matcher"], "*");
}

fn parsed(
    notification: CLIAgentNotification,
) -> crate::terminal::cli_agent_sessions::event::CLIAgentEvent {
    let body = serde_json::to_string(&notification).unwrap();
    parse_event(Some(CLI_AGENT_NOTIFICATION_SENTINEL), &body).unwrap()
}

#[test]
fn gemini_hooks_map_to_status() {
    use crate::terminal::CLIAgent;
    let prompt = parsed(
        gemini_notification(&json!({
            "hook_event_name": "BeforeAgent",
            "session_id": "g1",
            "cwd": "/code/shop",
            "prompt": "add tests"
        }))
        .unwrap(),
    );
    assert_eq!(prompt.agent, CLIAgent::Gemini);
    assert_eq!(prompt.event, CLIAgentEventType::PromptSubmit);
    assert_eq!(prompt.payload.query.as_deref(), Some("add tests"));

    let tool = parsed(
        gemini_notification(&json!({
            "hook_event_name": "BeforeTool",
            "tool_name": "run_shell_command",
            "tool_input": { "command": "cargo test", "description": "run tests" }
        }))
        .unwrap(),
    );
    assert_eq!(tool.event, CLIAgentEventType::ToolStart);
    assert_eq!(
        tool.payload.tool_input_preview.as_deref(),
        Some("cargo test")
    );

    // The payload Gemini 0.72 sends for a shell permission prompt.
    let permission = parsed(
        gemini_notification(&json!({
            "hook_event_name": "Notification",
            "notification_type": "ToolPermission",
            "message": "Tool Shell requires execution",
            "details": { "type": "exec", "title": "Shell", "command": "rm -rf build", "rootCommand": "rm" }
        }))
        .unwrap(),
    );
    assert_eq!(permission.event, CLIAgentEventType::PermissionRequest);
    assert_eq!(
        permission.payload.summary.as_deref(),
        Some("Wants to run Shell: rm -rf build")
    );

    let stop = parsed(
        gemini_notification(&json!({
            "hook_event_name": "AfterAgent",
            "prompt": "add tests",
            "prompt_response": "Added 3 tests.",
            "stop_hook_active": false
        }))
        .unwrap(),
    );
    assert_eq!(stop.event, CLIAgentEventType::Stop);
    assert_eq!(stop.payload.response.as_deref(), Some("Added 3 tests."));
    assert!(
        gemini_notification(&json!({"hook_event_name": "AfterAgent", "stop_hook_active": true}))
            .is_none()
    );
    assert!(gemini_notification(&json!({"hook_event_name": "BeforeModel"})).is_none());
}

#[test]
fn copilot_hooks_map_to_status() {
    use crate::terminal::CLIAgent;
    // Payloads captured from Copilot CLI 1.0.122, with the event name Hive's
    // hook passes as an argument.
    let tool = parsed(
        copilot_notification(&json!({
            "hook_event_name": "preToolUse",
            "sessionId": "c1",
            "cwd": "/code/shop",
            "toolName": "bash",
            "toolArgs": { "command": "touch marker.txt", "description": "Create marker.txt" }
        }))
        .unwrap(),
    );
    assert_eq!(tool.agent, CLIAgent::Copilot);
    assert_eq!(tool.event, CLIAgentEventType::ToolStart);
    assert_eq!(tool.session_id.as_deref(), Some("c1"));
    assert_eq!(
        tool.payload.tool_input_preview.as_deref(),
        Some("touch marker.txt")
    );

    let permission = parsed(
        copilot_notification(&json!({
            "hook_event_name": "permissionRequest",
            "hookName": "permissionRequest",
            "sessionId": "c1",
            "toolName": "bash",
            "toolInput": { "command": "touch marker.txt" },
            "permissionSuggestions": []
        }))
        .unwrap(),
    );
    assert_eq!(permission.event, CLIAgentEventType::PermissionRequest);
    assert_eq!(
        permission.payload.summary.as_deref(),
        Some("Wants to run bash: touch marker.txt")
    );

    let question = parsed(
        copilot_notification(&json!({
            "hook_event_name": "preToolUse",
            "toolName": "ask_user",
            "toolArgs": { "question": "Which database?" }
        }))
        .unwrap(),
    );
    assert_eq!(question.event, CLIAgentEventType::QuestionAsked);
    assert_eq!(question.payload.summary.as_deref(), Some("Which database?"));

    let stop = parsed(
        copilot_notification(&json!({
            "hook_event_name": "agentStop",
            "sessionId": "c1",
            "transcriptPath": "/tmp/events.jsonl",
            "stopReason": "end_turn"
        }))
        .unwrap(),
    );
    assert_eq!(stop.event, CLIAgentEventType::Stop);
    assert!(copilot_notification(&json!({"hook_event_name": "sessionEnd"})).is_none());
    assert!(copilot_notification(&json!({"toolName": "bash"})).is_none());
}

#[test]
fn aider_waiting_is_a_stop() {
    let event = parsed(aider_notification());
    assert_eq!(event.agent, crate::terminal::CLIAgent::Aider);
    assert_eq!(event.event, CLIAgentEventType::Stop);
}

#[test]
fn install_writes_every_wrapper_and_config() {
    let dir = std::env::temp_dir().join(format!("hive-hooks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_into(&dir).unwrap();
    for agent in SHIMMED_AGENTS {
        let script = std::fs::read_to_string(dir.join("bin").join(agent)).unwrap();
        assert!(script.starts_with("#!/bin/sh"));
        assert!(script.contains(&format!("\"$dir/{agent}\"")), "{agent}");
        assert!(!script.contains("{{AGENT}}"), "{agent}");
        assert!(script.contains("HIVE_DISABLE_AGENT_HOOKS"), "{agent}");
    }
    #[cfg(unix)]
    {
        let hive = std::fs::read_to_string(dir.join("bin/hive")).unwrap();
        assert!(hive.contains("exec \"$HIVE_BIN\" \"$@\""));
    }
    let gemini: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("gemini-extension/hooks/hooks.json")).unwrap(),
    )
    .unwrap();
    // Silent outside Hive: only runs when HIVE_BIN is set.
    assert_eq!(
        gemini["hooks"]["Notification"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap(),
        "[ -n \"$HIVE_BIN\" ] && \"$HIVE_BIN\" --agent-hook gemini || true"
    );
    assert!(dir.join("gemini-extension/gemini-extension.json").exists());
    let copilot: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("copilot-plugin/hooks/hooks.json")).unwrap(),
    )
    .unwrap();
    assert!(
        copilot["hooks"]["permissionRequest"][0]["bash"]
            .as_str()
            .unwrap()
            .ends_with("--agent-hook copilot permissionRequest")
    );
    let v1: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("opencode-v1.json")).unwrap())
            .unwrap();
    let plugin = v1["plugin"][0].as_str().unwrap();
    assert!(Path::new(plugin).join("dist/index.js").exists());
    assert!(dir.join("opencode-plugin/v2/dist/tui.js").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes the wrappers into `$HIVE_E2E_HOOKS_DIR`, for trying them with real
/// agents: `HIVE_E2E_HOOKS_DIR=/tmp/h cargo test -p warp --lib e2e_install -- --ignored`.
#[test]
#[ignore]
fn e2e_install() {
    let dir = std::env::var("HIVE_E2E_HOOKS_DIR").expect("set HIVE_E2E_HOOKS_DIR");
    install_into(Path::new(&dir)).unwrap();
}

#[test]
fn hook_commands_suit_each_platform() {
    assert_eq!(
        hook_command_for(
            "/Applications/Hive.app/Contents/MacOS/hive",
            false,
            "claude"
        ),
        "\"${HIVE_BIN:-/Applications/Hive.app/Contents/MacOS/hive}\" --agent-hook claude"
    );
    // Windows: cmd and Git Bash both run a quoted path with forward slashes.
    assert_eq!(
        hook_command_for(
            r"C:\Users\Ann Lee\AppData\Local\Programs\Hive\hive.exe",
            true,
            "claude"
        ),
        "\"C:/Users/Ann Lee/AppData/Local/Programs/Hive/hive.exe\" --agent-hook claude"
    );
    assert_eq!(
        powershell_hook_command(r"C:\Program Files\O'Neil\hive.exe", "copilot"),
        r"& 'C:\Program Files\O''Neil\hive.exe' --agent-hook copilot"
    );
}
