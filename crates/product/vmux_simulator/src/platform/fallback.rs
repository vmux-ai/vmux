#[cfg(not(unix))]
use std::process::{Child, Command, ExitStatus};

use bevy_app::{App, Plugin};

use super::HardwareKeyboardConfigured;
#[cfg(not(unix))]
use super::{ChildInterrupted, InterruptedStatus, ProcessGroupConfigured, ProcessGroupKilled};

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

#[cfg(not(unix))]
impl From<&Child> for ChildInterrupted {
    fn from(_child: &Child) -> Self {
        Self(())
    }
}

#[cfg(not(unix))]
impl From<ExitStatus> for InterruptedStatus {
    fn from(_status: ExitStatus) -> Self {
        Self(false)
    }
}

#[cfg(not(unix))]
impl From<&Child> for ProcessGroupKilled {
    fn from(_child: &Child) -> Self {
        Self(())
    }
}

#[cfg(not(unix))]
impl From<&mut Command> for ProcessGroupConfigured {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}
