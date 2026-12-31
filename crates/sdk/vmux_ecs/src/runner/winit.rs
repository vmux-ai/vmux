use std::sync::Arc;
use std::task::{Wake, Waker};

use crate::JobWake;
use bevy_app::{App, First, Plugin, PreStartup};
use bevy_ecs::prelude::{Commands, Res, Resource};
use bevy_winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};

pub struct WinitWakePlugin;

impl Plugin for WinitWakePlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        app.init_resource::<Installed>()
            .add_systems(PreStartup, bind)
            .add_systems(First, bind);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource, Default)]
struct Installed;

fn bind(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    current: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    if current.is_some() {
        return;
    }
    let Some(proxy) = proxy else {
        return;
    };
    commands.insert_resource(JobWake(Waker::from(WinitWake::from((**proxy).clone()))));
}

#[derive(Default)]
pub struct WinitWake {
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
    wake_on_drop: bool,
}

impl Drop for WinitWake {
    fn drop(&mut self) {
        if self.wake_on_drop
            && let Some(proxy) = &self.proxy
        {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }
}

impl From<Option<&EventLoopProxyWrapper>> for WinitWake {
    fn from(proxy: Option<&EventLoopProxyWrapper>) -> Self {
        Self {
            proxy: proxy.map(|proxy| (**proxy).clone()),
            wake_on_drop: true,
        }
    }
}

impl From<EventLoopProxy<WinitUserEvent>> for WinitWake {
    fn from(proxy: EventLoopProxy<WinitUserEvent>) -> Self {
        Self {
            proxy: Some(proxy),
            wake_on_drop: false,
        }
    }
}

impl From<WinitWake> for Waker {
    fn from(wake: WinitWake) -> Self {
        Self::from(Arc::new(wake))
    }
}

impl Wake for WinitWake {
    fn wake(self: Arc<Self>) {
        if let Some(proxy) = &self.proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if let Some(proxy) = &self.proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_is_idempotent() {
        let mut app = App::new();
        app.add_plugins((WinitWakePlugin, WinitWakePlugin));
        app.update();
        assert!(app.world().contains_resource::<Installed>());
        assert!(app.world().get_resource::<JobWake>().is_none());
    }

    #[test]
    fn default_wake_without_proxy_is_safe() {
        let wake = WinitWake::default();
        let waker = Waker::from(wake);
        waker.wake_by_ref();
        waker.wake();
        let beside = WinitWake::from(None::<&EventLoopProxyWrapper>);
        let beside_waker = Waker::from(beside);
        beside_waker.wake_by_ref();
        beside_waker.wake();
    }
}
