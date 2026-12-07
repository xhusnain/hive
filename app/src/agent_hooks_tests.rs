use serde_json::json;

use super::*;
use crate::terminal::cli_agent_sessions::event::{parse_event, CLIAgentEventType};

fn roundtrip(input: serde_json::Value) -> Option<crate::terminal::cli_agent_sessions::event::CLIAgentEvent> {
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
    assert_eq!(event.payload.plugin_version.as_deref(), Some(HIVE_HOOKS_VERSION));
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
    assert_eq!(event.payload.summary.as_deref(), Some("Use Postgres or SQLite?"));

    // Its permission request is not reported a second time.
    assert!(claude_notification(&json!({
        "hook_event_name": "PermissionRequest",
        "tool_name": "AskUserQuestion"
    }))
    .is_none());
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
    assert_eq!(event.payload.tool_input_preview.as_deref(), Some("rm -rf build"));
}

#[test]
fn stop_and_failure() {
    let stop = roundtrip(json!({
        "hook_event_name": "Stop",
        "last_assistant_message": "Done. All tests pass."
    }))
    .unwrap();
    assert_eq!(stop.event, CLIAgentEventType::Stop);
    assert_eq!(stop.payload.response.as_deref(), Some("Done. All tests pass."));

    assert!(claude_notification(&json!({
        "hook_event_name": "Stop",
        "stop_hook_active": true
    }))
    .is_none());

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
    assert!(claude_notification(&json!({
        "hook_event_name": "Notification",
        "notification_type": "permission_prompt",
        "message": "Claude needs your permission"
    }))
    .is_none());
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
