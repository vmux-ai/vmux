use std::fs::OpenOptions;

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

pub(crate) trait ContainerPlatform {
    fn supports_container_vm() -> bool;

    fn apply_regular_log_open_flags(options: &mut OpenOptions);

    fn register_vm_ui(app: &mut App);

    fn register_explorer_ui(app: &mut App);
}
