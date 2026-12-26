use bevy::ecs::query::QueryFilter;
use bevy::prelude::{With, Without};

pub use vmux_contract::terminal::{ProcessExited, PtyExited, Terminal, TerminalUiStateUpdates};

#[derive(QueryFilter)]
pub struct LiveTerminal {
    _terminal: With<Terminal>,
    _alive: Without<ProcessExited>,
}

#[derive(bevy::prelude::Component)]
pub struct AgentRunTerminal;

#[derive(bevy::prelude::Component)]
pub struct RetainOnProcessExit;
