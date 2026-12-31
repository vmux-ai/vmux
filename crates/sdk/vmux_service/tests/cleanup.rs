#![cfg(feature = "host")]

use vmux_service::LegacyRegistrations;
use vmux_test::TempDir;

#[test]
fn finds_and_lists_legacy_plists() {
    let dir = TempDir::new("vmux-svc-cleanup-list").unwrap();
    dir.write_file("ai.vmux.service.plist", "<plist/>").unwrap();
    dir.write_file("ai.vmux.service.dev.plist", "<plist/>")
        .unwrap();
    dir.write_file("ai.vmux.service.abc1234.plist", "<plist/>")
        .unwrap();
    dir.write_file("com.unrelated.app.plist", "<plist/>")
        .unwrap();

    let found = LegacyRegistrations::try_from(dir.path()).unwrap();
    assert_eq!(
        found.as_ref().len(),
        3,
        "should find 3 vmux plists, ignoring unrelated: {found:?}"
    );
}

#[test]
fn filters_plists_by_service_label_prefix() {
    let dir = TempDir::new("vmux-svc-cleanup-labels").unwrap();
    dir.write_file("ai.vmux.service.dev.plist", "<plist/>")
        .unwrap();
    dir.write_file("ai.vmux.service.plist", "<plist/>").unwrap();
    dir.write_file("ai.vmux.service2.plist", "<plist/>")
        .unwrap();
    dir.write_file("com.other.plist", "<plist/>").unwrap();

    let found = LegacyRegistrations::try_from(dir.path()).unwrap();
    let mut names: Vec<_> = found
        .as_ref()
        .iter()
        .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec!["ai.vmux.service.dev.plist", "ai.vmux.service.plist"]
    );
}

#[test]
fn cleanup_removes_files() {
    let dir = TempDir::new("vmux-svc-cleanup-rm").unwrap();
    let plist = dir
        .write_file("ai.vmux.service.dev.plist", "<plist/>")
        .unwrap();
    assert!(plist.exists());

    let found = LegacyRegistrations::try_from(dir.path()).unwrap();
    assert_eq!(usize::try_from(found).unwrap(), 1);
    assert!(!plist.exists());
}

#[test]
fn cleanup_is_idempotent_when_no_files_present() {
    let dir = TempDir::new("vmux-svc-cleanup-empty").unwrap();
    let found = LegacyRegistrations::try_from(dir.path()).unwrap();
    assert!(found.as_ref().is_empty());
}
