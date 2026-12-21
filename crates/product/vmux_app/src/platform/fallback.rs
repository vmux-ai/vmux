use std::path::Path;

use super::ServiceHostPlatform;

pub struct Host;

impl ServiceHostPlatform for Host {
    fn restrict_service_dir(_path: &Path) {}

    fn restrict_service_socket(_path: &Path) {}
}
