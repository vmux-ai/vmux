use std::fs::{self, OpenOptions};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::process::Command;

use super::runtime_discovery::{LinuxRuntimeCandidates, LinuxRuntimeEnv, RuntimeTransport};
use super::{DiscoveredContainerRuntime, EnvConfig, RegularLogOpenFlags, RuntimeCommandConfigured};

pub(crate) const SUPPORTS_CONTAINER_VM: bool = false;

impl From<&mut OpenOptions> for RegularLogOpenFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl From<&EnvConfig> for DiscoveredContainerRuntime {
    fn from(env_config: &EnvConfig) -> Self {
        let env = LinuxRuntimeEnv {
            docker_host: env_config.docker_host.clone(),
            xdg_runtime_dir: env_config.xdg_runtime_dir.clone(),
            home: env_config
                .home_dir
                .as_ref()
                .and_then(|path| path.to_str())
                .map(str::to_string),
            uid: Some(unsafe { libc::geteuid() }),
        };
        for candidate in LinuxRuntimeCandidates::from(&env).0 {
            let reachable = match candidate.transport {
                RuntimeTransport::Tcp => true,
                RuntimeTransport::UnixSocket => {
                    fs::metadata(&candidate.endpoint).is_ok_and(|meta| meta.file_type().is_socket())
                }
                RuntimeTransport::NamedPipe | RuntimeTransport::CliBridge => false,
            };
            if reachable {
                return Self(Some(candidate));
            }
        }
        Self(None)
    }
}

impl From<&mut Command> for RuntimeCommandConfigured {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}
