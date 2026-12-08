use super::*;

fn commit(sha: &str, message: &str, date: &str) -> GitHubCommit {
    GitHubCommit {
        sha: sha.to_owned(),
        html_url: format!("https://github.com/xhusnain/hive/commit/{sha}"),
        commit: GitHubCommitDetail {
            message: message.to_owned(),
            committer: Some(GitHubSignature {
                date: Some(date.to_owned()),
            }),
        },
    }
}

#[test]
fn identical_is_up_to_date() {
    let comparison = GitHubComparison {
        ahead_by: 0,
        commits: vec![],
    };
    assert_eq!(status_from_comparison(comparison), UpdateStatus::UpToDate);
}

#[test]
fn newer_changes_are_listed_newest_first() {
    let comparison = GitHubComparison {
        ahead_by: 2,
        commits: vec![
            commit(
                "aaaaaaa1111",
                "Older change\n\nDetails",
                "2026-12-07T10:00:00Z",
            ),
            commit("bbbbbbb2222", "Newer change", "2026-12-08T09:30:00Z"),
        ],
    };
    let UpdateStatus::Available { changes, total } = status_from_comparison(comparison) else {
        panic!("expected changes");
    };
    assert_eq!(total, 2);
    assert_eq!(changes[0].title, "Newer change");
    assert_eq!(changes[0].id, "bbbbbbb");
    assert_eq!(changes[0].date, "2026-12-08");
    assert_eq!(changes[1].title, "Older change");
}

#[test]
fn comparison_json_parses() {
    let json = r#"{"status":"ahead","ahead_by":1,"commits":[{"sha":"0123456789abcdef","html_url":"https://x","commit":{"message":"Fix it","committer":{"date":"2026-12-08T00:00:00Z"}}}]}"#;
    let comparison: GitHubComparison = serde_json::from_str(json).unwrap();
    let UpdateStatus::Available { changes, .. } = status_from_comparison(comparison) else {
        panic!("expected changes");
    };
    assert_eq!(changes[0].id, "0123456");
}
