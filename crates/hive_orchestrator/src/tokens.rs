use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Tokens {
    pub fn plus(self, other: &Tokens) -> Tokens {
        Tokens {
            input: self.input + other.input,
            output: self.output + other.output,
            cache_read: self.cache_read + other.cache_read,
            cache_write: self.cache_write + other.cache_write,
        }
    }

    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }

    pub fn label(&self) -> String {
        format!(
            "{} tokens · {} out",
            compact(self.total()),
            compact(self.output)
        )
    }
}

pub fn compact(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}k", (n as f64 / 1_000.).round() as u64),
        _ => format!("{:.1}M", n as f64 / 1_000_000.),
    }
}

pub fn claude_project_dir(claude_home: &Path, cwd: &Path) -> PathBuf {
    let name: String = cwd
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    claude_home.join("projects").join(name)
}

pub fn claude_home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".claude")))
}

pub fn codex_sessions_dir() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".codex")))
        .map(|h| h.join("sessions"))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn iso_from_unix(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{d:02}T{h:02}:{m:02}:{s:02}")
}

pub fn sum_claude(text: &str, since_iso: &str, seen: &mut HashSet<String>) -> Tokens {
    let mut total = Tokens::default();
    for line in text.lines() {
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let at = record
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("");
        if at < since_iso {
            continue;
        }
        let Some(message) = record.get("message") else {
            continue;
        };
        let key = message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                record
                    .get("uuid")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        if let Some(key) = key
            && !seen.insert(key)
        {
            continue;
        }
        let Some(usage) = message.get("usage") else {
            continue;
        };
        let get = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
        total = total.plus(&Tokens {
            input: get("input_tokens"),
            output: get("output_tokens"),
            cache_read: get("cache_read_input_tokens"),
            cache_write: get("cache_creation_input_tokens"),
        });
    }
    total
}

pub fn claude_tokens(claude_home: &Path, cwd: &Path, since: u64) -> Tokens {
    let dir = claude_project_dir(claude_home, cwd);
    let since_iso = iso_from_unix(since);
    let since_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(since);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Tokens::default();
    };
    let mut seen = HashSet::new();
    let mut total = Tokens::default();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let fresh = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t >= since_time);
        if !fresh {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            total = total.plus(&sum_claude(&text, &since_iso, &mut seen));
        }
    }
    total
}

pub fn codex_total(text: &str) -> Option<Tokens> {
    for line in text.lines().rev() {
        if !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(usage) = record.pointer("/payload/info/total_token_usage") else {
            continue;
        };
        let get = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
        let cached = get("cached_input_tokens");
        return Some(Tokens {
            input: get("input_tokens").saturating_sub(cached),
            output: get("output_tokens"),
            cache_read: cached,
            cache_write: 0,
        });
    }
    None
}

fn codex_session_cwd(text: &str) -> Option<String> {
    let first = text.lines().next()?;
    let record: Value = serde_json::from_str(first).ok()?;
    record
        .pointer("/payload/cwd")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

pub fn codex_day_dirs(sessions: &Path, since: u64, now: u64) -> Vec<PathBuf> {
    let first = since.saturating_sub(86_400) / 86_400;
    let last = now / 86_400 + 1;
    (first..=last.max(first))
        .rev()
        .take(14)
        .map(|day| {
            let iso = iso_from_unix(day * 86_400);
            sessions.join(&iso[0..4]).join(&iso[5..7]).join(&iso[8..10])
        })
        .collect()
}

pub fn codex_tokens(sessions: &Path, cwd: &Path, since: u64, now: u64) -> Tokens {
    let since_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(since);
    let want = cwd.to_string_lossy().into_owned();
    let mut total = Tokens::default();
    for dir in codex_day_dirs(sessions, since, now) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let fresh = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since_time);
            if !fresh || path.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if codex_session_cwd(&text).as_deref() != Some(want.as_str()) {
                continue;
            }
            if let Some(tokens) = codex_total(&text) {
                total = total.plus(&tokens);
            }
        }
    }
    total
}

pub fn agent_tokens(command: &str, cwd: &Path, since: u64, now: u64) -> Tokens {
    let program = Path::new(command)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match program.as_str() {
        "claude" => claude_home()
            .map(|home| claude_tokens(&home, cwd, since))
            .unwrap_or_default(),
        "codex" => codex_sessions_dir()
            .map(|dir| codex_tokens(&dir, cwd, since, now))
            .unwrap_or_default(),
        _ => Tokens::default(),
    }
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
