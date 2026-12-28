#[cfg(all(not(unix), feature = "shutdown-signal"))]
use std::process;

#[cfg(all(feature = "native", feature = "menu-native"))]
use bevy_ecs::entity::Entity;
#[cfg(all(not(unix), feature = "shutdown-signal"))]
use tokio::signal;

#[cfg(any(feature = "native", feature = "notify"))]
use super::PlatformQuery;
#[cfg(feature = "native")]
use super::WindowBackdropApply;
#[cfg(all(unix, feature = "relaunch"))]
use super::unix::UnixRelaunch;
#[cfg(all(unix, feature = "shutdown-signal"))]
use super::unix::UnixShutdownSignal;
#[cfg(all(feature = "native", feature = "menu-native"))]
use super::{NativeMenuWindowHandle, NeedsNativeMenuWindow};
#[cfg(feature = "notify")]
use super::{NotificationAuthRequested, NotificationBatch, PostedNotifications};
#[cfg(feature = "relaunch")]
use super::{RelaunchRequest, SpawnedRelaunch};
#[cfg(feature = "shutdown-signal")]
use super::{ShutdownSignalFuture, ShutdownSignalRequest};
#[cfg(feature = "native")]
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance};
#[cfg(all(not(unix), feature = "shutdown-signal"))]
use crate::shutdown_signal::ShutdownRequested;

#[cfg(feature = "notify")]
impl From<PlatformQuery> for NotificationAuthRequested {
    fn from(_: PlatformQuery) -> Self {
        Self(())
    }
}

#[cfg(feature = "notify")]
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

#[cfg(feature = "relaunch")]
impl TryFrom<RelaunchRequest<'_>> for SpawnedRelaunch {
    type Error = String;

    fn try_from(request: RelaunchRequest<'_>) -> Result<Self, Self::Error> {
        #[cfg(unix)]
        {
            UnixRelaunch {
                exe: request.exe,
                profile: request.profile,
                data_dir: request.data_dir,
                dyld_library_path: request.dyld_library_path,
            }
            .spawn()?;
            Ok(Self(()))
        }
        #[cfg(not(unix))]
        {
            let RelaunchRequest {
                exe,
                profile,
                data_dir,
                dyld_library_path,
            } = request;
            let _ = (exe, profile, data_dir, dyld_library_path);
            Err("relaunch is unsupported on this platform".to_string())
        }
    }
}

#[cfg(feature = "shutdown-signal")]
impl<F> From<ShutdownSignalRequest<F>> for ShutdownSignalFuture
where
    F: FnOnce() + Send + 'static,
{
    fn from(request: ShutdownSignalRequest<F>) -> Self {
        Self(Box::pin(async move {
            #[cfg(unix)]
            UnixShutdownSignal {
                sender: request.sender,
                wake: request.wake,
            }
            .run()
            .await;
            #[cfg(not(unix))]
            {
                let _ = signal::ctrl_c().await;
                let _ = request.sender.send(ShutdownRequested);
                (request.wake)();
                let _ = signal::ctrl_c().await;
                process::exit(130);
            }
        }))
    }
}

#[cfg(all(feature = "native", feature = "menu-native"))]
impl From<PlatformQuery> for NeedsNativeMenuWindow {
    fn from(_: PlatformQuery) -> Self {
        Self(false)
    }
}

#[cfg(all(feature = "native", feature = "menu-native"))]
impl From<Entity> for NativeMenuWindowHandle {
    fn from(_window_entity: Entity) -> Self {
        Self(None)
    }
}

#[cfg(feature = "native")]
impl From<PlatformQuery> for BackdropEnvConfig {
    fn from(_: PlatformQuery) -> Self {
        Self::default()
    }
}

#[cfg(feature = "native")]
impl From<&BackdropEnvConfig> for SystemAppearance {
    fn from(_env: &BackdropEnvConfig) -> Self {
        Self::Unknown
    }
}

#[cfg(feature = "native")]
impl From<WindowBackdropApply<'_>> for BackdropOutcome {
    fn from(request: WindowBackdropApply<'_>) -> Self {
        let WindowBackdropApply {
            window_entity,
            config,
            env,
        } = request;
        let _ = (window_entity, config, env);
        Self::SolidFallback
    }
}
