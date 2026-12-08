//! Hive's built-in status hooks for CLI coding agents.
//!
//! Hive tracks what each agent in a terminal is doing (working, waiting for
//! permission, asking a question, done, failed, and the tool it is running)
//! from structured OSC 777 `warp://cli-agent` events. Agents only send those
//! events through hooks or plugins, so Hive brings its own, without changing
//! the user's agent settings:
//!
//! - On startup, [`install`] writes wrappers into `<data dir>/agent-hooks/bin`
//!   and the files they load next to it. The shell bootstrap puts that folder
//!   first on `PATH` inside Hive terminals, so typing `claude` runs the wrapper,
//!   which adds Hive's hooks for that one session:
//!   - Claude Code: `--settings <hooks file>` (merged with the user's hooks).
//!   - Copilot CLI: `--plugin-dir <Hive's plugin>` with hooks.
//!   - OpenCode: `OPENCODE_CONFIG` naming an extra config that loads Warp's
//!     MIT-licensed status plugin (resources/agent-hooks/opencode).
//!   - Aider: `--notifications-command`, run whenever Aider waits for the user.
//! - Gemini CLI only reads hooks from the user's own settings or extensions,
//!   so its status needs Hive's extension, linked when the user clicks Install
//!   (plugin_manager/gemini.rs). Its hooks do nothing outside Hive.
//! - Each hook runs `hive --agent-hook <agent> [event]`, handled by
//!   [`run_hook_if_requested`] before the app starts. It reads the hook's JSON
//!   from stdin, turns it into a `warp://cli-agent` event and writes it to the
//!   terminal, where the normal CLI agent pipeline picks it up.
//! - Codex reports its own status (OSC 7501), so it needs no wrapper.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use warp_core::cli_agent_protocol::{CLI_AGENT_NOTIFICATION_SENTINEL, CLIAgentNotification};

/// First argument that switches the `hive` executable into hook mode.
pub const AGENT_HOOK_ARG: &str = "--agent-hook";

/// `plugin_version` reported by Hive's hooks. The plugin install/update chips
/// are hidden for sessions that report it.
pub const HIVE_HOOKS_VERSION: &str = "hive-hooks-1";

/// Environment variable with the path of the running `hive` executable, used
/// by the hook commands.
pub const HIVE_BIN_ENV: &str = "HIVE_BIN";

/// Terminal device the agent wrapper ran in, recorded by the wrappers.
const HIVE_AGENT_TTY_ENV: &str = "HIVE_AGENT_TTY";

/// Longest text kept for prompts, responses and summaries.
const MAX_TEXT_CHARS: usize = 300;
/// Longest tool input preview kept.
const MAX_PREVIEW_CHARS: usize = 160;
/// Most hook input read from stdin. Larger payloads (huge file writes) are cut,
/// which only loses the tool input preview.
const MAX_STDIN_BYTES: u64 = 8 * 1024 * 1024;

/// Whether Hive's own hooks cover this agent, so the Warp plugin is not needed.
pub fn covers_agent(agent: crate::terminal::CLIAgent) -> bool {
    use crate::terminal::CLIAgent;
    matches!(
        agent,
        CLIAgent::Claude | CLIAgent::Copilot | CLIAgent::OpenCode | CLIAgent::Aider
    )
}

/// Name of Hive's Gemini CLI extension. Gemini only reads hooks from
/// settings the user owns or from extensions, so Gemini status needs this
/// extension, linked from [`gemini_extension_dir`] when the user clicks
/// Install (see the Gemini plugin manager).
pub const GEMINI_EXTENSION_NAME: &str = "hive-status";
/// Version of Hive's Gemini extension.
pub const GEMINI_EXTENSION_VERSION: &str = "1.0.0";

/// Where Hive keeps its Gemini extension.
pub fn gemini_extension_dir() -> PathBuf {
    hooks_dir().join("gemini-extension")
}

/// Whether a reported plugin version comes from Hive's hooks.
pub fn is_hive_hooks_version(version: Option<&str>) -> bool {
    version.is_some_and(|v| v.starts_with("hive-hooks"))
}

/// The folder holding the agent wrappers and hook settings.
pub fn hooks_dir() -> PathBuf {
    warp_core::paths::data_dir().join("agent-hooks")
}

// The wrappers go in `hooks_dir()/bin`, which the terminal puts first on
// `PATH` (`HIVE_AGENT_SHIMS`, set in warp_terminal's local_tty).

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
    let event = args.next().and_then(|a| a.into_string().ok());
    // On Windows the hooks can't check for Hive in shell syntax; stay silent
    // when the agent isn't running inside Hive.
    if cfg!(windows) && std::env::var_os(HIVE_BIN_ENV).is_none() {
        return Some(Ok(()));
    }
    Some(run_hook(&agent, event.as_deref()))
}

/// `event` is the hook's event name for agents whose payload lacks one (Copilot).
fn run_hook(agent: &str, event: Option<&str>) -> anyhow::Result<()> {
    // Aider's notifications command gets no input, and its stdin is the
    // terminal itself: reading it would swallow the user's typing.
    if agent == "aider" {
        emit(&aider_notification(), false);
        return Ok(());
    }
    let mut input = String::new();
    // A hook must never fail the agent: read what we can and carry on.
    let _ = std::io::stdin()
        .take(MAX_STDIN_BYTES)
        .read_to_string(&mut input);
    let Ok(mut value) = serde_json::from_str::<Value>(&input) else {
        return Ok(());
    };
    if let (Some(event), Some(object)) = (event, value.as_object_mut()) {
        object.insert(
            "hook_event_name".to_owned(),
            Value::String(event.to_owned()),
        );
    }
    let notification = match agent {
        "claude" => claude_notification(&value),
        "gemini" => gemini_notification(&value),
        "copilot" => copilot_notification(&value),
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
        // The controlling terminal, or the one the agent's wrapper recorded
        // for hooks the agent runs detached from it (Copilot's session and
        // prompt hooks).
        let recorded = std::env::var(HIVE_AGENT_TTY_ENV)
            .ok()
            .filter(|path| path.starts_with("/dev/"));
        for path in std::iter::once("/dev/tty".to_owned()).chain(recorded) {
            if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open(&path)
                && tty.write_all(sequence.as_bytes()).is_ok()
            {
                let _ = tty.flush();
                return;
            }
        }
    }

    // Windows has no /dev/tty. Claude Code prints the sequence for us (below);
    // other agents' hooks write it to the console Hive's terminal is reading.
    #[cfg(windows)]
    if !can_use_terminal_sequence && write_to_windows_console(&sequence) {
        return;
    }

    if can_use_terminal_sequence {
        let output = serde_json::json!({ "terminalSequence": sequence });
        let mut stdout = std::io::stdout();
        let _ = writeln!(stdout, "{output}");
        let _ = stdout.flush();
    }
}

/// Writes `sequence` to the console this process is attached to, with
/// escape sequences enabled so it reaches Hive instead of being printed.
#[cfg(windows)]
fn write_to_windows_console(sequence: &str) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
        SetConsoleMode,
    };
    let Ok(mut console) = std::fs::OpenOptions::new().write(true).open("CONOUT$") else {
        return false;
    };
    let handle = HANDLE(console.as_raw_handle());
    let mut mode = CONSOLE_MODE(0);
    unsafe {
        if GetConsoleMode(handle, &mut mode).is_ok() {
            let _ = SetConsoleMode(
                handle,
                mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
            );
        }
    }
    console.write_all(sequence.as_bytes()).is_ok() && console.flush().is_ok()
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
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
        "filePath",
        "absolute_path",
        "dir_path",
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
    agent_notification("claude", input, event)
}

/// A Hive event for `agent` with the session, folder and transcript from a
/// hook payload (snake_case or Copilot's camelCase field names).
fn agent_notification(agent: &str, input: &Value, event: &str) -> CLIAgentNotification {
    let mut n = CLIAgentNotification::new(agent, event);
    n.session_id = str_field(input, "session_id")
        .or_else(|| str_field(input, "sessionId"))
        .map(str::to_owned);
    n.cwd = str_field(input, "cwd").map(str::to_owned);
    n.project = n.cwd.as_deref().and_then(|cwd| {
        Path::new(cwd)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    n.transcript_path = str_field(input, "transcript_path")
        .or_else(|| str_field(input, "transcriptPath"))
        .map(str::to_owned);
    n.plugin_version = Some(HIVE_HOOKS_VERSION.to_owned());
    n
}

/// "Wants to run <tool>: <preview>".
fn permission_summary(tool: &str, preview: Option<&str>) -> String {
    match preview {
        Some(preview) => format!("Wants to run {tool}: {preview}"),
        None => format!("Wants to run {tool}"),
    }
}

/// Turns a Gemini CLI hook payload into a Hive CLI agent event.
pub(crate) fn gemini_notification(input: &Value) -> Option<CLIAgentNotification> {
    let hook = str_field(input, "hook_event_name")?;
    let n = |event| agent_notification("gemini", input, event);
    let tool_name = str_field(input, "tool_name");
    let notification = match hook {
        "SessionStart" => n("session_start"),
        "BeforeAgent" => {
            let mut e = n("prompt_submit");
            e.query = str_field(input, "prompt").map(|p| truncate(p, MAX_TEXT_CHARS));
            e
        }
        "BeforeTool" => {
            let mut e = n("tool_start");
            e.tool_name = tool_name.map(str::to_owned);
            e.tool_input = compact_tool_input(input.get("tool_input"));
            e
        }
        "AfterTool" => {
            let mut e = n("tool_complete");
            e.tool_name = tool_name.map(str::to_owned);
            e
        }
        // Gemini reports its permission prompts as a ToolPermission notification.
        "Notification" if str_field(input, "notification_type") == Some("ToolPermission") => {
            let details = input.get("details").cloned().unwrap_or(Value::Null);
            let tool = str_field(&details, "title").unwrap_or("a tool");
            let preview = ["command", "filePath", "fileName", "toolName", "prompt"]
                .iter()
                .find_map(|key| str_field(&details, key))
                .map(|s| truncate(s, MAX_PREVIEW_CHARS));
            let mut e = n("permission_request");
            e.summary = Some(permission_summary(tool, preview.as_deref()));
            e.tool_name = Some(tool.to_owned());
            e.tool_input = preview.map(|p| serde_json::json!({ "command": p }));
            e
        }
        "AfterAgent" => {
            if input
                .get("stop_hook_active")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return None;
            }
            let mut e = n("stop");
            e.query = str_field(input, "prompt").map(|p| truncate(p, MAX_TEXT_CHARS));
            // Gemini sends this placeholder when the turn produced no text (an API error).
            e.response = str_field(input, "prompt_response")
                .filter(|r| *r != "[no response text]")
                .map(|r| truncate(r, MAX_TEXT_CHARS));
            e
        }
        _ => return None,
    };
    Some(notification)
}

/// Turns a GitHub Copilot CLI hook payload into a Hive CLI agent event.
/// Copilot doesn't put the event name in the payload, so each hook passes it
/// as an argument, which [`run_hook`] stores as `hook_event_name`.
pub(crate) fn copilot_notification(input: &Value) -> Option<CLIAgentNotification> {
    let hook = str_field(input, "hook_event_name")?;
    let n = |event| agent_notification("copilot", input, event);
    let tool_name = str_field(input, "toolName");
    let notification = match hook {
        "sessionStart" => n("session_start"),
        "userPromptSubmitted" => {
            let mut e = n("prompt_submit");
            e.query = str_field(input, "prompt").map(|p| truncate(p, MAX_TEXT_CHARS));
            e
        }
        "preToolUse" if tool_name == Some("ask_user") => {
            let mut e = n("question_asked");
            e.summary = input
                .get("toolArgs")
                .and_then(|args| str_field(args, "question"))
                .map(|q| truncate(q, MAX_TEXT_CHARS))
                .or(Some("Has a question for you".into()));
            e
        }
        "preToolUse" => {
            let mut e = n("tool_start");
            e.tool_name = tool_name.map(str::to_owned);
            e.tool_input = compact_tool_input(input.get("toolArgs"));
            e
        }
        "permissionRequest" => {
            let tool_input = input.get("toolInput");
            let preview = tool_input.and_then(tool_input_preview);
            let mut e = n("permission_request");
            e.summary = Some(permission_summary(
                tool_name.unwrap_or("a tool"),
                preview.as_deref(),
            ));
            e.tool_name = tool_name.map(str::to_owned);
            e.tool_input = compact_tool_input(tool_input);
            e
        }
        "postToolUse" => {
            let mut e = n("tool_complete");
            e.tool_name = tool_name.map(str::to_owned);
            e
        }
        "agentStop" => n("stop"),
        "errorOccurred" => {
            let error = input.get("error");
            let mut e = n("stop_failure");
            e.response = error
                .and_then(|err| str_field(err, "message").or_else(|| err.as_str()))
                .or_else(|| str_field(input, "message"))
                .map(|m| truncate(m, MAX_TEXT_CHARS));
            e
        }
        _ => return None,
    };
    Some(notification)
}

/// Aider runs its notifications command each time it waits for the user,
/// after a reply or before a yes/no question, without saying which.
fn aider_notification() -> CLIAgentNotification {
    let mut n = CLIAgentNotification::new("aider", "stop");
    n.cwd = std::env::current_dir()
        .ok()
        .map(|dir| dir.display().to_string());
    n.project = n.cwd.as_deref().and_then(|cwd| {
        Path::new(cwd)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    n.summary = Some("Waiting for you".to_owned());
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

/// Start of every agent wrapper: finds the real executable named `$1` on
/// `PATH`, skipping Hive's own wrapper folder, and stores it in `$real`.
/// `{{AGENT}}` is replaced with the agent's command name.
const SHIM_PRELUDE: &str = r#"#!/bin/sh
# Hive: runs {{AGENT}} with Hive's status hooks for this session only.
# Your own settings, hooks and plugins are not changed.
# Set HIVE_DISABLE_AGENT_HOOKS=1 to run it without them.
shim_dir=$(cd "$(dirname "$0")" && pwd)
hooks_dir=$(dirname "$shim_dir")
real=""
old_ifs=$IFS
IFS=:
for dir in $PATH; do
  [ -z "$dir" ] && continue
  [ "$(cd "$dir" 2>/dev/null && pwd)" = "$shim_dir" ] && continue
  if [ -x "$dir/{{AGENT}}" ] && [ ! -d "$dir/{{AGENT}}" ]; then
    real="$dir/{{AGENT}}"
    break
  fi
done
IFS=$old_ifs
if [ -z "$real" ]; then
  echo "{{AGENT}}: command not found" >&2
  exit 127
fi
if [ -n "$HIVE_DISABLE_AGENT_HOOKS" ]; then
  exec "$real" "$@"
fi
# Some agents run hooks detached from the terminal; tell them where it is.
if [ -z "$HIVE_AGENT_TTY" ] && tty_path=$(tty 2>/dev/null); then
  HIVE_AGENT_TTY=$tty_path
  export HIVE_AGENT_TTY
fi
"#;

/// What each wrapper does once it found the real executable.
const CLAUDE_SHIM_BODY: &str = r#"[ -f "$hooks_dir/claude-settings.json" ] || exec "$real" "$@"
# Subcommands that don't start a session run unchanged.
case "$1" in
  -v|--version|-h|--help|mcp|config|update|upgrade|install|doctor|plugin|plugins|setup-token|migrate-installer|auth|login|logout)
    exec "$real" "$@" ;;
esac
# Hive's hooks report this session; keep Warp's plugin quiet so events aren't doubled.
unset WARP_CLI_AGENT_PROTOCOL_VERSION
exec "$real" --settings "$hooks_dir/claude-settings.json" "$@"
"#;

/// Copilot loads Hive's hooks as a plugin for this session. Only sessions get
/// it: subcommands (words) run unchanged.
const COPILOT_SHIM_BODY: &str = r#"[ -d "$hooks_dir/copilot-plugin" ] || exec "$real" "$@"
case "$1" in
  ""|-*)
    case "$1" in -h|--help|-v|--version) exec "$real" "$@" ;; esac
    exec "$real" --plugin-dir "$hooks_dir/copilot-plugin" "$@" ;;
esac
exec "$real" "$@"
"#;

/// OpenCode loads Warp's status plugin for this session through an extra
/// config file, which OpenCode merges with the user's own.
const OPENCODE_SHIM_BODY: &str = r#"if [ -z "$OPENCODE_CONFIG" ]; then
  case "$("$real" --version 2>/dev/null)" in
    1.*|0.*) config="$hooks_dir/opencode-v1.json" ;;
    *) config="$hooks_dir/opencode-v2.json" ;;
  esac
  if [ -f "$config" ]; then
    OPENCODE_CONFIG="$config"
    export OPENCODE_CONFIG
  fi
fi
exec "$real" "$@"
"#;

/// Aider runs a notifications command whenever it waits for the user.
const AIDER_SHIM_BODY: &str = r#"case " $* " in
  *" --notifications-command"*|*" --no-notifications "*) exec "$real" "$@" ;;
esac
[ -n "$AIDER_NOTIFICATIONS_COMMAND" ] && exec "$real" "$@"
exec "$real" --notifications --notifications-command "$HIVE_AIDER_HOOK" "$@"
"#;

/// The wrapper script for `agent`.
fn shim(agent: &str) -> Option<String> {
    let body = match agent {
        "claude" => CLAUDE_SHIM_BODY.to_owned(),
        "copilot" => COPILOT_SHIM_BODY.to_owned(),
        "opencode" => OPENCODE_SHIM_BODY.to_owned(),
        // The command is a shell string run by Aider; quote it for `sh` here.
        "aider" => format!(
            "HIVE_AIDER_HOOK={}\n{AIDER_SHIM_BODY}",
            shell_words::quote(&hook_command("aider"))
        ),
        _ => return None,
    };
    Some(format!(
        "{}{body}",
        SHIM_PRELUDE.replace("{{AGENT}}", agent)
    ))
}

/// Agents that get a wrapper.
/// `hive` inside Hive's own terminals, so `hive agents list` works there (for
/// people and for agents) without installing anything.
#[cfg(unix)]
const HIVE_COMMAND: &str = r#"#!/bin/sh
# Written by Hive. Runs the Hive app that owns this terminal.
if [ -n "$HIVE_BIN" ] && [ -x "$HIVE_BIN" ]; then
  exec "$HIVE_BIN" "$@"
fi
echo "hive: this terminal is not running inside Hive" >&2
exit 127
"#;

const SHIMMED_AGENTS: &[&str] = &["claude", "copilot", "opencode", "aider"];

fn hook_command(agent: &str) -> String {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "hive".to_owned());
    hook_command_for(&exe, cfg!(windows), agent)
}

/// The shell command a hook runs. On macOS and Linux it prefers the Hive that
/// opened the terminal (`$HIVE_BIN`). On Windows agents run hooks through
/// cmd or Git Bash, so it is a plain quoted path with forward slashes, which
/// both accept.
fn hook_command_for(exe: &str, windows: bool, agent: &str) -> String {
    if windows {
        format!("\"{}\" {AGENT_HOOK_ARG} {agent}", exe.replace('\\', "/"))
    } else {
        format!(
            "\"${{{HIVE_BIN_ENV}:-{}}}\" {AGENT_HOOK_ARG} {agent}",
            exe.replace('"', "\\\"")
        )
    }
}

/// The same command for PowerShell, which Copilot CLI uses on Windows.
fn powershell_hook_command(exe: &str, agent: &str) -> String {
    format!("& '{}' {AGENT_HOOK_ARG} {agent}", exe.replace('\'', "''"))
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

/// The hooks of Hive's Gemini extension (timeouts in milliseconds). The
/// extension is installed in the user's Gemini, so its hooks do nothing
/// outside Hive terminals, where `HIVE_BIN` is unset.
fn gemini_extension_hooks() -> Value {
    let command = format!(
        "[ -n \"${HIVE_BIN_ENV}\" ] && \"${HIVE_BIN_ENV}\" {AGENT_HOOK_ARG} gemini || true"
    );
    let hook = |name: &str| {
        Value::Array(vec![serde_json::json!({
            "hooks": [{ "type": "command", "name": format!("hive-status-{name}"), "command": command, "timeout": 5000 }]
        })])
    };
    let events = [
        "SessionStart",
        "BeforeAgent",
        "BeforeTool",
        "AfterTool",
        "Notification",
        "AfterAgent",
    ];
    let hooks: serde_json::Map<String, Value> = events
        .iter()
        .map(|event| ((*event).to_owned(), hook(event)))
        .collect();
    serde_json::json!({ "hooks": hooks })
}

/// Events Hive listens to in Copilot CLI.
const COPILOT_EVENTS: &[&str] = &[
    "sessionStart",
    "userPromptSubmitted",
    "preToolUse",
    "permissionRequest",
    "postToolUse",
    "agentStop",
    "errorOccurred",
];

/// The hooks file of Hive's Copilot plugin. Each hook passes its event name,
/// which Copilot leaves out of the payload.
fn copilot_hooks() -> Value {
    let hooks: serde_json::Map<String, Value> = COPILOT_EVENTS
        .iter()
        .map(|event| {
            let command = format!("{} {event}", hook_command("copilot"));
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "hive".to_owned());
            let powershell = format!("{} {event}", powershell_hook_command(&exe, "copilot"));
            (
                (*event).to_owned(),
                serde_json::json!([{
                    "type": "command",
                    "bash": command,
                    "powershell": powershell,
                    "timeoutSec": 5
                }]),
            )
        })
        .collect();
    serde_json::json!({ "version": 1, "hooks": hooks })
}

/// The OpenCode status plugin files, by version folder.
const OPENCODE_PLUGIN_FILES: &[(&str, &str, &str)] = &[
    (
        "v1",
        "package.json",
        include_str!("../../resources/agent-hooks/opencode/v1/package.json"),
    ),
    (
        "v1",
        "LICENSE",
        include_str!("../../resources/agent-hooks/opencode/v1/LICENSE"),
    ),
    (
        "v1",
        "dist/index.js",
        include_str!("../../resources/agent-hooks/opencode/v1/dist/index.js"),
    ),
    (
        "v1",
        "dist/notify.js",
        include_str!("../../resources/agent-hooks/opencode/v1/dist/notify.js"),
    ),
    (
        "v1",
        "dist/payload.js",
        include_str!("../../resources/agent-hooks/opencode/v1/dist/payload.js"),
    ),
    (
        "v1",
        "dist/utils.js",
        include_str!("../../resources/agent-hooks/opencode/v1/dist/utils.js"),
    ),
    (
        "v2",
        "package.json",
        include_str!("../../resources/agent-hooks/opencode/v2/package.json"),
    ),
    (
        "v2",
        "LICENSE",
        include_str!("../../resources/agent-hooks/opencode/v2/LICENSE"),
    ),
    (
        "v2",
        "dist/index.js",
        include_str!("../../resources/agent-hooks/opencode/v2/dist/index.js"),
    ),
    (
        "v2",
        "dist/notify.js",
        include_str!("../../resources/agent-hooks/opencode/v2/dist/notify.js"),
    ),
    (
        "v2",
        "dist/payload.js",
        include_str!("../../resources/agent-hooks/opencode/v2/dist/payload.js"),
    ),
    (
        "v2",
        "dist/tui.js",
        include_str!("../../resources/agent-hooks/opencode/v2/dist/tui.js"),
    ),
    (
        "v2",
        "dist/utils.js",
        include_str!("../../resources/agent-hooks/opencode/v2/dist/utils.js"),
    ),
];

/// The extra OpenCode config for a plugin version: OpenCode 1.x reads
/// `plugin`, 2.x reads `plugins`.
fn opencode_config(dir: &Path, version: &str) -> Value {
    let plugin = dir
        .join("opencode-plugin")
        .join(version)
        .display()
        .to_string();
    let key = if version == "v1" { "plugin" } else { "plugins" };
    serde_json::json!({ key: [plugin] })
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
    install_into(&hooks_dir())
}

/// Writes the wrappers (into `dir/bin`) and the files they load into `dir`.
pub(crate) fn install_into(dir: &Path) -> std::io::Result<()> {
    let dir = dir.to_path_buf();
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin)?;

    let json = |value: &Value| serde_json::to_vec_pretty(value);
    write_if_changed(
        &dir.join("claude-settings.json"),
        &json(&claude_settings())?,
    )?;
    let gemini = dir.join("gemini-extension");
    std::fs::create_dir_all(gemini.join("hooks"))?;
    let manifest = serde_json::json!({
        "name": GEMINI_EXTENSION_NAME,
        "version": GEMINI_EXTENSION_VERSION,
        "description": "Reports Gemini CLI status to the Hive terminal. Does nothing outside Hive."
    });
    write_if_changed(&gemini.join("gemini-extension.json"), &json(&manifest)?)?;
    write_if_changed(
        &gemini.join("hooks").join("hooks.json"),
        &json(&gemini_extension_hooks())?,
    )?;

    let copilot = dir.join("copilot-plugin");
    std::fs::create_dir_all(copilot.join("hooks"))?;
    let manifest = serde_json::json!({
        "name": "hive-status",
        "version": "1.0.0",
        "description": "Reports this Copilot session's status to the Hive terminal",
        "hooks": "hooks/hooks.json"
    });
    write_if_changed(&copilot.join("plugin.json"), &json(&manifest)?)?;
    write_if_changed(
        &copilot.join("hooks").join("hooks.json"),
        &json(&copilot_hooks())?,
    )?;

    for (version, file, contents) in OPENCODE_PLUGIN_FILES {
        let path = dir.join("opencode-plugin").join(version).join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_if_changed(&path, contents.as_bytes())?;
    }
    for version in ["v1", "v2"] {
        let config = json(&opencode_config(&dir, version))?;
        write_if_changed(&dir.join(format!("opencode-{version}.json")), &config)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = bin.join("hive");
        write_if_changed(&path, HIVE_COMMAND.as_bytes())?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    for agent in SHIMMED_AGENTS {
        let Some(script) = shim(agent) else { continue };
        let path = bin.join(agent);
        write_if_changed(&path, script.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "agent_hooks_tests.rs"]
mod tests;
