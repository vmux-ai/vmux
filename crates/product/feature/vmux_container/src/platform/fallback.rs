use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

use bevy_app::App;

use super::runtime_discovery::DiscoveredRuntime;
use super::{ContainerEnvConfig, ContainerPlatform};

pub(crate) struct Host;

impl ContainerPlatform for Host {
    fn supports_container_vm() -> bool {
        false
    }

    fn apply_regular_log_open_flags(options: &mut OpenOptions) {
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(not(unix))]
        let _ = options;
    }

    fn register_vm_ui(_app: &mut App) {}

    fn register_explorer_ui(_app: &mut App) {}

    fn discover_runtime(_env: &ContainerEnvConfig) -> Option<DiscoveredRuntime> {
        None
    }

    fn configure_runtime_command(_command: &mut Command) {}
}
