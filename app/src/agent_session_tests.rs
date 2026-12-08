use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn session_command_round_trips_to_the_agent_command() {
    let command = session_command(
        "ab12cd34ef56",
        "claude",
        "fix login",
        "claude 'Fix the login bug'",
    );
    assert_eq!(
        command,
        "\"$HIVE_BIN\" --agent-session run ab12cd34ef56 --agent claude --title 'fix login' -- claude 'Fix the login bug'"
    );
    assert_eq!(
        inner_agent_command(&command),
        Some("claude 'Fix the login bug'")
    );
    assert_eq!(
        inner_agent_command(&format!("PORT=4100 {command}")),
        Some("claude 'Fix the login bug'")
    );
    assert_eq!(inner_agent_command("claude 'x' -- y"), None);
}

#[test]
fn parses_run_and_hold_arguments() {
    let parsed = parse_args(&args(&[
        "hold", "ab12", "--agent", "codex", "--title", "t", "--size", "120x40", "--", "codex",
        "do it",
    ]))
    .unwrap();
    assert_eq!(parsed.mode, Mode::Hold);
    assert_eq!(parsed.id, "ab12");
    assert_eq!(parsed.agent, "codex");
    assert_eq!(parsed.size, Some((120, 40)));
    assert_eq!(parsed.command, args(&["codex", "do it"]));

    let attach_only = parse_args(&args(&["run", "ab12"])).unwrap();
    assert!(attach_only.command.is_empty());
    assert!(parse_args(&args(&["run", "../x"])).is_err());
    assert!(parse_args(&args(&["start", "ab12"])).is_err());
}

#[test]
fn replay_keeps_the_tail_from_a_line_start() {
    let mut buffer = vec![b'a'; REPLAY_BYTES];
    buffer.extend_from_slice(b"xx\nlast line");
    trim_replay(&mut buffer);
    assert!(buffer.len() <= REPLAY_BYTES);
    assert!(buffer.ends_with(b"last line"));
    let mut small = b"short".to_vec();
    trim_replay(&mut small);
    assert_eq!(small, b"short");
}

#[test]
fn frames_round_trip() {
    let mut bytes = encode_frame(FRAME_RESIZE, &resize_payload(132, 43));
    bytes.extend(encode_frame(FRAME_DATA, b"hi"));
    let mut reader = std::io::Cursor::new(bytes);
    let (kind, payload) = read_frame(&mut reader).unwrap();
    assert_eq!(
        (kind, parse_resize(&payload)),
        (FRAME_RESIZE, Some((132, 43)))
    );
    assert_eq!(
        read_frame(&mut reader).unwrap(),
        (FRAME_DATA, b"hi".to_vec())
    );
    assert!(read_frame(&mut reader).is_err());
}

#[test]
fn ids_are_twelve_hex_characters() {
    let id = new_id();
    assert_eq!(id.len(), 12);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
}
