use std::fs::OpenOptions;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::process::Command;

use bevy_app::App;

use super::ContainerPlatform;
use crate::runtime_discovery::{
    DiscoveredRuntime, LinuxRuntimeCandidates, LinuxRuntimeEnv, RuntimeTransport,
};

pub(crate) struct Host;

impl ContainerPlatform for Host {
    fn supports_container_vm() -> bool {
        false
    }

    fn apply_regular_log_open_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn register_vm_ui(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::VmPage::plugin());
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn register_explorer_ui(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins((
            crate::ui::explorer::HttpPage::plugin(),
            crate::ui::explorer::SqlPage::plugin(),
        ));
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn discover_runtime() -> Option<DiscoveredRuntime> {
        let env = LinuxRuntimeEnv {
            docker_host: std::env::var("DOCKER_HOST").ok(),
            xdg_runtime_dir: std::env::var("XDG_RUNTIME_DIR").ok(),
            home: std::env::var("HOME").ok(),
            uid: Some(unsafe { libc::geteuid() }),
        };
        for candidate in LinuxRuntimeCandidates::from(&env).0 {
            let reachable = match candidate.transport {
                RuntimeTransport::Tcp => true,
                RuntimeTransport::UnixSocket => std::fs::metadata(&candidate.endpoint)
                    .is_ok_and(|meta| meta.file_type().is_socket()),
                RuntimeTransport::NamedPipe | RuntimeTransport::CliBridge => false,
            };
            if reachable {
                return Some(candidate);
            }
        }
        None
    }

    fn configure_runtime_command(_command: &mut Command) {}
}
