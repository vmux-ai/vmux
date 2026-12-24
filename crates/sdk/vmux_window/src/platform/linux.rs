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
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance, WindowBackdropConfig};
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
struct LinuxConfigFile<'a>(&'a Path);

#[cfg(all(target_os = "linux", feature = "native"))]
impl LinuxConfigFile<'_> {
    fn read_bounded(self) -> Option<String> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(LINUX_O_NOFOLLOW | LINUX_O_NONBLOCK)
            .open(self.0)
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
}

#[cfg(all(target_os = "linux", feature = "native"))]
impl<'a> From<&'a BackdropEnvConfig> for LinuxEnvSnapshot<'a> {
    fn from(env: &'a BackdropEnvConfig) -> Self {
        Self {
            wayland_display: env.wayland_display.as_deref(),
            display: env.display.as_deref(),
            xdg_session_type: env.xdg_session_type.as_deref(),
            xdg_current_desktop: env.xdg_current_desktop.as_deref(),
            desktop_session: env.desktop_session.as_deref(),
            hyprland_instance_signature: env.hyprland_instance_signature.as_deref(),
            swaysock: env.swaysock.as_deref(),
            kde_full_session: env.kde_full_session.as_deref(),
            gtk_theme: env.gtk_theme.as_deref(),
            qt_style_override: env.qt_style_override.as_deref(),
            colorfgbg: env.colorfgbg.as_deref(),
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
    fn spawn_relaunch(
        exe: &Path,
        profile: &str,
        data_dir: Option<&str>,
        dyld_library_path: Option<&str>,
    ) -> Result<(), String> {
        UnixRelaunch {
            exe,
            profile,
            data_dir,
            dyld_library_path,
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
    fn read_backdrop_env() -> BackdropEnvConfig {
        let mut config = BackdropEnvConfig::default();
        let mut xdg_config_home = None;
        for (key, value) in env::vars() {
            match key.as_str() {
                "XDG_CONFIG_HOME" if !value.trim().is_empty() => {
                    xdg_config_home = Some(PathBuf::from(value));
                }
                "WAYLAND_DISPLAY" => config.wayland_display = Some(value),
                "DISPLAY" => config.display = Some(value),
                "XDG_SESSION_TYPE" => config.xdg_session_type = Some(value),
                "XDG_CURRENT_DESKTOP" => config.xdg_current_desktop = Some(value),
                "DESKTOP_SESSION" => config.desktop_session = Some(value),
                "HYPRLAND_INSTANCE_SIGNATURE" => {
                    config.hyprland_instance_signature = Some(value);
                }
                "SWAYSOCK" => config.swaysock = Some(value),
                "KDE_FULL_SESSION" => config.kde_full_session = Some(value),
                "GTK_THEME" => config.gtk_theme = Some(value),
                "QT_STYLE_OVERRIDE" => config.qt_style_override = Some(value),
                "COLORFGBG" => config.colorfgbg = Some(value),
                _ => {}
            }
        }
        let config_dir = xdg_config_home.or_else(|| {
            vmux_path::UserHome::current().map(|home| PathBuf::from(home).join(".config"))
        });
        config.config_appearance = config_dir.map_or(SystemAppearance::Unknown, |dir| {
            let gtk_path = dir.join("gtk-3.0").join("settings.ini");
            let gtk_appearance = LinuxConfigFile(&gtk_path)
                .read_bounded()
                .map_or(SystemAppearance::Unknown, |contents| {
                    SystemAppearance::from(GtkSettingsIni(&contents))
                });
            if gtk_appearance != SystemAppearance::Unknown {
                return gtk_appearance;
            }
            let kde_path = dir.join("kdeglobals");
            LinuxConfigFile(&kde_path)
                .read_bounded()
                .map_or(SystemAppearance::Unknown, |contents| {
                    SystemAppearance::from(KdeGlobalsIni(&contents))
                })
        });
        config
    }

    #[cfg(feature = "native")]
    fn detect_system_appearance(env: &BackdropEnvConfig) -> SystemAppearance {
        let snapshot = LinuxEnvSnapshot::from(env);
        let env_appearance = SystemAppearance::from(&snapshot);
        if env_appearance != SystemAppearance::Unknown {
            env_appearance
        } else {
            env.config_appearance
        }
    }

    #[cfg(feature = "native")]
    fn apply_window_backdrop(
        window_entity: Entity,
        config: WindowBackdropConfig,
        env: &BackdropEnvConfig,
    ) -> BackdropOutcome {
        let plan = LinuxBackdropPlan::from(LinuxBackdropInput {
            config,
            env: LinuxEnvSnapshot::from(env),
            config_appearance: env.config_appearance,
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
