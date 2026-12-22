use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::core::prelude::MessageLoopWakePolicy;
use bevy_cef::prelude::CefResponseHandle;

use crate::input::RecentBrowserInteraction;
use crate::linux_codec::{
    LinuxCefEnvironment, LinuxPresentationPolicy, LinuxWakeInput, LinuxWakeInterval,
};

use super::LinuxEnvProbe;

pub(super) struct WakePlatformPlugin;

impl Plugin for WakePlatformPlugin {
    fn build(&self, app: &mut App) {
        let env = LinuxCefEnvironment::from(LinuxEnvProbe);
        let policy = LinuxPresentationPolicy::from(&env);
        app.insert_resource(LinuxPresentationState(policy))
            .init_resource::<LinuxWakeState>()
            .add_systems(Last, sync_wake_policy.before(crate::input::PointerSendSet));
    }
}

#[derive(Resource, Clone, Copy, Debug)]
struct LinuxPresentationState(LinuxPresentationPolicy);

#[derive(Resource, Default, Clone, Copy, Debug)]
struct LinuxWakeState {
    last_interval_ms: u64,
}

fn sync_wake_policy(
    presentation: Res<LinuxPresentationState>,
    focused_window: vmux_layout::window::FocusedWindow,
    pending_replies: Query<(), With<CefResponseHandle>>,
    interactions: Query<&RecentBrowserInteraction>,
    mut wake_state: ResMut<LinuxWakeState>,
    wake_policy: Option<Res<MessageLoopWakePolicy>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let pending = !pending_replies.is_empty();
    let interacting = interactions
        .iter()
        .any(|interaction| crate::input::RecentInteraction::is_active(interaction));
    let interval = LinuxWakeInterval::from(LinuxWakeInput {
        display_server: presentation.0.display_server,
        window_focused: focused_window.entity().is_some(),
        interacting,
        pending_scheme_replies: pending,
        refresh_millihertz: None,
    });
    if let Some(policy) = wake_policy
        && wake_state.last_interval_ms != interval.interval_ms
    {
        policy.set_min_wake_interval(Duration::from(interval));
        wake_state.last_interval_ms = interval.interval_ms;
    }
    if pending
        && interval.reactive_only
        && let Some(proxy) = proxy
    {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}
