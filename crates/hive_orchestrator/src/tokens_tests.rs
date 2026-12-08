use std::collections::HashSet;

use super::*;

#[test]
fn iso_dates() {
    assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00");
    assert_eq!(iso_from_unix(1_796_688_000), "2026-12-08T00:00:00");
}

#[test]
fn claude_dir_name() {
    assert_eq!(
        claude_project_dir(Path::new("/h/.claude"), Path::new("/Users/me/my.repo")),
        PathBuf::from("/h/.claude/projects/-Users-me-my-repo")
    );
}

#[test]
fn sums_claude_usage_once_per_message_after_the_start() {
    let line = |id: &str, at: &str, out: u64| {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"id\":\"{id}\",\"usage\":{{\"input_tokens\":10,\"output_tokens\":{out},\"cache_read_input_tokens\":100,\"cache_creation_input_tokens\":5}}}}}}"
        )
    };
    let text = [
        line("old", "2026-12-07T10:00:00.000Z", 1),
        line("m1", "2026-12-08T10:00:00.000Z", 20),
        line("m1", "2026-12-08T10:00:00.500Z", 20),
        line("m2", "2026-12-08T11:00:00.000Z", 30),
        "{\"type\":\"user\",\"usage\":1}".to_owned(),
    ]
    .join("\n");
    let tokens = sum_claude(&text, "2026-12-08T00:00:00", &mut HashSet::new());
    assert_eq!(
        tokens,
        Tokens {
            input: 20,
            output: 50,
            cache_read: 200,
            cache_write: 10
        }
    );
    assert_eq!(tokens.label(), "280 tokens · 50 out");
}

#[test]
fn codex_totals_from_the_last_count() {
    let text = "{\"payload\":{\"cwd\":\"/wt\"}}\n{\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":100,\"cached_input_tokens\":40,\"output_tokens\":7}}}}\n{\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":500,\"cached_input_tokens\":100,\"output_tokens\":50}}}}";
    assert_eq!(
        codex_total(text),
        Some(Tokens {
            input: 400,
            output: 50,
            cache_read: 100,
            cache_write: 0
        })
    );
    assert_eq!(codex_total("{}"), None);
}

#[test]
fn reads_codex_sessions_for_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let day = codex_day_dirs(dir.path(), now, now)[1].clone();
    std::fs::create_dir_all(&day).unwrap();
    let session = "{\"payload\":{\"cwd\":\"/wt\"}}\n{\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":9,\"output_tokens\":1}}}}";
    std::fs::write(day.join("rollout-1.jsonl"), session).unwrap();
    std::fs::write(
        day.join("rollout-2.jsonl"),
        session.replace("/wt", "/other"),
    )
    .unwrap();
    let tokens = codex_tokens(dir.path(), Path::new("/wt"), now - 10, now);
    assert_eq!(tokens.total(), 10);
}

#[test]
fn compact_numbers() {
    assert_eq!(compact(950), "950");
    assert_eq!(compact(47_300), "47k");
    assert_eq!(compact(1_260_000), "1.3M");
}
