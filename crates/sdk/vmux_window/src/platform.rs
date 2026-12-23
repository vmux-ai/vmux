#[cfg(feature = "shutdown-signal")]
use std::future::Future;
#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(all(
    feature = "native",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        feature = "menu-native",
    )
))]
use bevy_ecs::entity::Entity;
#[cfg(all(feature = "dialog", not(target_os = "ios")))]
use rfd::{
    MessageButtons, MessageDialog, MessageDialogResult as RfdMessageDialogResult, MessageLevel,
};
#[cfg(feature = "tray")]
use tray_icon::{Icon, TrayIcon};
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;
use vmux_page::PageAppearance;

#[cfg(feature = "dialog")]
use crate::dialog::{MessageDialogRequest, MessageDialogResult};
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

#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod linux;
#[cfg(all(
    target_os = "macos",
    any(
        feature = "macos-glass",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
pub(crate) mod macos;
#[cfg(all(unix, any(feature = "relaunch", feature = "shutdown-signal")))]
mod unix;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
pub(crate) type Host = fallback::Platform;
#[cfg(all(
    target_os = "linux",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
pub(crate) type Host = linux::Platform;
#[cfg(all(
    target_os = "macos",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
pub(crate) type Host = macos::Platform;
#[cfg(all(
    target_os = "windows",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        all(feature = "native", feature = "menu-native"),
    )
))]
pub(crate) type Host = windows::Platform;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WindowGlassStyle {
    None,
    #[default]
    Mica,
    Acrylic,
    Tabbed,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WindowCornerStyle {
    #[default]
    Default,
    Square,
    Round,
    RoundSmall,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Default for SurfaceRgb {
    fn default() -> Self {
        Self {
            r: 24,
            g: 24,
            b: 27,
        }
    }
}

impl From<[f32; 3]> for SurfaceRgb {
    fn from([r, g, b]: [f32; 3]) -> Self {
        Self {
            r: (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            g: (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            b: (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SystemAppearance {
    Light,
    #[default]
    Dark,
    Unknown,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BackdropOutcome {
    Applied,
    SolidFallback,
    #[default]
    Unsupported,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowBackdropConfig {
    pub style: WindowGlassStyle,
    pub appearance: PageAppearance,
    pub corners: WindowCornerStyle,
    pub frameless: bool,
    pub caption_color: Option<SurfaceRgb>,
    pub fallback_background: SurfaceRgb,
}

#[cfg(feature = "dialog")]
impl From<MessageDialogRequest> for MessageDialogResult {
    fn from(request: MessageDialogRequest) -> Self {
        #[cfg(not(target_os = "ios"))]
        {
            let result: RfdMessageDialogResult = MessageDialog::new()
                .set_level(MessageLevel::from(request.level))
                .set_title(request.title)
                .set_description(request.description)
                .set_buttons(MessageButtons::from(request.buttons))
                .show();
            Self::from((request.buttons, result))
        }
        #[cfg(target_os = "ios")]
        {
            let _ = request;
            Self(false)
        }
    }
}

#[cfg(any(
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
    feature = "tray",
    all(feature = "native", feature = "menu-native"),
))]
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

    #[allow(dead_code)]
    fn detect_system_appearance() -> SystemAppearance;

    #[cfg(feature = "native")]
    #[allow(dead_code)]
    fn apply_window_backdrop(
        window_entity: Entity,
        config: WindowBackdropConfig,
    ) -> BackdropOutcome;
}
