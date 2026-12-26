#[cfg(feature = "browser-process")]
pub(crate) use active::configure_child_process_command_line;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use fallback as active;
#[cfg(target_os = "macos")]
pub(crate) use macos as active;
#[cfg(target_os = "windows")]
pub(crate) use windows as active;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) mod fallback;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "windows")]
pub(crate) mod windows;
