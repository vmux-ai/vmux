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

use super::WindowPlatform;
#[cfg(feature = "shutdown-signal")]
use crate::shutdown_signal::ShutdownRequested;

pub(crate) struct Platform;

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
            let _ = vmux_ecs::channel::MessageSenderOps(&sender).send(ShutdownRequested);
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
        bevy_winit::WINIT_WINDOWS.with_borrow(|windows| {
            let window = windows.get_window(window_entity)?;
            let handle = raw_window_handle::HasWindowHandle::window_handle(&**window).ok()?;
            match handle.as_raw() {
                raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                _ => None,
            }
        })
    }
}
