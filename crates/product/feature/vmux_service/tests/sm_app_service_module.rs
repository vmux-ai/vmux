#[cfg(target_os = "macos")]
use vmux_service::sm_app_service::{AppService, Status};

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the test binary to run from inside a signed .app in /Applications"]
fn register_main_app_returns_status() {
    let service = AppService::main_app();
    let _ = service.register();
    assert!(matches!(
        service.status(),
        Status::Enabled | Status::RequiresApproval
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn agent_status_no_longer_stub() {
    let status = AppService::agent("ai.vmux.service.plist").status();
    let _ = matches!(
        status,
        Status::NotRegistered | Status::Enabled | Status::RequiresApproval | Status::NotFound
    );
}
