use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Commands, Component, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
    Resource, With,
};

use super::NetSet;
use super::model::{AdvanceNetClock, LocalNode, NetClockMs, NetworkLinkChanged};

#[derive(Resource, Default)]
struct LinkWatcherInstalled;

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
#[require(LinkWatcherState)]
pub struct LinkWatcherConfig {
    pub debounce_ms: u64,
}

impl Default for LinkWatcherConfig {
    fn default() -> Self {
        Self { debounce_ms: 500 }
    }
}

#[derive(Component, Clone, Debug, Default, Eq, PartialEq)]
pub struct LinkWatcherState {
    pub last_interface: Option<String>,
    pub last_generation_tag: Option<u64>,
    pub last_available: Option<bool>,
    pub pending_since_ms: Option<u64>,
    pub latest_event_ms: Option<u64>,
    pub clock_ms: u64,
    pub coalesced_events: u64,
    pub emitted_changes: u64,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RawLinkEvent {
    pub interface_name: String,
    pub generation_tag: u64,
    pub available: bool,
    pub timestamp_ms: u64,
}

pub struct LinkWatcherPlugin;

impl Plugin for LinkWatcherPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<LinkWatcherInstalled>() {
            return;
        }
        app.init_resource::<LinkWatcherInstalled>()
            .add_message::<RawLinkEvent>()
            .add_message::<AdvanceNetClock>()
            .add_message::<NetworkLinkChanged>()
            .add_systems(Startup, ensure_watcher)
            .add_systems(Update, coalesce_link_events.before(NetSet::Ingest));
    }
}

fn ensure_watcher(states: Query<&LinkWatcherState>, mut commands: Commands) {
    if states.is_empty() {
        commands.spawn((LinkWatcherConfig::default(), LinkWatcherState::default()));
    }
}

fn coalesce_link_events(
    mut raw_events: MessageReader<RawLinkEvent>,
    mut clock_events: MessageReader<AdvanceNetClock>,
    mut local_nodes: Query<&mut NetClockMs, With<LocalNode>>,
    mut watchers: Query<(Option<&LinkWatcherConfig>, &mut LinkWatcherState)>,
    mut link_changed: MessageWriter<NetworkLinkChanged>,
) {
    let incoming: Vec<RawLinkEvent> = raw_events.read().cloned().collect();
    let mut max_clock = 0u64;
    for event in clock_events.read() {
        max_clock = max_clock.max(event.now_ms);
    }
    for event in &incoming {
        max_clock = max_clock.max(event.timestamp_ms);
    }
    for clock in &local_nodes {
        max_clock = max_clock.max(clock.0);
    }
    if max_clock > 0 {
        for mut clock in &mut local_nodes {
            clock.0 = clock.0.max(max_clock);
        }
    }
    let default_debounce = LinkWatcherConfig::default().debounce_ms;
    for (config, mut state) in &mut watchers {
        let debounce_ms = config.map_or(default_debounce, |cfg| cfg.debounce_ms);
        state.clock_ms = state.clock_ms.max(max_clock);
        let now_ms = state.clock_ms;
        for event in &incoming {
            let changed = state.last_interface.as_deref() != Some(event.interface_name.as_str())
                || state.last_generation_tag != Some(event.generation_tag)
                || state.last_available != Some(event.available);
            if state.pending_since_ms.is_some() {
                state.coalesced_events = state.coalesced_events.saturating_add(1);
                state.latest_event_ms = Some(
                    state
                        .latest_event_ms
                        .map_or(event.timestamp_ms, |prev| prev.max(event.timestamp_ms)),
                );
                state.last_interface = Some(event.interface_name.clone());
                state.last_generation_tag = Some(event.generation_tag);
                state.last_available = Some(event.available);
            } else if changed {
                state.pending_since_ms = Some(event.timestamp_ms);
                state.latest_event_ms = Some(event.timestamp_ms);
                state.last_interface = Some(event.interface_name.clone());
                state.last_generation_tag = Some(event.generation_tag);
                state.last_available = Some(event.available);
            }
        }
        if state.pending_since_ms.is_some()
            && state
                .latest_event_ms
                .is_some_and(|latest| now_ms.saturating_sub(latest) >= debounce_ms)
        {
            state.pending_since_ms = None;
            state.emitted_changes = state.emitted_changes.saturating_add(1);
            link_changed.write(NetworkLinkChanged);
        }
    }
}
