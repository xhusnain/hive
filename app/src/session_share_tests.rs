use super::*;

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

#[test]
fn share_args_parse() {
    assert_eq!(parse_share_args(&[]).unwrap(), ShareArgs::default());
    let parsed = parse_share_args(&strings(&["abc123", "--write", "--port", "4100"])).unwrap();
    assert_eq!(parsed.session.as_deref(), Some("abc123"));
    assert!(parsed.write);
    assert_eq!(parsed.port, 4100);
    assert!(parse_share_args(&strings(&["--shell"])).unwrap().shell);
    assert!(parse_share_args(&strings(&["abc", "--shell"])).is_err());
    assert!(parse_share_args(&strings(&["--bogus"])).is_err());
    assert_eq!(parse_share_args(&strings(&["--help"])), Err(String::new()));
}

#[test]
fn join_targets_parse() {
    assert_eq!(
        parse_join_target("100.101.1.2:4100/0a1b"),
        Some(JoinTarget {
            address: "100.101.1.2:4100".to_owned(),
            token: "0a1b".to_owned(),
        })
    );
    assert_eq!(
        parse_join_target("mybox.tail1234.ts.net:22/ff").map(|t| t.address),
        Some("mybox.tail1234.ts.net:22".to_owned())
    );
    assert_eq!(parse_join_target("100.101.1.2/abcd"), None);
    assert_eq!(parse_join_target("100.101.1.2:4100/"), None);
    assert_eq!(parse_join_target("100.101.1.2:4100/not-hex"), None);
}

#[test]
fn tokens_are_random_hex() {
    let (a, b) = (new_token(), new_token());
    assert_eq!(a.len(), 32);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn hello_needs_the_exact_token() {
    let token = "00112233445566778899aabbccddeeff";
    assert_eq!(
        check_hello(&format!("{HELLO} {token}\n"), token, false),
        Ok("OK 0\n".to_owned())
    );
    assert_eq!(
        check_hello(&format!("{HELLO} {token}\n"), token, true),
        Ok("OK 1\n".to_owned())
    );
    assert!(check_hello(&format!("{HELLO} {}\n", &token[1..]), token, false).is_err());
    assert!(check_hello(&format!("{HELLO} x{}\n", &token[1..]), token, false).is_err());
    assert!(check_hello("GET / HTTP/1.1\r\n", token, false).is_err());
}

#[test]
fn tailscale_range() {
    assert!(is_tailscale_ip("100.109.171.36".parse().unwrap()));
    assert!(is_tailscale_ip("100.64.0.1".parse().unwrap()));
    assert!(!is_tailscale_ip("100.128.0.1".parse().unwrap()));
    assert!(!is_tailscale_ip("192.168.1.10".parse().unwrap()));
}
