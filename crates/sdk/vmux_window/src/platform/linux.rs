#[cfg(all(target_os = "linux", feature = "native"))]
use std::env;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::fs::OpenOptions;
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use std::future::Future;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::io::Read;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(all(target_os = "linux", any(feature = "native", feature = "relaunch")))]
use std::path::Path;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::path::PathBuf;

#[cfg(all(target_os = "linux", feature = "native"))]
use bevy_ecs::entity::Entity;
#[cfg(all(target_os = "linux", feature = "native"))]
use bevy_winit::WINIT_WINDOWS;
#[cfg(all(target_os = "linux", feature = "tray"))]
use tray_icon::{Icon, TrayIcon};
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use vmux_ecs::channel::MessageSender;
#[cfg(all(target_os = "linux", feature = "notify"))]
use vmux_ecs::notify::OsNotify;

#[cfg(all(
    target_os = "linux",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
    )
))]
use super::WindowPlatform;
#[cfg(all(target_os = "linux", feature = "relaunch"))]
use super::unix::UnixRelaunch;
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use super::unix::UnixShutdownSignal;
#[cfg(all(target_os = "linux", feature = "native"))]
use crate::backdrop::{BackdropOutcome, SystemAppearance, WindowBackdropConfig};
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use crate::shutdown_signal::ShutdownRequested;
#[cfg(all(target_os = "linux", feature = "native"))]
use appearance::{GtkSettingsIni, KdeGlobalsIni};
#[cfg(all(target_os = "linux", feature = "native"))]
use backdrop::{LinuxBackdropInput, LinuxBackdropPlan, LinuxEnvSnapshot};

#[cfg(any(all(target_os = "linux", feature = "native"), test))]
pub(crate) mod appearance;
#[cfg(any(all(target_os = "linux", feature = "native"), test))]
pub(crate) mod backdrop;

#[cfg(all(target_os = "linux", feature = "native"))]
const CONFIG_READ_LIMIT: u64 = 64 * 1024;
#[cfg(all(target_os = "linux", feature = "native"))]
const LINUX_O_NONBLOCK: i32 = 0o000_4000;
#[cfg(all(
    target_os = "linux",
    feature = "native",
    any(target_arch = "aarch64", target_arch = "arm")
))]
const LINUX_O_NOFOLLOW: i32 = 0o010_0000;
#[cfg(all(
    target_os = "linux",
    feature = "native",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const LINUX_O_NOFOLLOW: i32 = 0o040_0000;

#[cfg(all(target_os = "linux", feature = "native"))]
struct LinuxProcessEnv {
    wayland_display: Option<String>,
    display: Option<String>,
    xdg_session_type: Option<String>,
    xdg_current_desktop: Option<String>,
    desktop_session: Option<String>,
    hyprland_instance_signature: Option<String>,
    swaysock: Option<String>,
    kde_full_session: Option<String>,
    gtk_theme: Option<String>,
    qt_style_override: Option<String>,
    colorfgbg: Option<String>,
    config_appearance: SystemAppearance,
}

#[cfg(all(target_os = "linux", feature = "native"))]
impl LinuxProcessEnv {
    fn read_bounded_config(path: &Path) -> Option<String> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(LINUX_O_NOFOLLOW | LINUX_O_NONBLOCK)
            .open(path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        let mut contents = String::new();
        file.take(CONFIG_READ_LIMIT)
            .read_to_string(&mut contents)
            .ok()?;
        Some(contents)
    }

    fn read() -> Self {
        let config_dir = env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var("HOME")
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .map(|home| PathBuf::from(home).join(".config"))
            });
        let config_appearance = config_dir.map_or(SystemAppearance::Unknown, |dir| {
            let gtk_path = dir.join("gtk-3.0").join("settings.ini");
            let gtk_appearance = Self::read_bounded_config(&gtk_path)
                .map_or(SystemAppearance::Unknown, |contents| {
                    SystemAppearance::from(GtkSettingsIni(&contents))
                });
            if gtk_appearance != SystemAppearance::Unknown {
                return gtk_appearance;
            }
            let kde_path = dir.join("kdeglobals");
            Self::read_bounded_config(&kde_path).map_or(SystemAppearance::Unknown, |contents| {
                SystemAppearance::from(KdeGlobalsIni(&contents))
            })
        });
        Self {
            wayland_display: env::var("WAYLAND_DISPLAY").ok(),
            display: env::var("DISPLAY").ok(),
            xdg_session_type: env::var("XDG_SESSION_TYPE").ok(),
            xdg_current_desktop: env::var("XDG_CURRENT_DESKTOP").ok(),
            desktop_session: env::var("DESKTOP_SESSION").ok(),
            hyprland_instance_signature: env::var("HYPRLAND_INSTANCE_SIGNATURE").ok(),
            swaysock: env::var("SWAYSOCK").ok(),
            kde_full_session: env::var("KDE_FULL_SESSION").ok(),
            gtk_theme: env::var("GTK_THEME").ok(),
            qt_style_override: env::var("QT_STYLE_OVERRIDE").ok(),
            colorfgbg: env::var("COLORFGBG").ok(),
            config_appearance,
        }
    }

    fn snapshot(&self) -> LinuxEnvSnapshot<'_> {
        LinuxEnvSnapshot {
            wayland_display: self.wayland_display.as_deref(),
            display: self.display.as_deref(),
            xdg_session_type: self.xdg_session_type.as_deref(),
            xdg_current_desktop: self.xdg_current_desktop.as_deref(),
            desktop_session: self.desktop_session.as_deref(),
            hyprland_instance_signature: self.hyprland_instance_signature.as_deref(),
            swaysock: self.swaysock.as_deref(),
            kde_full_session: self.kde_full_session.as_deref(),
            gtk_theme: self.gtk_theme.as_deref(),
            qt_style_override: self.qt_style_override.as_deref(),
            colorfgbg: self.colorfgbg.as_deref(),
            advertised_ext_background_effect: false,
            advertised_kde_blur: false,
        }
    }
}

#[cfg(all(
    target_os = "linux",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
    )
))]
pub(crate) struct Platform;

#[cfg(all(
    target_os = "linux",
    any(
        feature = "native",
        feature = "notify",
        feature = "relaunch",
        feature = "shutdown-signal",
        feature = "tray",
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
        if gtk::is_initialized() {
            true
        } else {
            gtk::gdk::set_allowed_backends("x11");
            gtk::init().is_ok()
        }
    }

    #[cfg(feature = "tray")]
    fn pump_tray_events() {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }

    #[cfg(feature = "tray")]
    fn set_tray_icon(tray: &TrayIcon, icon: Icon, as_template: bool) -> Result<(), String> {
        let _ = as_template;
        tray.set_icon(Some(icon)).map_err(|error| error.to_string())
    }

    #[cfg(feature = "relaunch")]
    fn spawn_relaunch(exe: &Path, profile: &str, data_dir: Option<&str>) -> Result<(), String> {
        UnixRelaunch {
            exe,
            profile,
            data_dir,
        }
        .spawn()
    }

    #[cfg(feature = "shutdown-signal")]
    fn run_shutdown_signal_loop(
        sender: MessageSender<ShutdownRequested>,
        wake: impl FnOnce() + Send,
    ) -> impl Future<Output = ()> + Send {
        UnixShutdownSignal { sender, wake }.run()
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
    fn detect_system_appearance() -> SystemAppearance {
        let process_env = LinuxProcessEnv::read();
        let snapshot = process_env.snapshot();
        let env_appearance = SystemAppearance::from(&snapshot);
        if env_appearance != SystemAppearance::Unknown {
            env_appearance
        } else {
            process_env.config_appearance
        }
    }

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        window_entity: Entity,
        config: WindowBackdropConfig,
    ) -> BackdropOutcome {
        let process_env = LinuxProcessEnv::read();
        let plan = LinuxBackdropPlan::from(LinuxBackdropInput {
            config,
            env: process_env.snapshot(),
            config_appearance: process_env.config_appearance,
        });
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(window_entity) else {
                return BackdropOutcome::Unsupported;
            };
            window.set_transparent(plan.transparent_surface);
            window.set_blur(plan.blur_region_requested);
            plan.outcome
        })
    }
}
