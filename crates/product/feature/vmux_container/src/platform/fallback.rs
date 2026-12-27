use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

use bevy_app::{App, Plugin};

use super::{
    ContainerEnvConfig, DiscoveredContainerRuntime, RegularLogOpenFlags, RuntimeCommandConfigured,
};

pub(crate) const SUPPORTS_CONTAINER_VM: bool = false;

pub(crate) struct PlatformContainerUiPlugin {
    pub(crate) vm: bool,
    pub(crate) explorer: bool,
}

impl Plugin for PlatformContainerUiPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let _ = (app, self.vm, self.explorer);
    }
}

impl From<&mut OpenOptions> for RegularLogOpenFlags {
    fn from(options: &mut OpenOptions) -> Self {
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(not(unix))]
        let _ = options;
        Self(())
    }
}

impl From<&ContainerEnvConfig> for DiscoveredContainerRuntime {
    fn from(_env: &ContainerEnvConfig) -> Self {
        Self(None)
    }
}

impl From<&mut Command> for RuntimeCommandConfigured {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}
