use super::*;

#[test]
fn parses_plain_and_v_prefixed_versions() {
    assert_eq!(parse_version("v0.1.3"), Some((0, 1, 3)));
    assert_eq!(parse_version("1.20.0"), Some((1, 20, 0)));
}

#[test]
fn rejects_non_semver_tags() {
    assert_eq!(parse_version("v0.2025.01.07.08.02.stable_02"), None);
    assert_eq!(parse_version("v1.2"), None);
    assert_eq!(parse_version("v1.2.3-beta"), None);
    assert_eq!(parse_version("latest"), None);
}

#[test]
fn compares_numerically_not_alphabetically() {
    assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
    assert!(parse_version("v1.0.0") > parse_version("v0.99.99"));
}

#[test]
fn download_url_points_at_this_platforms_file() {
    let release = GitHubRelease {
        tag_name: "v0.2.0".into(),
        html_url: "https://github.com/xhusnain/hive/releases/tag/v0.2.0".into(),
        draft: false,
        prerelease: false,
    };
    let url = download_url_for_platform(&release);
    if cfg!(any(target_os = "macos", windows)) {
        assert!(url.starts_with("https://github.com/xhusnain/hive/releases/download/v0.2.0/Hive-"));
    } else {
        assert_eq!(url, release.html_url);
    }
}
