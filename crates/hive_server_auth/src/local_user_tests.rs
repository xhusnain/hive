use super::*;

#[test]
fn system_display_name_is_never_empty() {
    assert!(!system_display_name().trim().is_empty());
}
