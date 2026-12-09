#[cfg(feature = "diagnostics")]
pub mod diagnostics;
#[cfg(feature = "dialog")]
pub(crate) mod dialog;
#[cfg(all(target_os = "macos", feature = "macos-glass"))]
pub(crate) mod glass;
#[cfg(all(feature = "notify", target_os = "macos"))]
pub(crate) mod notify;
#[cfg(feature = "relaunch")]
pub mod relaunch;
#[cfg(feature = "shutdown-signal")]
pub(crate) mod shutdown_signal;
#[cfg(all(target_os = "macos", feature = "macos-glass"))]
pub(crate) mod splash;
#[cfg(feature = "tray")]
pub(crate) mod tray;
#[cfg(feature = "update")]
pub(crate) mod update;
