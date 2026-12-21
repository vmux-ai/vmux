use std::fs::OpenOptions;

use bevy_app::App;

use super::ContainerPlatform;
#[cfg(unix)]
use super::unix::UnixHost;

pub(crate) struct Host;

impl ContainerPlatform for Host {
    fn supports_container_vm() -> bool {
        false
    }

    fn apply_regular_log_open_flags(options: &mut OpenOptions) {
        #[cfg(unix)]
        UnixHost::apply_regular_log_open_flags(options);
        #[cfg(not(unix))]
        let _ = options;
    }

    fn register_vm_ui(_app: &mut App) {}

    fn register_explorer_ui(_app: &mut App) {}
}
