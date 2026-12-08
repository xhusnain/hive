//! How much context and plan an agent is using, read from the files the
//! agents write themselves. Nothing is estimated: a number only shows when
//! the agent recorded it.
//!
//! - Claude Code: the last reply's token counts in its transcript (JSONL, one
//!   `assistant` record per reply with `message.usage`). The transcript has no
//!   context window size, so only the tokens in context are shown.
//! - Codex: the last `token_count` event in its session file
//!   (`~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`), which carries the
//!   context window and the plan's 5-hour and weekly limit use.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// How much of the end of a session file is read. The latest usage record
/// is always near the end; transcripts can be many megabytes.
const TAIL_BYTES: u64 = 512 * 1024;

/// What an agent's own files say about its usage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentUsage {
    /// Tokens the last request sent, including cached ones: how full the
    /// context is.
    pub context_tokens: Option<u64>,
    /// The model's context window, when the agent records it.
    pub context_window: Option<u64>,
    /// Share of the plan's short (5-hour) limit used, 0–100.
    pub short_limit_percent: Option<f64>,
    /// Share of the plan's weekly limit used, 0–100.
    pub weekly_limit_percent: Option<f64>,
}

impl AgentUsage {
    pub fn is_empty(&self) -> bool {
        self.context_tokens.is_none()
            && self.short_limit_percent.is_none()
            && self.weekly_limit_percent.is_none()
    }

    /// "Context 9% · 5h limit 13% · week 15%", or "Context 47k".
    pub fn label(&self) -> Option<String> {
        let mut parts = Vec::new();
        match (self.context_tokens, self.context_window) {
            (Some(used), Some(window)) if window > 0 => {
                let percent = (used as f64 / window as f64 * 100.).round();
                parts.push(format!("Context {percent:.0}%"));
            }
            (Some(used), _) => parts.push(format!("Context {}", compact(used))),
            _ => {}
        }
        if let Some(percent) = self.short_limit_percent {
            parts.push(format!("5h limit {percent:.0}%"));
        }
        if let Some(percent) = self.weekly_limit_percent {
            parts.push(format!("week {percent:.0}%"));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// 950 → "950", 47_300 → "47k", 1_250_000 → "1.3M".
pub fn compact(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}k", (n as f64 / 1_000.).round() as u64),
        _ => format!("{:.1}M", n as f64 / 1_000_000.),
    }
}

fn u64_at(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Usage from the end of a Claude Code transcript.
pub fn parse_claude(text: &str) -> AgentUsage {
    for line in text.lines().rev() {
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(usage) = record.pointer("/message/usage") else {
            continue;
        };
        let context = u64_at(usage, "input_tokens")
            + u64_at(usage, "cache_creation_input_tokens")
            + u64_at(usage, "cache_read_input_tokens")
            + u64_at(usage, "output_tokens");
        if context == 0 {
            continue;
        }
        return AgentUsage {
            context_tokens: Some(context),
            ..Default::default()
        };
    }
    AgentUsage::default()
}

/// Usage from the end of a Codex session file.
pub fn parse_codex(text: &str) -> AgentUsage {
    for line in text.lines().rev() {
        if !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(payload) = record.get("payload") else {
            continue;
        };
        if payload.get("type").and_then(Value::as_str) != Some("token_count") {
            continue;
        }
        let info = payload.get("info");
        let percent = |which: &str| {
            payload
                .pointer(&format!("/rate_limits/{which}/used_percent"))
                .and_then(Value::as_f64)
        };
        return AgentUsage {
            context_tokens: info
                .and_then(|i| i.pointer("/last_token_usage/total_tokens"))
                .and_then(Value::as_u64),
            context_window: info
                .and_then(|i| i.get("model_context_window"))
                .and_then(Value::as_u64),
            short_limit_percent: percent("primary"),
            weekly_limit_percent: percent("secondary"),
        };
    }
    AgentUsage::default()
}

/// The last `TAIL_BYTES` of a file, starting at a line boundary.
pub fn read_tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if start == 0 {
        return Some(text);
    }
    // Drop the partial first line.
    Some(
        text.split_once('\n')
            .map(|(_, rest)| rest.to_owned())
            .unwrap_or_default(),
    )
}

/// Codex's sessions folder (`$CODEX_HOME/sessions`, default `~/.codex`).
fn codex_sessions_dir() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".codex")))?;
    Some(home.join("sessions"))
}

/// The cwd a Codex session file was started in (its first line).
fn codex_session_cwd(path: &Path) -> Option<String> {
    let mut first = String::new();
    let file = std::fs::File::open(path).ok()?;
    std::io::BufRead::read_line(&mut std::io::BufReader::new(file), &mut first).ok()?;
    let record: Value = serde_json::from_str(&first).ok()?;
    record
        .pointer("/payload/cwd")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The newest Codex session file started in `cwd`, looking at the last few
/// days' folders.
pub fn find_codex_session(cwd: &str) -> Option<PathBuf> {
    let sessions = codex_sessions_dir()?;
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    // Folders are YYYY/MM/DD; the newest days sort last.
    let mut days: Vec<PathBuf> = Vec::new();
    for year in sorted_dirs(&sessions).into_iter().rev().take(2) {
        for month in sorted_dirs(&year).into_iter().rev().take(2) {
            days.extend(sorted_dirs(&month).into_iter().rev().take(3));
        }
    }
    for day in days {
        let Ok(entries) = std::fs::read_dir(&day) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "jsonl")
                && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
            {
                candidates.push((modified, path));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates
        .into_iter()
        .take(20)
        .map(|(_, path)| path)
        .find(|path| codex_session_cwd(path).as_deref() == Some(cwd))
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

/// Reads the usage of one agent session. Blocking file I/O: call it off the
/// main thread.
pub fn read_usage(
    agent: crate::terminal::CLIAgent,
    transcript_path: Option<&str>,
    cwd: Option<&str>,
) -> AgentUsage {
    use crate::terminal::CLIAgent;
    match agent {
        CLIAgent::Claude => transcript_path
            .and_then(|p| read_tail(Path::new(p)))
            .map(|text| parse_claude(&text))
            .unwrap_or_default(),
        CLIAgent::Codex => cwd
            .and_then(find_codex_session)
            .and_then(|path| read_tail(&path))
            .map(|text| parse_codex(&text))
            .unwrap_or_default(),
        _ => AgentUsage::default(),
    }
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
