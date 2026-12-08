use super::*;

#[test]
fn blocks_hive_hosts_and_subdomains() {
    assert!(is_blocked_host("hive.dev"));
    assert!(is_blocked_host("app.hive.dev"));
    assert!(is_blocked_host("RTC.App.Hive.Dev."));
    assert!(is_blocked_host("securetoken.googleapis.com"));
}

#[test]
fn allows_other_hosts() {
    assert!(!is_blocked_host("nothive.dev"));
    assert!(!is_blocked_host("hive.dev.example.com"));
    assert!(!is_blocked_host("github.com"));
    assert!(!is_blocked_host("api.anthropic.com"));
    assert!(!is_blocked_host("storage.googleapis.com"));
}

#[test]
fn checks_urls() {
    assert!(is_blocked_url("https://app.hive.dev/graphql"));
    assert!(is_blocked_url("wss://rtc.app.hive.dev/graphql/v2"));
    assert!(is_blocked_url("https://user:pw@oz.hive.dev:443/x?y#z"));
    assert!(!is_blocked_url("https://github.com/xhusnain/hive"));
    assert!(!is_blocked_url("http://[::1]:8080/"));
    assert!(!is_blocked_url("not a url"));
}
