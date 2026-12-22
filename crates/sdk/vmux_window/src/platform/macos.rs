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
#[cfg(feature = "notify")]
use block2::RcBlock;
#[cfg(feature = "notify")]
use objc2::rc::Retained;
#[cfg(feature = "notify")]
use objc2::runtime::Bool;
#[cfg(feature = "tray")]
use objc2_foundation::MainThreadMarker;
#[cfg(feature = "notify")]
use objc2_foundation::{NSBundle, NSError, NSString};
#[cfg(feature = "notify")]
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSound, UNUserNotificationCenter,
};
#[cfg(feature = "tray")]
use tray_icon::{Icon, TrayIcon};
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;

#[cfg(any(feature = "relaunch", feature = "shutdown-signal"))]
use super::unix::UnixPlatform;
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
use super::{BackdropOutcome, WindowBackdropConfig, WindowGlassStyle};
#[cfg(any(
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
    feature = "tray",
    all(feature = "native", feature = "menu-native"),
))]
use super::{SystemAppearance, WindowPlatform};
#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

#[cfg(feature = "macos-glass")]
pub use glass::{
    MacosGlassPlugin, MacosGlassSet, NativeWindowGlass, ToggleNativeFullscreen, WindowBackdrop,
    WindowGlassHandles, WindowGlassInstalled, WindowGlassManaged, WindowSurface,
};
#[cfg(feature = "macos-glass")]
pub use splash::{
    MacosSplashPlugin, MacosSplashSet, NativeSplashPanel, SplashPanel, SplashPanelActive,
    SplashPanelHandle,
};

#[cfg(feature = "macos-glass")]
mod glass;
#[cfg(feature = "macos-glass")]
mod splash;

#[cfg(any(
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
    feature = "tray",
    all(feature = "native", feature = "menu-native"),
))]
pub(crate) struct Platform;

#[cfg(feature = "notify")]
impl Platform {
    fn current_center() -> Option<Retained<UNUserNotificationCenter>> {
        NSBundle::mainBundle().bundleIdentifier()?;
        Some(UNUserNotificationCenter::currentNotificationCenter())
    }

    fn osascript_notify(title: &str, body: &str) {
        let script = format!(
            "display notification \"{}\" with title \"{}\" sound name \"default\"",
            Self::escape(body),
            Self::escape(title)
        );
        if let Ok(mut child) = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
        {
            bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
                .spawn(async move {
                    let _ = child.wait();
                })
                .detach();
        }
    }

    fn escape(value: &str) -> String {
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ")
    }
}

#[cfg(any(
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
    feature = "tray",
    all(feature = "native", feature = "menu-native"),
))]
impl WindowPlatform for Platform {
    #[cfg(feature = "notify")]
    fn request_notification_auth() {
        let Some(center) = Self::current_center() else {
            return;
        };
        let handler = RcBlock::new(|_granted: Bool, _error: *mut NSError| {});
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
    }

    #[cfg(feature = "notify")]
    fn post_notifications(events: &[OsNotify], mut next_id: impl FnMut() -> String) {
        match Self::current_center() {
            Some(center) => {
                for ev in events {
                    let content = UNMutableNotificationContent::new();
                    content.setTitle(&NSString::from_str(&ev.title));
                    if !ev.body.is_empty() {
                        content.setBody(&NSString::from_str(&ev.body));
                    }
                    content.setSound(Some(&UNNotificationSound::defaultSound()));
                    let id = NSString::from_str(&next_id());
                    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                        &id, &content, None,
                    );
                    center.addNotificationRequest_withCompletionHandler(&request, None);
                }
            }
            None => {
                for ev in events {
                    let _ = next_id();
                    Self::osascript_notify(&ev.title, &ev.body);
                }
            }
        }
    }

    #[cfg(feature = "tray")]
    fn tray_available() -> bool {
        MainThreadMarker::new().is_some()
    }

    #[cfg(feature = "tray")]
    fn pump_tray_events() {}

    #[cfg(feature = "tray")]
    fn set_tray_icon(tray: &TrayIcon, icon: Icon, as_template: bool) -> Result<(), String> {
        tray.set_icon_with_as_template(Some(icon), as_template)
            .map_err(|error| error.to_string())
    }

    #[cfg(feature = "relaunch")]
    fn spawn_relaunch(exe: &Path, profile: &str, data_dir: Option<&str>) -> Result<(), String> {
        UnixPlatform::spawn_relaunch(exe, profile, data_dir)
    }

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send {
        UnixPlatform::run_shutdown_signal_loop(sender, wake)
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn needs_native_menu_window() -> bool {
        false
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn native_menu_window_handle(_window_entity: Entity) -> Option<isize> {
        None
    }

    fn detect_system_appearance() -> SystemAppearance {
        SystemAppearance::Unknown
    }

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        _window_entity: Entity,
        config: WindowBackdropConfig,
    ) -> BackdropOutcome {
        if config.style == WindowGlassStyle::None {
            BackdropOutcome::SolidFallback
        } else if cfg!(feature = "macos-glass") {
            BackdropOutcome::Applied
        } else {
            BackdropOutcome::SolidFallback
        }
    }
}
