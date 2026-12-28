#[cfg(feature = "shutdown-signal")]
use std::future::Future;
#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(feature = "native")]
use bevy_ecs::entity::Entity;
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;

#[cfg(feature = "native")]
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance, WindowBackdropConfig};
#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

#[cfg(all(target_os = "macos", feature = "macos-glass"))]
pub mod macos_glass {
    pub use crate::platform::macos::{
        MacosGlassPlugin, MacosGlassSet, MacosSplashPlugin, MacosSplashSet, NativeSplashPanel,
        NativeWindowGlass, SplashPanel, SplashPanelActive, SplashPanelHandle,
        ToggleNativeFullscreen, WindowBackdrop, WindowGlassHandles, WindowGlassInstalled,
        WindowGlassManaged, WindowSurface,
    };
}

#[cfg(all(not(target_os = "macos"), feature = "macos-glass"))]
pub mod macos_glass {}

#[cfg(feature = "dialog")]
pub(crate) mod dialog;
#[cfg(feature = "display")]
pub(crate) mod display;
#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
mod fallback;
#[cfg(feature = "hotkey")]
pub(crate) mod hotkey;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod linux;
#[cfg(all(
    target_os = "macos",
    any(
        feature = "macos-glass",
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
pub(crate) mod macos;
#[cfg(feature = "menu-native")]
pub(crate) mod menu;
#[cfg(feature = "tray")]
pub(crate) mod tray;
#[cfg(all(unix, any(feature = "relaunch", feature = "shutdown-signal")))]
mod unix;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
pub(crate) type Host = fallback::Platform;
#[cfg(all(
    target_os = "linux",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
pub(crate) type Host = linux::Platform;
#[cfg(all(
    target_os = "macos",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
pub(crate) type Host = macos::Platform;
#[cfg(all(
    target_os = "windows",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
    )
))]
pub(crate) type Host = windows::Platform;

#[cfg(any(
    feature = "native",
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
))]
pub(crate) trait WindowPlatform {
    #[cfg(feature = "notify")]
    fn request_notification_auth();

    #[cfg(feature = "notify")]
    fn post_notifications(events: &[OsNotify], next_id: impl FnMut() -> String);

    #[cfg(feature = "relaunch")]
    fn spawn_relaunch(
        exe: &Path,
        profile: &str,
        data_dir: Option<&str>,
        dyld_library_path: Option<&str>,
    ) -> Result<(), String>;

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send;

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn needs_native_menu_window() -> bool;

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn native_menu_window_handle(window_entity: Entity) -> Option<isize>;

    #[cfg(feature = "native")]
    fn read_backdrop_env() -> BackdropEnvConfig;

    #[cfg(feature = "native")]
    fn detect_system_appearance(env: &BackdropEnvConfig) -> SystemAppearance;

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        window_entity: Entity,
        config: WindowBackdropConfig,
        env: &BackdropEnvConfig,
    ) -> BackdropOutcome;
}
