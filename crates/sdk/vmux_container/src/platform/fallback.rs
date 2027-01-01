use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

use super::{DiscoveredContainerRuntime, EnvConfig, RegularLogOpenFlags, RuntimeCommandConfigured};

pub(crate) const SUPPORTS_CONTAINER_VM: bool = false;

impl From<&mut OpenOptions> for RegularLogOpenFlags {
    fn from(options: &mut OpenOptions) -> Self {
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(not(unix))]
        let _ = options;
        Self(())
    }
}

impl From<&EnvConfig> for DiscoveredContainerRuntime {
    fn from(_env: &EnvConfig) -> Self {
        Self(None)
    }
}

impl From<&mut Command> for RuntimeCommandConfigured {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}
