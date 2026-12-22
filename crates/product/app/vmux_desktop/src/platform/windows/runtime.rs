use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};

use super::Host;
use crate::platform::DesktopPlatform;

pub(crate) struct WindowsRuntimePlugin;

impl Plugin for WindowsRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AppExit>()
            .add_systems(Startup, activate_primary_window)
            .add_systems(Last, wake_on_exit.run_if(on_message::<AppExit>));
    }
}

fn activate_primary_window(primary: Query<(Entity, &Window), With<PrimaryWindow>>) {
    if Host::background_enabled() {
        return;
    }
    let Ok((window_entity, window)) = primary.single() else {
        return;
    };
    if window.visible {
        let _ = Host::focus_window(window_entity);
    }
}

fn wake_on_exit(proxy: Option<Res<EventLoopProxyWrapper>>) {
    if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}
