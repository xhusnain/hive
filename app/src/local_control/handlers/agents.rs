//! `agent.*` actions: list the coding agents Hive is tracking, start new ones
//! and type into them. This is what the `hive agents` command talks to.
#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;

use std::path::PathBuf;

use ::local_control::protocol::{AgentInputParams, AgentStartParams, TargetSelector};
use ::local_control::{ActionKind, ControlError, ErrorCode, InstanceId};
use hiveui::{EntityId, ModelContext, SingletonEntity};
use serde_json::json;

use crate::agents::launch::{
    LaunchAgent, LaunchRequest, MAX_AGENTS_PER_KIND, MAX_AGENTS_PER_LAUNCH,
};
use crate::local_control::LocalControlBridge;
use crate::local_control::handlers::ack;
use crate::local_control::resolver::{decode_params, target_workspace};
use crate::terminal::cli_agent_sessions::{
    BlockedSource, CLIAgentSession, CLIAgentSessionStatus, CLIAgentSessionsModel,
};
use crate::workspace::WorkspaceRegistry;

/// A one-word state for scripts: `working`, `needs_input`, `asking`, `done`,
/// `ready`, `failed` or `cancelled`.
pub(crate) fn status_word(session: &CLIAgentSession) -> &'static str {
    match &session.status {
        CLIAgentSessionStatus::InProgress => "working",
        CLIAgentSessionStatus::Blocked {
            source: BlockedSource::PermissionRequest,
            ..
        } => "needs_input",
        CLIAgentSessionStatus::Blocked { .. } => "asking",
        CLIAgentSessionStatus::Success if session.session_context.has_worked => "done",
        CLIAgentSessionStatus::Success => "ready",
        CLIAgentSessionStatus::Failed { .. } => "failed",
        CLIAgentSessionStatus::Cancelled => "cancelled",
    }
}

pub(crate) fn list(
    instance_id: &Option<InstanceId>,
    ctx: &mut ModelContext<LocalControlBridge>,
) -> Result<serde_json::Value, ControlError> {
    let model = CLIAgentSessionsModel::as_ref(ctx);
    let mut agents: Vec<(usize, serde_json::Value)> = model
        .sessions()
        .map(|(id, session)| {
            let context = &session.session_context;
            let raw: usize = id.to_string().parse().unwrap_or_default();
            (
                raw,
                json!({
                    "id": id.to_string(),
                    "agent": session.agent.command_prefix(),
                    "name": session.agent.display_name(),
                    "status": status_word(session),
                    "project": context.project,
                    "cwd": context.cwd,
                    "query": context.query,
                    "summary": context.summary,
                }),
            )
        })
        .collect();
    agents.sort_by_key(|(raw, _)| *raw);
    Ok(json!({
        "instance_id": instance_id.as_ref().map(|id| id.0.as_str()),
        "agents": agents.into_iter().map(|(_, agent)| agent).collect::<Vec<_>>(),
    }))
}

pub(crate) fn send(
    instance_id: &Option<InstanceId>,
    params: &serde_json::Value,
    ctx: &mut ModelContext<LocalControlBridge>,
) -> Result<serde_json::Value, ControlError> {
    let action = ActionKind::AgentSend;
    let params: AgentInputParams = decode_params(params)?;
    let terminal_view_id = parse_agent_id(&params.agent)?;
    if CLIAgentSessionsModel::as_ref(ctx)
        .session(terminal_view_id)
        .is_none()
    {
        return Err(ControlError::new(
            ErrorCode::StaleTarget,
            format!("no agent with id {}", params.agent),
        ));
    }
    let bytes = input_bytes(&params.text, params.enter, &params.keys)?;
    let workspaces = WorkspaceRegistry::as_ref(ctx).all_workspaces(ctx);
    for (_, workspace) in workspaces {
        let sent = workspace.update(ctx, |workspace, ctx| {
            workspace.send_input_to_terminal_view(terminal_view_id, bytes.clone(), ctx)
        });
        if sent {
            return Ok(ack(instance_id, action));
        }
    }
    Err(ControlError::new(
        ErrorCode::StaleTarget,
        format!("agent {} is no longer open", params.agent),
    ))
}

pub(crate) fn start(
    instance_id: &Option<InstanceId>,
    params: &serde_json::Value,
    target: &TargetSelector,
    ctx: &mut ModelContext<LocalControlBridge>,
) -> Result<serde_json::Value, ControlError> {
    let action = ActionKind::AgentStart;
    let params: AgentStartParams = decode_params(params)?;
    let request = launch_request(params)?;
    let workspace = target_workspace(action, target, ctx)?;
    workspace.update(ctx, |workspace, ctx| {
        workspace.launch_agents(request, ctx);
    });
    Ok(ack(instance_id, action))
}

fn parse_agent_id(id: &str) -> Result<EntityId, ControlError> {
    id.trim()
        .parse::<usize>()
        .map(EntityId::from_usize)
        .map_err(|_| {
            ControlError::new(
                ErrorCode::InvalidParams,
                format!("'{id}' is not an agent id; run `hive agents list`"),
            )
        })
}

/// The bytes a key stands for in a terminal.
fn key_bytes(key: &str) -> Option<&'static [u8]> {
    Some(match key.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => b"\r",
        "escape" | "esc" => b"\x1b",
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "right" => b"\x1b[C",
        "left" => b"\x1b[D",
        "tab" => b"\t",
        "space" => b" ",
        "backspace" => b"\x7f",
        "ctrl-c" => b"\x03",
        _ => return None,
    })
}

/// The text with line breaks flattened (a newline would submit early), then
/// the keys, or Enter when no keys are given and `enter` is set.
fn input_bytes(text: &str, enter: bool, keys: &[String]) -> Result<Vec<u8>, ControlError> {
    let invalid = |message: String| ControlError::new(ErrorCode::InvalidParams, message);
    let text = text.trim();
    let mut bytes = text.replace(['\r', '\n'], " ").into_bytes();
    if keys.is_empty() {
        if text.is_empty() {
            return Err(invalid("agent.send needs text or keys".to_string()));
        }
        if enter {
            bytes.push(b'\r');
        }
        return Ok(bytes);
    }
    for key in keys {
        let key_bytes = key_bytes(key).ok_or_else(|| {
            invalid(format!(
                "unknown key '{key}'; use enter, escape, up, down, left, right, tab, space, backspace or ctrl-c"
            ))
        })?;
        bytes.extend_from_slice(key_bytes);
    }
    Ok(bytes)
}

fn launch_agent(name: &str) -> Option<LaunchAgent> {
    LaunchAgent::find(name)
}

fn launch_request(params: AgentStartParams) -> Result<LaunchRequest, ControlError> {
    let invalid = |message: String| ControlError::new(ErrorCode::InvalidParams, message);
    let repo = PathBuf::from(params.repo.trim());
    if !repo.is_absolute() {
        return Err(invalid("repo must be an absolute path".to_string()));
    }
    if !repo.is_dir() {
        return Err(invalid(format!("{} is not a folder", repo.display())));
    }
    if params.task.trim().is_empty() {
        return Err(invalid("task must not be empty".to_string()));
    }
    let mut agents = Vec::new();
    for count in params.agents {
        let agent = launch_agent(&count.agent).ok_or_else(|| {
            invalid(format!(
                "unknown agent '{}'; use one of: {}",
                count.agent,
                LaunchAgent::configured()
                    .iter()
                    .map(|a| a.slug().to_owned())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
        if count.count > 0 {
            agents.push((agent, count.count.min(MAX_AGENTS_PER_KIND)));
        }
    }
    if agents.is_empty() {
        return Err(invalid("start at least one agent".to_string()));
    }
    let total: usize = agents.iter().map(|(_, count)| usize::from(*count)).sum();
    if total > MAX_AGENTS_PER_LAUNCH {
        return Err(invalid(format!(
            "at most {MAX_AGENTS_PER_LAUNCH} agents per launch"
        )));
    }
    Ok(LaunchRequest {
        repo,
        base: params
            .base
            .map(|base| base.trim().to_string())
            .filter(|base| !base.is_empty())
            .unwrap_or_else(|| "HEAD".to_string()),
        task: params.task.trim().to_string(),
        agents,
        use_worktrees: params.worktrees,
    })
}
