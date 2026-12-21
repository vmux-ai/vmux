#[cfg(feature = "shutdown-signal")]
use std::future::Future;
#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(all(feature = "native", feature = "menu-native"))]
use bevy_ecs::entity::Entity;
#[cfg(feature = "tray")]
use tray_icon::{Icon, TrayIcon};
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;

#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, any(feature = "relaunch", feature = "shutdown-signal")))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) type Host = fallback::Platform;
#[cfg(target_os = "linux")]
pub(crate) type Host = linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(target_os = "windows")]
pub(crate) type Host = windows::Platform;

pub(crate) trait WindowPlatform {
    #[cfg(feature = "notify")]
    fn request_notification_auth();

    #[cfg(feature = "notify")]
    fn post_notifications(events: &[OsNotify], next_id: impl FnMut() -> String);

    #[cfg(feature = "tray")]
    fn tray_available() -> bool;

    #[cfg(feature = "tray")]
    fn pump_tray_events();

    #[cfg(feature = "tray")]
    fn set_tray_icon(tray: &TrayIcon, icon: Icon, as_template: bool) -> Result<(), String>;

    #[cfg(feature = "relaunch")]
    fn spawn_relaunch(exe: &Path, profile: &str, data_dir: Option<&str>) -> Result<(), String>;

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send;

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn needs_native_menu_window() -> bool;

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn native_menu_window_handle(window_entity: Entity) -> Option<isize>;
}
