//! OSC 7501 "program status" reports, e.g. `state=working:app=codex` or
//! `state=blocked:app=codex:kind=permission`. Codex sends these on its own
//! (no hooks or settings needed); Claude Code sends them to terminals that
//! answer its probe. Fields are `key=value` pairs separated by `:`; `msg` and
//! `title`, when present, are base64.

use base64::Engine as _;

use super::{CLIAgentEvent, CLIAgentEventPayload, CLIAgentEventSource, CLIAgentEventType};
use crate::terminal::CLIAgent;

fn decode_text(value: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(value))
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn resolve_agent(app: &str) -> CLIAgent {
    let app = app.trim().to_ascii_lowercase();
    let name = app
        .strip_suffix("-code")
        .or_else(|| app.strip_suffix("-cli"))
        .unwrap_or(&app);
    enum_iterator::all::<CLIAgent>()
        .find(|candidate| candidate.command_prefixes().contains(&name))
        .unwrap_or(CLIAgent::Unknown)
}

pub(super) fn parse(body: &str) -> Option<CLIAgentEvent> {
    let mut state = None;
    let mut app = None;
    let mut kind = None;
    let mut msg = None;
    let mut title = None;
    for field in body.split(':') {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        match key.trim() {
            "state" => state = Some(value.trim().to_ascii_lowercase()),
            "app" => app = Some(value),
            "kind" => kind = Some(value.trim().to_ascii_lowercase()),
            "msg" => msg = decode_text(value),
            "title" => title = decode_text(value),
            _ => {}
        }
    }

    let agent = resolve_agent(app?);
    let is_question = kind
        .as_deref()
        .is_some_and(|k| k.contains("question") || k.contains("input") || k.contains("elicit"));
    let (event, summary) = match state?.as_str() {
        "working" | "busy" | "running" => (CLIAgentEventType::Working, None),
        "blocked" | "waiting" | "attention" if is_question => (
            CLIAgentEventType::QuestionAsked,
            msg.clone()
                .or_else(|| Some("Waiting for your answer".to_owned())),
        ),
        "blocked" | "waiting" | "attention" => (
            CLIAgentEventType::PermissionRequest,
            msg.clone()
                .or_else(|| Some("Needs your approval".to_owned())),
        ),
        "failed" | "error" => (CLIAgentEventType::StopFailure, None),
        "idle" | "done" | "clear" => (CLIAgentEventType::Idle, None),
        other => (CLIAgentEventType::Unknown(other.to_owned()), None),
    };

    Some(CLIAgentEvent {
        v: 1,
        agent,
        event,
        session_id: None,
        cwd: None,
        project: None,
        payload: CLIAgentEventPayload {
            summary,
            query: title,
            response: if summary_is_failure(&kind) { msg } else { None },
            ..Default::default()
        },
        source: CLIAgentEventSource::ProgramStatus,
    })
}

fn summary_is_failure(kind: &Option<String>) -> bool {
    kind.as_deref()
        .is_some_and(|k| k.contains("error") || k.contains("fail"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_states() {
        let working = parse("state=working:app=codex").unwrap();
        assert_eq!(working.agent, CLIAgent::Codex);
        assert_eq!(working.event, CLIAgentEventType::Working);
        assert_eq!(working.source, CLIAgentEventSource::ProgramStatus);

        let blocked = parse("state=blocked:app=codex:kind=permission").unwrap();
        assert_eq!(blocked.event, CLIAgentEventType::PermissionRequest);
        assert_eq!(
            blocked.payload.summary.as_deref(),
            Some("Needs your approval")
        );

        assert_eq!(
            parse("state=idle:app=codex").unwrap().event,
            CLIAgentEventType::Idle
        );
    }

    #[test]
    fn parses_claude_code_with_message() {
        // "Allow rm?" in base64.
        let event =
            parse("state=blocked:app=claude-code:kind=permission_bash:msg=QWxsb3cgcm0/").unwrap();
        assert_eq!(event.agent, CLIAgent::Claude);
        assert_eq!(event.payload.summary.as_deref(), Some("Allow rm?"));
    }

    #[test]
    fn questions_and_unknown_apps() {
        let q = parse("state=blocked:app=codex:kind=question").unwrap();
        assert_eq!(q.event, CLIAgentEventType::QuestionAsked);
        assert_eq!(
            parse("state=working:app=vim").unwrap().agent,
            CLIAgent::Unknown
        );
        assert!(parse("state=working").is_none());
    }
}
