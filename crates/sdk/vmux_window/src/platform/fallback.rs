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
#[cfg(all(unix, any(feature = "relaunch", feature = "shutdown-signal")))]
use super::unix::UnixPlatform;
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
        #[cfg(unix)]
        {
            UnixPlatform::spawn_relaunch(exe, profile, data_dir)
        }
        #[cfg(not(unix))]
        {
            let _ = (exe, profile, data_dir);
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
            UnixPlatform::run_shutdown_signal_loop(sender, wake).await;
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
                let _ = vmux_ecs::channel::MessageSenderOps(&sender).send(ShutdownRequested);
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
}
