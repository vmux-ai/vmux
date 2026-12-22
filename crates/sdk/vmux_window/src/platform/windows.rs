#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use std::future::Future;
#[cfg(all(target_os = "windows", feature = "relaunch"))]
use std::path::Path;

#[cfg(all(
    target_os = "windows",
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
#[cfg(all(target_os = "windows", feature = "tray"))]
use tray_icon::{Icon, TrayIcon};
#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use vmux_ecs::channel::MessageSender;
#[cfg(all(target_os = "windows", feature = "notify"))]
use vmux_ecs::notify::OsNotify;

#[cfg(all(
    target_os = "windows",
    feature = "native",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        feature = "menu-native",
    )
))]
use super::{BackdropOutcome, WindowBackdropConfig};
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
use super::{SystemAppearance, WindowPlatform};
#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use crate::shutdown_signal::ShutdownRequested;
#[cfg(all(
    target_os = "windows",
    feature = "native",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        feature = "menu-native",
    )
))]
use backdrop::{ColorRef, DwmBackdropPlan, WindowsBackdropInput};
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
use dwm::PersonalizeRegistry;
#[cfg(all(
    target_os = "windows",
    feature = "native",
    any(
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
        feature = "menu-native",
    )
))]
use dwm::{OsVersionInfoW, Win32Window};

pub(crate) mod backdrop;
#[cfg(target_os = "windows")]
mod dwm;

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
pub(crate) struct Platform;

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
impl WindowPlatform for Platform {
    #[cfg(feature = "notify")]
    fn request_notification_auth() {}

    #[cfg(feature = "notify")]
    fn post_notifications(events: &[OsNotify], mut next_id: impl FnMut() -> String) {
        for _ in events {
            let _ = next_id();
        }
    }

    #[cfg(feature = "tray")]
    fn tray_available() -> bool {
        true
    }

    #[cfg(feature = "tray")]
    fn pump_tray_events() {}

    #[cfg(feature = "tray")]
    fn set_tray_icon(tray: &TrayIcon, icon: Icon, as_template: bool) -> Result<(), String> {
        let _ = as_template;
        tray.set_icon(Some(icon)).map_err(|error| error.to_string())
    }

    #[cfg(feature = "relaunch")]
    fn spawn_relaunch(exe: &Path, profile: &str, data_dir: Option<&str>) -> Result<(), String> {
        let mut command = std::process::Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "try { Wait-Process -Id ([int]$env:VMUX_RELAUNCH_PID) -ErrorAction SilentlyContinue } catch {}; Start-Process -FilePath $env:VMUX_RELAUNCH_EXE",
            ])
            .env("VMUX_RELAUNCH_PID", std::process::id().to_string())
            .env("VMUX_RELAUNCH_EXE", exe)
            .env("VMUX_PROFILE", profile);
        if let Some(data_dir) = data_dir {
            command.env("VMUX_DATA_DIR", data_dir);
        }
        command.spawn().map_err(|error| error.to_string())?;
        Ok(())
    }

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send {
        async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = sender.send(ShutdownRequested);
            wake();
            let _ = tokio::signal::ctrl_c().await;
            std::process::exit(130);
        }
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn needs_native_menu_window() -> bool {
        true
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn native_menu_window_handle(window_entity: Entity) -> Option<isize> {
        Win32Window::from_entity(window_entity).map(|window| window.raw_hwnd())
    }

    fn detect_system_appearance() -> SystemAppearance {
        PersonalizeRegistry::current_user().read_appearance()
    }

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        window_entity: Entity,
        config: WindowBackdropConfig,
    ) -> BackdropOutcome {
        let Some(window) = Win32Window::from_entity(window_entity) else {
            return BackdropOutcome::Unsupported;
        };
        let plan = DwmBackdropPlan::from(WindowsBackdropInput {
            config,
            build: OsVersionInfoW::current_build(),
            system_appearance: Self::detect_system_appearance(),
        });
        window.apply_backdrop(plan, ColorRef::from(config.fallback_background))
    }
}
