#[cfg(feature = "shutdown-signal")]
use std::future::Future;
#[cfg(feature = "relaunch")]
use std::path::Path;

#[cfg(feature = "native")]
use bevy_ecs::entity::Entity;
#[cfg(feature = "tray")]
use tray_icon::{Icon, TrayIcon};
#[cfg(feature = "shutdown-signal")]
use vmux_ecs::channel::MessageSender;
#[cfg(feature = "notify")]
use vmux_ecs::notify::OsNotify;

use super::WindowPlatform;
#[cfg(all(unix, feature = "relaunch"))]
use super::unix::UnixRelaunch;
#[cfg(all(unix, feature = "shutdown-signal"))]
use super::unix::UnixShutdownSignal;
#[cfg(feature = "native")]
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance, WindowBackdropConfig};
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
    fn spawn_relaunch(
        exe: &Path,
        profile: &str,
        data_dir: Option<&str>,
        dyld_library_path: Option<&str>,
    ) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixRelaunch {
                exe,
                profile,
                data_dir,
                dyld_library_path,
            }
            .spawn()
        }
        #[cfg(not(unix))]
        {
            let _ = (exe, profile, data_dir, dyld_library_path);
            Err("relaunch is unsupported on this platform".to_string())
        }
    }

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send {
        async move {
            #[cfg(unix)]
            UnixShutdownSignal { sender, wake }.run().await;
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
                let _ = sender.send(ShutdownRequested);
                wake();
                let _ = tokio::signal::ctrl_c().await;
                std::process::exit(130);
            }
        }
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn needs_native_menu_window() -> bool {
        false
    }

    #[cfg(all(feature = "native", feature = "menu-native"))]
    fn native_menu_window_handle(_window_entity: Entity) -> Option<isize> {
        None
    }

    #[cfg(feature = "native")]
    fn read_backdrop_env() -> BackdropEnvConfig {
        BackdropEnvConfig::default()
    }

    #[cfg(feature = "native")]
    fn detect_system_appearance(_env: &BackdropEnvConfig) -> SystemAppearance {
        SystemAppearance::Unknown
    }

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        _window_entity: Entity,
        _config: WindowBackdropConfig,
        _env: &BackdropEnvConfig,
    ) -> BackdropOutcome {
        BackdropOutcome::SolidFallback
    }
}
