pub use vmux_ecs::terminal::{ProcessExited, PtyExited, Terminal, TerminalUiStateUpdates};

#[derive(bevy_ecs::prelude::Component)]
pub struct AgentRunTerminal;

#[derive(bevy_ecs::prelude::Component)]
pub struct RetainOnProcessExit;
