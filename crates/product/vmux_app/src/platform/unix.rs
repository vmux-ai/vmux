use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::ServiceHostPlatform;

pub struct Host;

impl ServiceHostPlatform for Host {
    fn restrict_service_dir(path: &Path) {
        let _ = fs::set_permissions(path, Permissions::from_mode(0o700));
    }

    fn restrict_service_socket(path: &Path) {
        let _ = fs::set_permissions(path, Permissions::from_mode(0o600));
    }
}
