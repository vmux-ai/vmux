#[cfg(all(target_os = "linux", feature = "native"))]
use std::fs::OpenOptions;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::io::Read;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(all(target_os = "linux", feature = "native"))]
use std::path::{Path, PathBuf};

#[cfg(all(target_os = "linux", feature = "native", feature = "menu-native"))]
use bevy_ecs::entity::Entity;
#[cfg(all(target_os = "linux", feature = "native"))]
use bevy_winit::WINIT_WINDOWS;
#[cfg(all(target_os = "linux", feature = "native"))]
use vmux_path::{EnvText, UserHome};

#[cfg(all(target_os = "linux", any(feature = "native", feature = "notify")))]
use super::PlatformQuery;
#[cfg(all(target_os = "linux", feature = "native"))]
use super::WindowBackdropApply;
#[cfg(all(target_os = "linux", feature = "relaunch"))]
use super::unix::UnixRelaunch;
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use super::unix::UnixShutdownSignal;
#[cfg(all(target_os = "linux", feature = "native", feature = "menu-native"))]
use super::{NativeMenuWindowHandle, NeedsNativeMenuWindow};
#[cfg(all(target_os = "linux", feature = "notify"))]
use super::{NotificationAuthRequested, NotificationBatch, PostedNotifications};
#[cfg(all(target_os = "linux", feature = "relaunch"))]
use super::{RelaunchRequest, SpawnedRelaunch};
#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
use super::{ShutdownSignalFuture, ShutdownSignalRequest};
#[cfg(all(target_os = "linux", feature = "native"))]
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance};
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
impl From<LinuxConfigFile<'_>> for Option<String> {
    fn from(config_file: LinuxConfigFile<'_>) -> Self {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(LINUX_O_NOFOLLOW | LINUX_O_NONBLOCK)
            .open(config_file.0)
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

#[cfg(all(target_os = "linux", feature = "notify"))]
impl From<PlatformQuery> for NotificationAuthRequested {
    fn from(_: PlatformQuery) -> Self {
        Self(())
    }
}

#[cfg(all(target_os = "linux", feature = "notify"))]
impl<F> From<NotificationBatch<'_, F>> for PostedNotifications
where
    F: FnMut() -> String,
{
    fn from(mut batch: NotificationBatch<'_, F>) -> Self {
        for _ in batch.events {
            let _ = (batch.next_id)();
        }
        Self(())
    }
}

#[cfg(all(target_os = "linux", feature = "relaunch"))]
impl TryFrom<RelaunchRequest<'_>> for SpawnedRelaunch {
    type Error = String;

    fn try_from(request: RelaunchRequest<'_>) -> Result<Self, Self::Error> {
        <()>::try_from(UnixRelaunch {
            exe: request.exe,
            profile: request.profile,
            data_dir: request.data_dir,
            dyld_library_path: request.dyld_library_path,
        })?;
        Ok(Self(()))
    }
}

#[cfg(all(target_os = "linux", feature = "shutdown-signal"))]
impl<F> From<ShutdownSignalRequest<F>> for ShutdownSignalFuture
where
    F: FnOnce() + Send + 'static,
{
    fn from(request: ShutdownSignalRequest<F>) -> Self {
        Self::from(UnixShutdownSignal {
            sender: request.sender,
            wake: request.wake,
        })
    }
}

#[cfg(all(target_os = "linux", feature = "native", feature = "menu-native"))]
impl From<PlatformQuery> for NeedsNativeMenuWindow {
    fn from(_: PlatformQuery) -> Self {
        Self(false)
    }
}

#[cfg(all(target_os = "linux", feature = "native", feature = "menu-native"))]
impl From<Entity> for NativeMenuWindowHandle {
    fn from(_window_entity: Entity) -> Self {
        Self(None)
    }
}

#[cfg(all(target_os = "linux", feature = "native"))]
impl From<PlatformQuery> for BackdropEnvConfig {
    fn from(_: PlatformQuery) -> Self {
        let xdg_config_home = EnvText::from("XDG_CONFIG_HOME")
            .0
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);
        let config_dir = xdg_config_home
            .or_else(|| UserHome::current().map(|home| PathBuf::from(home).join(".config")));
        let config_appearance = config_dir.map_or(SystemAppearance::Unknown, |dir| {
            let gtk_path = dir.join("gtk-3.0").join("settings.ini");
            let gtk_appearance = Option::<String>::from(LinuxConfigFile(&gtk_path))
                .map_or(SystemAppearance::Unknown, |contents| {
                    SystemAppearance::from(GtkSettingsIni(&contents))
                });
            if gtk_appearance != SystemAppearance::Unknown {
                return gtk_appearance;
            }
            let kde_path = dir.join("kdeglobals");
            Option::<String>::from(LinuxConfigFile(&kde_path))
                .map_or(SystemAppearance::Unknown, |contents| {
                    SystemAppearance::from(KdeGlobalsIni(&contents))
                })
        });
        Self {
            wayland_display: EnvText::from("WAYLAND_DISPLAY").0,
            display: EnvText::from("DISPLAY").0,
            xdg_session_type: EnvText::from("XDG_SESSION_TYPE").0,
            xdg_current_desktop: EnvText::from("XDG_CURRENT_DESKTOP").0,
            desktop_session: EnvText::from("DESKTOP_SESSION").0,
            hyprland_instance_signature: EnvText::from("HYPRLAND_INSTANCE_SIGNATURE").0,
            swaysock: EnvText::from("SWAYSOCK").0,
            kde_full_session: EnvText::from("KDE_FULL_SESSION").0,
            gtk_theme: EnvText::from("GTK_THEME").0,
            qt_style_override: EnvText::from("QT_STYLE_OVERRIDE").0,
            colorfgbg: EnvText::from("COLORFGBG").0,
            config_appearance,
        }
    }
}

#[cfg(all(target_os = "linux", feature = "native"))]
impl From<&BackdropEnvConfig> for SystemAppearance {
    fn from(env: &BackdropEnvConfig) -> Self {
        let snapshot = LinuxEnvSnapshot::from(env);
        let env_appearance = Self::from(&snapshot);
        if env_appearance != Self::Unknown {
            env_appearance
        } else {
            env.config_appearance
        }
    }
}

#[cfg(all(target_os = "linux", feature = "native"))]
impl From<WindowBackdropApply<'_>> for BackdropOutcome {
    fn from(request: WindowBackdropApply<'_>) -> Self {
        let plan = LinuxBackdropPlan::from(LinuxBackdropInput {
            config: request.config,
            env: LinuxEnvSnapshot::from(request.env),
            config_appearance: request.env.config_appearance,
        });
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(request.window_entity) else {
                return Self::Unsupported;
            };
            window.set_transparent(plan.transparent_surface);
            window.set_blur(plan.blur_region_requested);
            plan.outcome
        })
    }
}
