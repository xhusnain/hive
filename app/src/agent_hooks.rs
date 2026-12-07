//! Hive's built-in status hooks for CLI coding agents.
//!
//! Hive tracks what each agent in a terminal is doing (working, waiting for
//! permission, asking a question, done, failed, and the tool it is running)
//! from structured OSC 777 `warp://cli-agent` events. Agents only send those
//! events through hooks, so Hive installs its own:
//!
//! - On startup, [`install`] writes a `claude` wrapper into
//!   `<data dir>/agent-hooks/bin` and a hooks settings file next to it. The
//!   shell bootstrap puts that folder first on `PATH` inside Hive terminals
//!   (after the user's rc files), so typing `claude` runs the wrapper. The
//!   wrapper adds `--settings <hooks file>` for that one session; the user's own
//!   Claude settings, hooks and plugins are left untouched (Claude merges hooks
//!   from `--settings` with the user's).
//! - Each hook runs `hive --agent-hook claude`, handled by
//!   [`run_hook_if_requested`] before the app starts. It reads the hook's JSON
//!   from stdin, turns it into a `warp://cli-agent` event and writes it to the
//!   terminal, where the normal CLI agent pipeline picks it up.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use warp_core::cli_agent_protocol::{CLIAgentNotification, CLI_AGENT_NOTIFICATION_SENTINEL};

/// First argument that switches the `hive` executable into hook mode.
pub const AGENT_HOOK_ARG: &str = "--agent-hook";

/// `plugin_version` reported by Hive's hooks. The plugin install/update chips
/// are hidden for sessions that report it.
pub const HIVE_HOOKS_VERSION: &str = "hive-hooks-1";

/// Environment variable naming the folder with the agent wrappers. Set in every
/// local Hive terminal; the shell bootstrap moves it to the front of `PATH`.
pub const AGENT_SHIMS_ENV: &str = "HIVE_AGENT_SHIMS";

/// Environment variable with the path of the running `hive` executable, used
/// by the hook commands.
pub const HIVE_BIN_ENV: &str = "HIVE_BIN";

/// Longest text kept for prompts, responses and summaries.
const MAX_TEXT_CHARS: usize = 300;
/// Longest tool input preview kept.
const MAX_PREVIEW_CHARS: usize = 160;
/// Most hook input read from stdin. Larger payloads (huge file writes) are cut,
/// which only loses the tool input preview.
const MAX_STDIN_BYTES: u64 = 8 * 1024 * 1024;

/// Whether Hive's own hooks cover this agent, so the Warp plugin is not needed.
pub fn covers_agent(agent: crate::terminal::CLIAgent) -> bool {
    matches!(agent, crate::terminal::CLIAgent::Claude)
}

/// Whether a reported plugin version comes from Hive's hooks.
pub fn is_hive_hooks_version(version: Option<&str>) -> bool {
    version.is_some_and(|v| v.starts_with("hive-hooks"))
}

/// The folder holding the agent wrappers and hook settings.
pub fn hooks_dir() -> PathBuf {
    warp_core::paths::data_dir().join("agent-hooks")
}

/// The folder put first on `PATH` in Hive terminals.
pub fn shims_dir() -> PathBuf {
    hooks_dir().join("bin")
}

/// Runs the hook processor when the executable was started as
/// `hive --agent-hook <agent>`. Returns `None` for a normal launch.
pub fn run_hook_if_requested() -> Option<anyhow::Result<()>> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != AGENT_HOOK_ARG {
        return None;
    }
    let agent = args
        .next()
        .and_then(|a| a.into_string().ok())
        .unwrap_or_default();
    Some(run_hook(&agent))
}

fn run_hook(agent: &str) -> anyhow::Result<()> {
    let mut input = String::new();
    // A hook must never fail the agent: read what we can and carry on.
    let _ = std::io::stdin()
        .take(MAX_STDIN_BYTES)
        .read_to_string(&mut input);
    let Ok(value) = serde_json::from_str::<Value>(&input) else {
        return Ok(());
    };
    let notification = match agent {
        "claude" => claude_notification(&value),
        _ => None,
    };
    if let Some(notification) = notification {
        emit(&notification, agent == "claude");
    }
    Ok(())
}

/// Writes the event to the terminal. Claude Code 2.1.141+ can also deliver it
/// through the hook's `terminalSequence` output when there is no controlling
/// terminal.
fn emit(notification: &CLIAgentNotification, can_use_terminal_sequence: bool) {
    let Ok(body) = serde_json::to_string(notification) else {
        return;
    };
    let sequence = format!("\x1b]777;notify;{CLI_AGENT_NOTIFICATION_SENTINEL};{body}\x07");

    #[cfg(unix)]
    {
        if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty")
            && tty.write_all(sequence.as_bytes()).is_ok()
        {
            let _ = tty.flush();
            return;
        }
    }

    if can_use_terminal_sequence {
        let output = serde_json::json!({ "terminalSequence": sequence });
        let mut stdout = std::io::stdout();
        let _ = writeln!(stdout, "{output}");
        let _ = stdout.flush();
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Cuts `text` to `max` characters on one line, adding "…" when shortened.
pub(crate) fn truncate(text: &str, max: usize) -> String {
    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.chars().count() <= max {
        return single_line;
    }
    let mut cut: String = single_line.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The most telling part of a tool's input: the command, file, pattern or URL.
pub(crate) fn tool_input_preview(tool_input: &Value) -> Option<String> {
    const KEYS: &[&str] = &[
        "command",
        "file_path",
        "notebook_path",
        "path",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
    ];
    KEYS.iter()
        .find_map(|key| str_field(tool_input, key))
        .map(|s| truncate(s, MAX_PREVIEW_CHARS))
}

/// A small copy of the tool input carrying only the preview, so large inputs
/// (whole files being written) never reach the terminal stream.
fn compact_tool_input(tool_input: Option<&Value>) -> Option<Value> {
    let preview = tool_input_preview(tool_input?)?;
    let key = if tool_input?.get("command").is_some() {
        "command"
    } else {
        "file_path"
    };
    Some(serde_json::json!({ key: preview }))
}

/// The first question text of Claude's `AskUserQuestion` tool input.
fn first_question(tool_input: Option<&Value>) -> Option<String> {
    let questions = tool_input?.get("questions")?.as_array()?;
    let question = questions.first()?;
    str_field(question, "question").map(|q| truncate(q, MAX_TEXT_CHARS))
}

fn base_notification(input: &Value, event: &str) -> CLIAgentNotification {
    let mut n = CLIAgentNotification::new("claude", event);
    n.session_id = str_field(input, "session_id").map(str::to_owned);
    n.cwd = str_field(input, "cwd").map(str::to_owned);
    n.project = n.cwd.as_deref().and_then(|cwd| {
        Path::new(cwd)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    n.transcript_path = str_field(input, "transcript_path").map(str::to_owned);
    n.plugin_version = Some(HIVE_HOOKS_VERSION.to_owned());
    n
}

/// Turns a Claude Code hook payload into a Hive CLI agent event.
pub(crate) fn claude_notification(input: &Value) -> Option<CLIAgentNotification> {
    let hook = str_field(input, "hook_event_name")?;
    let tool_name = str_field(input, "tool_name");
    let tool_input = input.get("tool_input");

    let notification = match hook {
        "SessionStart" => base_notification(input, "session_start"),
        "UserPromptSubmit" => {
            let mut n = base_notification(input, "prompt_submit");
            n.query = str_field(input, "prompt").map(|p| truncate(p, MAX_TEXT_CHARS));
            n
        }
        "PreToolUse" => match tool_name {
            // Claude shows these as questions to the user, without a
            // permission prompt when permissions are bypassed.
            Some("AskUserQuestion") => {
                let mut n = base_notification(input, "question_asked");
                n.summary = first_question(tool_input).or(Some("Has a question for you".into()));
                n
            }
            Some("ExitPlanMode") => {
                let mut n = base_notification(input, "question_asked");
                n.summary = Some("Plan ready for your approval".to_owned());
                n
            }
            _ => {
                let mut n = base_notification(input, "tool_start");
                n.tool_name = tool_name.map(str::to_owned);
                n.tool_input = compact_tool_input(tool_input);
                n
            }
        },
        "PermissionRequest" => {
            // AskUserQuestion and ExitPlanMode are already reported as questions.
            if matches!(tool_name, Some("AskUserQuestion" | "ExitPlanMode")) {
                return None;
            }
            let name = tool_name.unwrap_or("a tool");
            let preview = tool_input.and_then(tool_input_preview);
            let mut n = base_notification(input, "permission_request");
            n.summary = Some(match &preview {
                Some(preview) => format!("Wants to run {name}: {preview}"),
                None => format!("Wants to run {name}"),
            });
            n.tool_name = tool_name.map(str::to_owned);
            n.tool_input = compact_tool_input(tool_input);
            n
        }
        "PostToolUse" | "PostToolUseFailure" => {
            let mut n = base_notification(input, "tool_complete");
            n.tool_name = tool_name.map(str::to_owned);
            n
        }
        "Notification" => match str_field(input, "notification_type") {
            Some("idle_prompt") => base_notification(input, "idle_prompt"),
            Some("elicitation_dialog") => {
                let mut n = base_notification(input, "question_asked");
                n.summary = str_field(input, "message").map(|m| truncate(m, MAX_TEXT_CHARS));
                n
            }
            // Permission prompts are reported by PermissionRequest, with the tool.
            _ => return None,
        },
        "Stop" => {
            if input
                .get("stop_hook_active")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return None;
            }
            let mut n = base_notification(input, "stop");
            n.response =
                str_field(input, "last_assistant_message").map(|m| truncate(m, MAX_TEXT_CHARS));
            n
        }
        "StopFailure" => {
            let mut n = base_notification(input, "stop_failure");
            n.error_type = str_field(input, "error").map(str::to_owned);
            n.response = str_field(input, "error_message")
                .or_else(|| str_field(input, "message"))
                .map(|m| truncate(m, MAX_TEXT_CHARS));
            n
        }
        _ => return None,
    };
    Some(notification)
}

/// The `claude` wrapper put on `PATH` in Hive terminals.
const CLAUDE_SHIM: &str = r#"#!/bin/sh
# Hive: runs Claude Code with Hive's status hooks for this session only.
# Your own Claude settings, hooks and plugins are not changed.
# Set HIVE_DISABLE_AGENT_HOOKS=1 to run Claude without them.
shim_dir=$(cd "$(dirname "$0")" && pwd)
real=""
old_ifs=$IFS
IFS=:
for dir in $PATH; do
  [ -z "$dir" ] && continue
  [ "$(cd "$dir" 2>/dev/null && pwd)" = "$shim_dir" ] && continue
  if [ -x "$dir/claude" ] && [ ! -d "$dir/claude" ]; then
    real="$dir/claude"
    break
  fi
done
IFS=$old_ifs
if [ -z "$real" ]; then
  echo "claude: command not found" >&2
  exit 127
fi
if [ -n "$HIVE_DISABLE_AGENT_HOOKS" ] || [ ! -f "$shim_dir/../claude-settings.json" ]; then
  exec "$real" "$@"
fi
# Subcommands that don't start a session run unchanged.
case "$1" in
  -v|--version|-h|--help|mcp|config|update|upgrade|install|doctor|plugin|plugins|setup-token|migrate-installer|auth|login|logout)
    exec "$real" "$@" ;;
esac
# Hive's hooks report this session; keep Warp's plugin quiet so events aren't doubled.
unset WARP_CLI_AGENT_PROTOCOL_VERSION
exec "$real" --settings "$shim_dir/../claude-settings.json" "$@"
"#;

fn hook_command(agent: &str) -> String {
    let fallback = std::env::current_exe()
        .ok()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "hive".to_owned());
    // Prefer the executable of the Hive that opened this terminal.
    format!(
        "\"${{{HIVE_BIN_ENV}:-{}}}\" {AGENT_HOOK_ARG} {agent}",
        fallback.replace('"', "\\\"")
    )
}

/// The `--settings` file with Hive's Claude Code hooks.
fn claude_settings() -> Value {
    let command = hook_command("claude");
    let hook = |matcher: Option<&str>, timeout: u64| {
        let mut entry = serde_json::json!({
            "hooks": [{ "type": "command", "command": command, "timeout": timeout }]
        });
        if let Some(matcher) = matcher {
            entry["matcher"] = Value::String(matcher.to_owned());
        }
        Value::Array(vec![entry])
    };
    serde_json::json!({
        "hooks": {
            "SessionStart": hook(None, 5),
            "UserPromptSubmit": hook(None, 5),
            "PreToolUse": hook(Some("*"), 5),
            "PermissionRequest": hook(Some("*"), 5),
            "PostToolUse": hook(Some("*"), 5),
            "PostToolUseFailure": hook(Some("*"), 5),
            "Notification": hook(Some("idle_prompt|elicitation_dialog"), 5),
            "Stop": hook(None, 5),
            "StopFailure": hook(None, 5),
        }
    })
}

fn write_if_changed(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|existing| existing == contents) {
        return Ok(());
    }
    // Write next to the target and rename, so a running shell never sees a
    // half-written wrapper.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

/// Writes the agent wrappers and hook settings. Called at app startup.
pub fn install() -> std::io::Result<()> {
    let dir = hooks_dir();
    let bin = shims_dir();
    std::fs::create_dir_all(&bin)?;

    let settings = serde_json::to_vec_pretty(&claude_settings())?;
    write_if_changed(&dir.join("claude-settings.json"), &settings)?;

    let shim = bin.join("claude");
    write_if_changed(&shim, CLAUDE_SHIM.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "agent_hooks_tests.rs"]
mod tests;
