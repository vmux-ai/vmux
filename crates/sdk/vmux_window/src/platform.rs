#[cfg(feature = "shutdown-signal")]
use std::future::Future;
#[cfg(feature = "relaunch")]
use std::path::Path;
#[cfg(feature = "shutdown-signal")]
use std::pin::Pin;

#[cfg(feature = "native")]
use bevy_ecs::entity::Entity;
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;

#[cfg(feature = "native")]
use crate::backdrop::{BackdropEnvConfig, WindowBackdropConfig};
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

#[cfg(any(feature = "native", feature = "notify"))]
#[derive(Clone, Copy)]
pub(crate) struct PlatformQuery(pub(crate) ());

#[cfg(feature = "notify")]
#[derive(Clone, Copy)]
pub(crate) struct NotificationAuthRequested(pub(crate) ());

#[cfg(feature = "notify")]
pub(crate) struct NotificationBatch<'a, F> {
    pub(crate) events: &'a [OsNotify],
    pub(crate) next_id: F,
}

#[cfg(feature = "notify")]
#[derive(Clone, Copy)]
pub(crate) struct PostedNotifications(pub(crate) ());

#[cfg(feature = "relaunch")]
pub(crate) struct RelaunchRequest<'a> {
    pub(crate) exe: &'a Path,
    pub(crate) profile: &'a str,
    pub(crate) data_dir: Option<&'a str>,
    pub(crate) dyld_library_path: Option<&'a str>,
}

#[cfg(feature = "relaunch")]
#[derive(Clone, Copy)]
pub(crate) struct SpawnedRelaunch(pub(crate) ());

#[cfg(feature = "shutdown-signal")]
pub(crate) struct ShutdownSignalRequest<F> {
    pub(crate) sender: MessageSender<ShutdownRequested>,
    pub(crate) wake: F,
}

#[cfg(feature = "shutdown-signal")]
pub(crate) struct ShutdownSignalFuture(pub(crate) Pin<Box<dyn Future<Output = ()> + Send>>);

#[cfg(all(feature = "native", feature = "menu-native"))]
#[derive(Clone, Copy)]
pub(crate) struct NeedsNativeMenuWindow(pub(crate) bool);

#[cfg(all(feature = "native", feature = "menu-native"))]
#[derive(Clone, Copy)]
pub(crate) struct NativeMenuWindowHandle(pub(crate) Option<isize>);

#[cfg(feature = "native")]
pub(crate) struct WindowBackdropApply<'a> {
    pub(crate) window_entity: Entity,
    pub(crate) config: WindowBackdropConfig,
    pub(crate) env: &'a BackdropEnvConfig,
}
