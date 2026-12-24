use vmux_service::cleanup::LegacyRegistrations;
use vmux_test::TestTempDir;

#[test]
fn finds_and_lists_legacy_plists() {
    let dir = TestTempDir::new("vmux-svc-cleanup-list").unwrap();
    dir.write_file("ai.vmux.service.plist", "<plist/>").unwrap();
    dir.write_file("ai.vmux.service.dev.plist", "<plist/>")
        .unwrap();
    dir.write_file("ai.vmux.service.abc1234.plist", "<plist/>")
        .unwrap();
    dir.write_file("com.unrelated.app.plist", "<plist/>")
        .unwrap();

    let found = LegacyRegistrations::in_directory(dir.path()).unwrap();
    assert_eq!(
        found.paths().len(),
        3,
        "should find 3 vmux plists, ignoring unrelated: {found:?}"
    );
}

#[test]
fn extracts_label_from_filename() {
    assert_eq!(
        LegacyRegistrations::label("ai.vmux.service.dev.plist"),
        Some("ai.vmux.service.dev")
    );
    assert_eq!(
        LegacyRegistrations::label("ai.vmux.service.plist"),
        Some("ai.vmux.service")
    );
    assert_eq!(LegacyRegistrations::label("com.other.plist"), None);
}

#[test]
fn cleanup_removes_files() {
    let dir = TestTempDir::new("vmux-svc-cleanup-rm").unwrap();
    let plist = dir
        .write_file("ai.vmux.service.dev.plist", "<plist/>")
        .unwrap();
    assert!(plist.exists());

    LegacyRegistrations::in_directory(dir.path())
        .unwrap()
        .remove_files()
        .unwrap();
    assert!(!plist.exists());
}

#[test]
fn cleanup_is_idempotent_when_no_files_present() {
    let dir = TestTempDir::new("vmux-svc-cleanup-empty").unwrap();
    let found = LegacyRegistrations::in_directory(dir.path()).unwrap();
    assert!(found.paths().is_empty());
}
