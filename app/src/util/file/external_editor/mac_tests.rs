use super::is_hive_bundle;

#[test]
fn is_hive_bundle_recognises_hive_channels() {
    assert!(is_hive_bundle("dev.hive.Hive"));
    assert!(is_hive_bundle("dev.hive.HiveDev"));
    assert!(is_hive_bundle("dev.hive.HivePreview"));
    assert!(is_hive_bundle("dev.hive.HiveOss"));
}

#[test]
fn is_hive_bundle_rejects_other_apps() {
    assert!(!is_hive_bundle("com.microsoft.VSCode"));
    assert!(!is_hive_bundle("com.apple.TextEdit"));
    assert!(!is_hive_bundle("dev.zed.Zed"));
    assert!(!is_hive_bundle("invalid"));
    assert!(!is_hive_bundle(""));
}
