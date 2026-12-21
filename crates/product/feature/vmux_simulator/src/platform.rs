use std::process::{Child, Command, ExitStatus};

use bevy_app::App;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait SimulatorPlatform {
    fn supports_core_simulator() -> bool;

    fn register_ui(app: &mut App);

    fn set_hardware_keyboard(udid: &str, enabled: bool) -> Result<(), String>;

    fn interrupt_child(child: &Child);

    fn was_interrupted(status: ExitStatus) -> bool;

    fn kill_process_group(child: &Child);

    fn configure_process_group(command: &mut Command);
}
