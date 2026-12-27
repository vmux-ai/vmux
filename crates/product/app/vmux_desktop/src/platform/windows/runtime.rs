use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};

use crate::platform::{DesktopEnvConfig, WindowFocused};

pub(crate) struct WindowsRuntimePlugin;

impl Plugin for WindowsRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AppExit>()
            .add_systems(Startup, activate_primary_window)
            .add_systems(Last, wake_on_exit.run_if(on_message::<AppExit>));
    }
}

fn activate_primary_window(
    env: Option<Res<DesktopEnvConfig>>,
    primary: Query<(Entity, &Window), With<PrimaryWindow>>,
) {
    if env.as_deref().map_or_else(
        || DesktopEnvConfig::from(()).background,
        |env| env.background,
    ) {
        return;
    }
    let Ok((window_entity, window)) = primary.single() else {
        return;
    };
    if window.visible {
        let _ = WindowFocused::from(window_entity).0;
    }
}

fn wake_on_exit(proxy: Option<Res<EventLoopProxyWrapper>>) {
    if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}
