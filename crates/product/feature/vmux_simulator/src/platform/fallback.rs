use std::process::{Child, Command, ExitStatus};

use bevy_app::App;

use super::SimulatorPlatform;
#[cfg(unix)]
use super::unix::{UnixChild, UnixExitStatus, UnixProcessGroup};

pub(crate) struct Host;

impl SimulatorPlatform for Host {
    fn supports_core_simulator() -> bool {
        false
    }

    fn register_ui(_app: &mut App) {}

    fn set_hardware_keyboard(_udid: &str, _enabled: bool) -> Result<(), String> {
        Err("CoreSimulator hardware keyboard control is unavailable".to_string())
    }

    fn interrupt_child(child: &Child) {
        #[cfg(unix)]
        UnixChild(child).interrupt();
        #[cfg(not(unix))]
        let _ = child;
    }

    fn was_interrupted(status: ExitStatus) -> bool {
        #[cfg(unix)]
        {
            UnixExitStatus(status).was_interrupted()
        }
        #[cfg(not(unix))]
        {
            let _ = status;
            false
        }
    }

    fn kill_process_group(child: &Child) {
        #[cfg(unix)]
        UnixChild(child).kill_process_group();
        #[cfg(not(unix))]
        let _ = child;
    }

    fn configure_process_group(command: &mut Command) {
        #[cfg(unix)]
        UnixProcessGroup::OWN.configure(command);
        #[cfg(not(unix))]
        let _ = command;
    }
}
