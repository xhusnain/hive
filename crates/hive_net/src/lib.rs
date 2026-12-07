//! Network rules for Hive.
//!
//! Hive is a fork of the open-source Warp terminal with all of Warp's cloud,
//! account and AI services removed. As a safety net while that code is being
//! deleted, every outgoing HTTP and WebSocket connection is checked here, and
//! connections to Warp's own services are refused before they leave the
//! machine.

/// Hosts that Hive never contacts. A host matches when it equals an entry or
/// is a subdomain of it.
const BLOCKED_HOSTS: &[&str] = &[
    // Warp's servers: app, RTC, session sharing, Oz, docs API, telemetry, updates.
    "warp.dev",
    // Firebase auth, used only by Warp's login.
    "securetoken.googleapis.com",
    "identitytoolkit.googleapis.com",
];

/// Returns `true` if Hive must not connect to `host`.
pub fn is_blocked_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    BLOCKED_HOSTS.iter().any(|blocked| {
        host == *blocked
            || host
                .strip_suffix(blocked)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

/// Returns `true` if Hive must not connect to the URL `url`.
///
/// URLs that cannot be parsed for a host are not blocked here; the HTTP or
/// WebSocket library rejects them on its own.
pub fn is_blocked_url(url: &str) -> bool {
    host_of(url).is_some_and(is_blocked_host)
}

/// Extracts the host from a URL such as `https://user@host:443/path`.
fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(stripped) = host_port.strip_prefix('[') {
        stripped.split_once(']')?.0
    } else {
        host_port.split(':').next()?
    };
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
