use super::*;

// Shapes copied from Claude Code 2.1.339 and Codex 0.167 session files.
const CLAUDE: &str = r#"{"type":"user","message":{"role":"user","content":"hi"}}
{"type":"assistant","message":{"model":"claude-opus-5-5","usage":{"input_tokens":2,"cache_creation_input_tokens":24910,"cache_read_input_tokens":21984,"output_tokens":156}}}
{"type":"assistant","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"cache_creation_input_tokens":300,"cache_read_input_tokens":46894,"output_tokens":101}}}
{"type":"user","message":{"role":"user","content":"thanks"}}
"#;

const CODEX: &str = r#"{"timestamp":"2026-12-08T05:59:16.002Z","type":"session_meta","payload":{"cwd":"/code/shop"}}
{"timestamp":"2026-12-08T05:59:24.155Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":24228},"last_token_usage":{"input_tokens":24108,"output_tokens":120,"total_tokens":24228},"model_context_window":258400},"rate_limits":{"primary":{"used_percent":13.0,"window_minutes":300},"secondary":{"used_percent":15.0,"window_minutes":10080}}}}
"#;

#[test]
fn claude_uses_the_last_reply() {
    let usage = parse_claude(CLAUDE);
    assert_eq!(usage.context_tokens, Some(5 + 300 + 46894 + 101));
    assert_eq!(usage.context_window, None);
    assert_eq!(usage.label().as_deref(), Some("Context 47k"));
}

#[test]
fn codex_has_window_and_plan_limits() {
    let usage = parse_codex(CODEX);
    assert_eq!(usage.context_tokens, Some(24228));
    assert_eq!(usage.context_window, Some(258400));
    assert_eq!(
        usage.label().as_deref(),
        Some("Context 9% · 5h limit 13% · week 15%")
    );
}

#[test]
fn nothing_recorded_means_no_label() {
    assert!(parse_claude("{\"type\":\"user\"}\n").is_empty());
    assert!(parse_codex("").is_empty());
    assert_eq!(AgentUsage::default().label(), None);
}

#[test]
fn compact_numbers() {
    assert_eq!(compact(950), "950");
    assert_eq!(compact(47_300), "47k");
    assert_eq!(compact(1_260_000), "1.3M");
}

#[test]
fn tail_starts_on_a_whole_line() {
    let dir = std::env::temp_dir().join(format!("hive-usage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    let filler = format!("{{\"type\":\"user\",\"pad\":\"{}\"}}\n", "x".repeat(1000));
    let mut text = filler.repeat(700); // ~700 KB, more than the tail
    text.push_str(CLAUDE);
    std::fs::write(&path, &text).unwrap();
    let tail = read_tail(&path).unwrap();
    assert!(tail.len() < text.len());
    assert!(tail.starts_with('{'));
    assert_eq!(parse_claude(&tail).context_tokens, Some(47300));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reads this machine's newest real Claude transcript and Codex session:
/// `cargo test -p warp --lib real_files -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_files() {
    let claude = std::env::var("HIVE_CLAUDE_TRANSCRIPT").ok();
    if let Some(path) = claude {
        println!(
            "claude: {:?}",
            read_usage(crate::terminal::CLIAgent::Claude, Some(&path), None).label()
        );
    }
    if let Ok(cwd) = std::env::var("HIVE_CODEX_CWD") {
        println!(
            "codex: {:?}",
            read_usage(crate::terminal::CLIAgent::Codex, None, Some(&cwd)).label()
        );
    }
}
