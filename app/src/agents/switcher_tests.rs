use super::matches;

#[test]
fn matching_is_a_case_insensitive_subsequence() {
    assert!(matches("", "anything"));
    assert!(matches("cc", "Claude Code"));
    assert!(matches("part 2", "Codex · Part 2 · add search"));
    assert!(!matches("xyz", "Claude Code"));
    assert!(!matches("edoc", "Code"));
}
