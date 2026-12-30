#[cfg(all(
    target_os = "windows",
    any(feature = "relaunch", feature = "shutdown-signal")
))]
use std::process;
#[cfg(all(target_os = "windows", feature = "relaunch"))]
use std::process::Command;

#[cfg(all(target_os = "windows", feature = "native", feature = "menu-native"))]
use bevy_ecs::entity::Entity;
#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use tokio::signal;

#[cfg(all(target_os = "windows", any(feature = "native", feature = "notify")))]
use super::PlatformQuery;
#[cfg(all(target_os = "windows", feature = "native"))]
use super::WindowBackdropApply;
#[cfg(all(target_os = "windows", feature = "native", feature = "menu-native"))]
use super::{NativeMenuWindowHandle, NeedsNativeMenuWindow};
#[cfg(all(target_os = "windows", feature = "notify"))]
use super::{NotificationAuthRequested, NotificationBatch, PostedNotifications};
#[cfg(all(target_os = "windows", feature = "relaunch"))]
use super::{RelaunchRequest, SpawnedRelaunch};
#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use super::{ShutdownSignalFuture, ShutdownSignalRequest};
#[cfg(all(target_os = "windows", feature = "native"))]
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance};
#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
use crate::shutdown_signal::ShutdownRequested;
#[cfg(all(target_os = "windows", feature = "native"))]
use backdrop::{ColorRef, DwmBackdropPlan, WindowsBackdropInput, WindowsBuild};
#[cfg(all(target_os = "windows", feature = "native"))]
use dwm::{OsVersionInfoW, PersonalizeRegistry, Win32Window};

#[cfg(any(all(target_os = "windows", feature = "native"), test))]
pub(crate) mod backdrop;
#[cfg(all(target_os = "windows", feature = "native"))]
mod dwm;

#[cfg(all(target_os = "windows", feature = "notify"))]
impl From<PlatformQuery> for NotificationAuthRequested {
    fn from(_: PlatformQuery) -> Self {
        Self(())
    }
}

#[cfg(all(target_os = "windows", feature = "notify"))]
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

#[cfg(all(target_os = "windows", feature = "relaunch"))]
impl TryFrom<RelaunchRequest<'_>> for SpawnedRelaunch {
    type Error = String;

    fn try_from(request: RelaunchRequest<'_>) -> Result<Self, Self::Error> {
        let RelaunchRequest {
            exe,
            profile,
            data_dir,
            dyld_library_path,
        } = request;
        let _ = dyld_library_path;
        let mut command = Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "try { Wait-Process -Id ([int]$env:VMUX_RELAUNCH_PID) -ErrorAction SilentlyContinue } catch {}; Start-Process -FilePath $env:VMUX_RELAUNCH_EXE",
            ])
            .env("VMUX_RELAUNCH_PID", process::id().to_string())
            .env("VMUX_RELAUNCH_EXE", exe)
            .env("VMUX_PROFILE", profile);
        if let Some(data_dir) = data_dir {
            command.env("VMUX_DATA_DIR", data_dir);
        }
        command.spawn().map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

#[cfg(all(target_os = "windows", feature = "shutdown-signal"))]
impl<F> From<ShutdownSignalRequest<F>> for ShutdownSignalFuture
where
    F: FnOnce() + Send + 'static,
{
    fn from(request: ShutdownSignalRequest<F>) -> Self {
        Self(Box::pin(async move {
            let _ = signal::ctrl_c().await;
            let _ = request.sender.send(ShutdownRequested);
            (request.wake)();
            let _ = signal::ctrl_c().await;
            process::exit(130);
        }))
    }
}

#[cfg(all(target_os = "windows", feature = "native", feature = "menu-native"))]
impl From<PlatformQuery> for NeedsNativeMenuWindow {
    fn from(_: PlatformQuery) -> Self {
        Self(true)
    }
}

#[cfg(all(target_os = "windows", feature = "native", feature = "menu-native"))]
impl From<Entity> for NativeMenuWindowHandle {
    fn from(window_entity: Entity) -> Self {
        Self(Win32Window::try_from(window_entity).ok().map(isize::from))
    }
}

#[cfg(all(target_os = "windows", feature = "native"))]
impl From<PlatformQuery> for BackdropEnvConfig {
    fn from(_: PlatformQuery) -> Self {
        Self::default()
    }
}

#[cfg(all(target_os = "windows", feature = "native"))]
impl From<&BackdropEnvConfig> for SystemAppearance {
    fn from(_env: &BackdropEnvConfig) -> Self {
        Self::from(PersonalizeRegistry::default())
    }
}

#[cfg(all(target_os = "windows", feature = "native"))]
impl From<WindowBackdropApply<'_>> for BackdropOutcome {
    fn from(request: WindowBackdropApply<'_>) -> Self {
        let Ok(window) = Win32Window::try_from(request.window_entity) else {
            return Self::Unsupported;
        };
        let plan = DwmBackdropPlan::from(WindowsBackdropInput {
            config: request.config,
            build: WindowsBuild::from(OsVersionInfoW::default()),
            system_appearance: SystemAppearance::from(request.env),
        });
        Self::from((
            window,
            plan,
            ColorRef::from(request.config.fallback_background),
        ))
    }
}
