use std::process::{Child, Command, ExitStatus};

use bevy_app::{App, Plugin};

#[cfg(unix)]
use super::unix::{UnixChild, UnixExitStatus, UnixProcessGroup};
use super::{
    ChildInterrupted, HardwareKeyboardConfigured, InterruptedStatus, ProcessGroupConfigured,
    ProcessGroupKilled,
};

pub(crate) const SUPPORTS_CORE_SIMULATOR: bool = false;

pub(crate) struct PlatformSimulatorUiPlugin;

impl Plugin for PlatformSimulatorUiPlugin {
    fn build(&self, _app: &mut App) {}
}

impl TryFrom<(&str, bool)> for HardwareKeyboardConfigured {
    type Error = String;

    fn try_from((_udid, _enabled): (&str, bool)) -> Result<Self, String> {
        Err("CoreSimulator hardware keyboard control is unavailable".to_string())
    }
}

impl From<&Child> for ChildInterrupted {
    fn from(child: &Child) -> Self {
        #[cfg(unix)]
        UnixChild(child).interrupt();
        #[cfg(not(unix))]
        let _ = child;
        Self(())
    }
}

impl From<ExitStatus> for InterruptedStatus {
    fn from(status: ExitStatus) -> Self {
        #[cfg(unix)]
        {
            Self(UnixExitStatus(status).was_interrupted())
        }
        #[cfg(not(unix))]
        {
            let _ = status;
            Self(false)
        }
    }
}

impl From<&Child> for ProcessGroupKilled {
    fn from(child: &Child) -> Self {
        #[cfg(unix)]
        UnixChild(child).kill_process_group();
        #[cfg(not(unix))]
        let _ = child;
        Self(())
    }
}

impl From<&mut Command> for ProcessGroupConfigured {
    fn from(command: &mut Command) -> Self {
        #[cfg(unix)]
        UnixProcessGroup::OWN.configure(command);
        #[cfg(not(unix))]
        let _ = command;
        Self(())
    }
}
