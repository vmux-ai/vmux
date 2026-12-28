#[cfg(feature = "notify")]
use std::process::Command;

#[cfg(all(feature = "native", feature = "menu-native"))]
use bevy_ecs::entity::Entity;
#[cfg(feature = "notify")]
use block2::RcBlock;
#[cfg(feature = "notify")]
use objc2::rc::Retained;
#[cfg(feature = "notify")]
use objc2::runtime::Bool;
#[cfg(feature = "notify")]
use objc2_foundation::{NSBundle, NSError, NSString};
#[cfg(feature = "notify")]
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSound, UNUserNotificationCenter,
};

#[cfg(any(feature = "native", feature = "notify"))]
use super::PlatformQuery;
#[cfg(feature = "native")]
use super::WindowBackdropApply;
#[cfg(feature = "relaunch")]
use super::unix::UnixRelaunch;
#[cfg(feature = "shutdown-signal")]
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
use crate::backdrop::{BackdropEnvConfig, BackdropOutcome, SystemAppearance, WindowGlassStyle};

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

#[cfg(feature = "notify")]
struct NotificationCenter(Retained<UNUserNotificationCenter>);

#[cfg(feature = "notify")]
impl NotificationCenter {
    fn current() -> Option<Self> {
        NSBundle::mainBundle().bundleIdentifier()?;
        Some(Self(UNUserNotificationCenter::currentNotificationCenter()))
    }
}

#[cfg(feature = "notify")]
struct OsascriptNotification<'a> {
    title: &'a str,
    body: &'a str,
}

#[cfg(feature = "notify")]
impl OsascriptNotification<'_> {
    fn send(self) {
        let script = format!(
            "display notification \"{}\" with title \"{}\" sound name \"default\"",
            Self::escape(self.body),
            Self::escape(self.title)
        );
        if let Ok(mut child) = Command::new("osascript").arg("-e").arg(script).spawn() {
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

#[cfg(feature = "notify")]
impl From<PlatformQuery> for NotificationAuthRequested {
    fn from(_: PlatformQuery) -> Self {
        let Some(center) = NotificationCenter::current() else {
            return Self(());
        };
        let handler = RcBlock::new(|_granted: Bool, _error: *mut NSError| {});
        center.0.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
        Self(())
    }
}

#[cfg(feature = "notify")]
impl<F> From<NotificationBatch<'_, F>> for PostedNotifications
where
    F: FnMut() -> String,
{
    fn from(mut batch: NotificationBatch<'_, F>) -> Self {
        match NotificationCenter::current() {
            Some(center) => {
                for ev in batch.events {
                    let content = UNMutableNotificationContent::new();
                    content.setTitle(&NSString::from_str(&ev.title));
                    if !ev.body.is_empty() {
                        content.setBody(&NSString::from_str(&ev.body));
                    }
                    content.setSound(Some(&UNNotificationSound::defaultSound()));
                    let id = NSString::from_str(&(batch.next_id)());
                    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                        &id, &content, None,
                    );
                    center
                        .0
                        .addNotificationRequest_withCompletionHandler(&request, None);
                }
            }
            None => {
                for ev in batch.events {
                    let _ = (batch.next_id)();
                    OsascriptNotification {
                        title: &ev.title,
                        body: &ev.body,
                    }
                    .send();
                }
            }
        }
        Self(())
    }
}

#[cfg(feature = "relaunch")]
impl TryFrom<RelaunchRequest<'_>> for SpawnedRelaunch {
    type Error = String;

    fn try_from(request: RelaunchRequest<'_>) -> Result<Self, Self::Error> {
        UnixRelaunch {
            exe: request.exe,
            profile: request.profile,
            data_dir: request.data_dir,
            dyld_library_path: request.dyld_library_path,
        }
        .spawn()?;
        Ok(Self(()))
    }
}

#[cfg(feature = "shutdown-signal")]
impl<F> From<ShutdownSignalRequest<F>> for ShutdownSignalFuture
where
    F: FnOnce() + Send + 'static,
{
    fn from(request: ShutdownSignalRequest<F>) -> Self {
        Self(Box::pin(
            UnixShutdownSignal {
                sender: request.sender,
                wake: request.wake,
            }
            .run(),
        ))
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
        let _ = (window_entity, env);
        if config.style == WindowGlassStyle::None {
            Self::SolidFallback
        } else if cfg!(feature = "macos-glass") {
            Self::Applied
        } else {
            Self::SolidFallback
        }
    }
}
