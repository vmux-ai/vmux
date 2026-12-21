use std::process::{Child, Command, ExitStatus};

use bevy_app::App;

use super::SimulatorPlatform;
#[cfg(unix)]
use super::unix::UnixHost;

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
        UnixHost::interrupt_child(child);
        #[cfg(not(unix))]
        let _ = child;
    }

    fn was_interrupted(status: ExitStatus) -> bool {
        #[cfg(unix)]
        {
            UnixHost::was_interrupted(status)
        }
        #[cfg(not(unix))]
        {
            let _ = status;
            false
        }
    }

    fn kill_process_group(child: &Child) {
        #[cfg(unix)]
        UnixHost::kill_process_group(child);
        #[cfg(not(unix))]
        let _ = child;
    }

    fn configure_process_group(command: &mut Command) {
        #[cfg(unix)]
        UnixHost::configure_process_group(command);
        #[cfg(not(unix))]
        let _ = command;
    }
}
