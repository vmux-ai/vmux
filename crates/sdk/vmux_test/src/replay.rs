use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Last, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::message::{Message, MessageReader, MessageWriter};
use bevy_ecs::prelude::{Commands, Component, Entity, Query, Resource};
use rkyv::{Archive, Deserialize, Serialize};

mod decode;
mod encode;

pub const REPLAY_SCRIPT_VERSION: u32 = 1;

#[vmux_ecs::phantom_default]
pub struct ReplayTracePlugin<T: Message + Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

#[derive(Resource)]
struct TraceClockRegistered;

#[derive(Resource)]
struct ReplayTraceRegistered<T: Message>(PhantomData<fn() -> T>);

impl<T: Message + Clone + Send + Sync + 'static> Plugin for ReplayTracePlugin<T> {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<TraceClockRegistered>() {
            app.insert_resource(TraceClockRegistered)
                .add_message::<ReplayCompleted>()
                .add_systems(Last, advance_trace_clock);
        }
        if app.world().contains_resource::<ReplayTraceRegistered<T>>() {
            return;
        }
        app.insert_resource(ReplayTraceRegistered::<T>(PhantomData))
            .add_message::<T>()
            .add_systems(PreUpdate, emit_scheduled_steps::<T>)
            .add_systems(PostUpdate, record_trace_steps::<T>);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Archive, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TraceStep<T> {
    pub tick: u64,
    pub payload: T,
}

#[derive(Archive, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ReplayScript<T> {
    pub version: u32,
    pub steps: Vec<TraceStep<T>>,
}

impl<T> Default for ReplayScript<T> {
    fn default() -> Self {
        Self {
            version: REPLAY_SCRIPT_VERSION,
            steps: Vec::new(),
        }
    }
}

impl<T> From<Vec<TraceStep<T>>> for ReplayScript<T> {
    fn from(steps: Vec<TraceStep<T>>) -> Self {
        Self {
            version: REPLAY_SCRIPT_VERSION,
            steps,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> From<&TraceRecorder<T>> for ReplayScript<T> {
    fn from(recorder: &TraceRecorder<T>) -> Self {
        Self {
            version: REPLAY_SCRIPT_VERSION,
            steps: recorder.steps.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplayScriptRon(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceClock {
    pub tick: u64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(TraceClock)]
pub struct TraceRecorder<T: Send + Sync + 'static> {
    pub steps: Vec<TraceStep<T>>,
}

impl<T: Send + Sync + 'static> Default for TraceRecorder<T> {
    fn default() -> Self {
        Self { steps: Vec::new() }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(TraceClock)]
pub struct TracePlayer<T: Send + Sync + 'static> {
    pub script: ReplayScript<T>,
    pub cursor: usize,
    pub completed: bool,
}

impl<T: Send + Sync + 'static> Default for TracePlayer<T> {
    fn default() -> Self {
        Self {
            script: ReplayScript::default(),
            cursor: 0,
            completed: false,
        }
    }
}

impl<T: Send + Sync + 'static> From<ReplayScript<T>> for TracePlayer<T> {
    fn from(script: ReplayScript<T>) -> Self {
        Self {
            script,
            cursor: 0,
            completed: false,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayCompleted {
    pub player: Entity,
    pub replayed_steps: usize,
    pub final_tick: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayScriptError {
    UnsupportedVersion {
        expected: u32,
        actual: u32,
    },
    UnexpectedEof {
        expected: &'static str,
    },
    UnexpectedToken {
        expected: &'static str,
        found: String,
        offset: usize,
    },
    MissingField {
        container: &'static str,
        field: &'static str,
    },
    DuplicateField {
        container: &'static str,
        field: &'static str,
    },
    InvalidInteger {
        field: &'static str,
        raw: String,
    },
    InvalidStringEscape {
        escape: char,
        offset: usize,
    },
    InvalidPayload {
        step_index: usize,
        tick: u64,
        reason: String,
    },
}

impl fmt::Display for ReplayScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion { expected, actual } => write!(
                formatter,
                "unsupported replay script version {actual} (expected {expected})"
            ),
            Self::UnexpectedEof { expected } => {
                write!(
                    formatter,
                    "unexpected end of replay script; expected {expected}"
                )
            }
            Self::UnexpectedToken {
                expected,
                found,
                offset,
            } => write!(
                formatter,
                "unexpected token {found:?} at byte {offset}; expected {expected}"
            ),
            Self::MissingField { container, field } => {
                write!(formatter, "missing field `{field}` in `{container}`")
            }
            Self::DuplicateField { container, field } => {
                write!(formatter, "duplicate field `{field}` in `{container}`")
            }
            Self::InvalidInteger { field, raw } => {
                write!(formatter, "invalid integer {raw:?} for field `{field}`")
            }
            Self::InvalidStringEscape { escape, offset } => {
                write!(
                    formatter,
                    "invalid string escape `\\{escape}` at byte {offset}"
                )
            }
            Self::InvalidPayload {
                step_index,
                tick,
                reason,
            } => write!(
                formatter,
                "invalid payload at step {step_index} (tick {tick}): {reason}"
            ),
        }
    }
}

impl Error for ReplayScriptError {}

fn emit_scheduled_steps<T: Message + Clone + Send + Sync + 'static>(
    mut players: Query<(Entity, &TraceClock, &mut TracePlayer<T>)>,
    mut writer: MessageWriter<T>,
    mut commands: Commands,
) {
    for (entity, clock, mut player) in &mut players {
        if player.completed {
            continue;
        }
        while let Some(step) = player.script.steps.get(player.cursor) {
            if step.tick != clock.tick {
                break;
            }
            writer.write(step.payload.clone());
            player.cursor += 1;
        }
        if player.cursor >= player.script.steps.len() {
            player.completed = true;
            commands.write_message(ReplayCompleted {
                player: entity,
                replayed_steps: player.cursor,
                final_tick: clock.tick,
            });
        }
    }
}

fn record_trace_steps<T: Message + Clone + Send + Sync + 'static>(
    mut reader: MessageReader<T>,
    mut recorders: Query<(&TraceClock, &mut TraceRecorder<T>)>,
) {
    let incoming: Vec<T> = reader.read().cloned().collect();
    if incoming.is_empty() {
        return;
    }
    for (clock, mut recorder) in &mut recorders {
        for payload in &incoming {
            recorder.steps.push(TraceStep {
                tick: clock.tick,
                payload: payload.clone(),
            });
        }
    }
}

fn advance_trace_clock(mut clocks: Query<&mut TraceClock>) {
    for mut clock in &mut clocks {
        clock.tick = clock.tick.saturating_add(1);
    }
}
