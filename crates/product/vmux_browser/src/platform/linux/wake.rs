use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_cef::core::prelude::MessageLoopWake;
use vmux_cef::prelude::SchemeResponseHandle;
use vmux_contract::layout::window::FocusedWindow;
use vmux_ecs::time::{Clock, Instant};

use super::super::linux_codec::{
    LinuxCefEnvironment, LinuxPresentationPolicy, LinuxWakeInput, LinuxWakeInterval,
};
use super::LinuxEnvProbe;
use crate::input::{PointerSendSet, RECENT_INTERACTION_WINDOW, RecentBrowserInteraction};

pub(super) struct WakePlatformPlugin;

impl Plugin for WakePlatformPlugin {
    fn build(&self, app: &mut App) {
        let env = LinuxCefEnvironment::from(LinuxEnvProbe);
        let policy = LinuxPresentationPolicy::from(&env);
        app.add_systems(Last, sync_policy.before(PointerSendSet));
        let world = app.world_mut();
        if world
            .query::<&LinuxPresentationState>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Linux presentation"),
                LinuxPresentationState(policy),
                LinuxWakeState::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
struct LinuxPresentationState(LinuxPresentationPolicy);

#[derive(Component, Default, Clone, Copy, Debug)]
struct LinuxWakeState {
    last_interval_ms: u64,
}

fn sync_policy(
    If(presentation): If<Single<(&LinuxPresentationState, &mut LinuxWakeState)>>,
    focused_window: FocusedWindow,
    pending_replies: Query<(), With<SchemeResponseHandle>>,
    clock: Option<Res<Clock>>,
    interactions: Query<&RecentBrowserInteraction>,
    wake_policy: Option<Res<MessageLoopWake>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let (presentation, mut wake_state) = presentation.into_inner();
    let pending = !pending_replies.is_empty();
    let now = clock
        .as_deref()
        .map_or_else(|| Instant::from(&Clock::default()), Instant::from);
    let interacting = interactions.iter().any(|interaction| {
        now.saturating_duration_since(interaction.at) < RECENT_INTERACTION_WINDOW
    });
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
        let _ = MessageLoopWake::from((&*policy, Duration::from(interval)));
        wake_state.last_interval_ms = interval.interval_ms;
    }
    if pending
        && interval.reactive_only
        && let Some(proxy) = proxy
    {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}
