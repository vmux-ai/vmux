use bevy_ecs::prelude::{With, Without};
use bevy_ecs::query::QueryFilter;

pub use vmux_contract::terminal::{ProcessExited, PtyExited, Terminal, TerminalUiStateUpdates};

#[derive(QueryFilter)]
pub struct LiveTerminal {
    _terminal: With<Terminal>,
    _alive: Without<ProcessExited>,
}

#[derive(bevy_ecs::prelude::Component)]
pub struct AgentRunTerminal;

#[derive(bevy_ecs::prelude::Component)]
pub struct RetainOnProcessExit;
