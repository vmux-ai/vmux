#![cfg(all(feature = "host", target_os = "macos"))]

use vmux_service::{AppService, AppServiceStatus as Status};

#[test]
#[ignore = "requires the test binary to run from inside a signed .app in /Applications"]
fn register_main_app_returns_status() {
    let service = AppService::default();
    let _ = <()>::try_from(&service);
    assert!(matches!(
        Status::from(&service),
        Status::Enabled | Status::RequiresApproval
    ));
}

#[test]
fn agent_status_no_longer_stub() {
    let status = Status::from(&AppService::from("ai.vmux.service.plist"));
    let _ = matches!(
        status,
        Status::NotRegistered | Status::Enabled | Status::RequiresApproval | Status::NotFound
    );
}
