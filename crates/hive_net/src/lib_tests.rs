use super::*;

#[test]
fn blocks_warp_hosts_and_subdomains() {
    assert!(is_blocked_host("warp.dev"));
    assert!(is_blocked_host("app.warp.dev"));
    assert!(is_blocked_host("RTC.App.Warp.Dev."));
    assert!(is_blocked_host("securetoken.googleapis.com"));
}

#[test]
fn allows_other_hosts() {
    assert!(!is_blocked_host("notwarp.dev"));
    assert!(!is_blocked_host("warp.dev.example.com"));
    assert!(!is_blocked_host("github.com"));
    assert!(!is_blocked_host("api.anthropic.com"));
    assert!(!is_blocked_host("storage.googleapis.com"));
}

#[test]
fn checks_urls() {
    assert!(is_blocked_url("https://app.warp.dev/graphql"));
    assert!(is_blocked_url("wss://rtc.app.warp.dev/graphql/v2"));
    assert!(is_blocked_url("https://user:pw@oz.warp.dev:443/x?y#z"));
    assert!(!is_blocked_url("https://github.com/warpdotdev/warp"));
    assert!(!is_blocked_url("http://[::1]:8080/"));
    assert!(!is_blocked_url("not a url"));
}
