use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity::Entities;
use bevy_ecs::prelude::{
    Commands, Component, Entity, Event, IntoScheduleConfigs, Message, MessageReader, MessageWriter,
    Query, With,
};
use bevy_ecs::schedule::ApplyDeferred;

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowFileDropPlugin;

impl Plugin for WindowFileDropPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<FileDragHovered>()
            .add_message::<FileDragDropped>()
            .add_message::<FileDragCancelled>()
            .add_message::<StartFileDragOutRequest>()
            .add_message::<FileDragOutDispatched>()
            .add_message::<FileDragOutCompleted>()
            .configure_sets(
                Update,
                (
                    WindowFileDropSet::Hover,
                    WindowFileDropSet::Resolve,
                    WindowFileDropSet::DragOut,
                    WindowFileDropSet::Complete,
                )
                    .chain(),
            )
            .add_systems(Update, apply_hover.in_set(WindowFileDropSet::Hover))
            .add_systems(
                Update,
                (apply_drop, apply_cancel).in_set(WindowFileDropSet::Resolve),
            )
            .add_systems(
                Update,
                (start_drag_out, ApplyDeferred)
                    .chain()
                    .in_set(WindowFileDropSet::DragOut),
            )
            .add_systems(Update, finish_drag_out.in_set(WindowFileDropSet::Complete));
    }
}

#[vmux_ecs::system_set]
pub enum WindowFileDropSet {
    Hover,
    Resolve,
    DragOut,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FileDropPosition {
    pub x: f32,
    pub y: f32,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct WindowFileHoverState {
    pub paths: Vec<PathBuf>,
    pub position: FileDropPosition,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingFileDragOut {
    pub paths: Vec<PathBuf>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct FileDragHovered {
    pub window: Entity,
    pub paths: Vec<PathBuf>,
    pub position: FileDropPosition,
}

#[derive(Message, Event, Clone, Debug, PartialEq)]
pub struct FileDragDropped {
    pub window: Entity,
    pub paths: Vec<PathBuf>,
    pub position: FileDropPosition,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileDragCancelled {
    pub window: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StartFileDragOutRequest {
    pub window: Entity,
    pub paths: Vec<PathBuf>,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct FileDragOutDispatched {
    pub window: Entity,
    pub paths: Vec<PathBuf>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileDragOutCompleted {
    pub window: Entity,
    pub accepted: bool,
    pub error: Option<String>,
}

fn apply_hover(
    mut events: MessageReader<FileDragHovered>,
    entities: &Entities,
    mut commands: Commands,
) {
    for event in events.read() {
        if !entities.contains(event.window) {
            continue;
        }
        commands
            .entity(event.window)
            .try_insert(WindowFileHoverState {
                paths: event.paths.clone(),
                position: event.position,
            });
    }
}

fn apply_drop(
    mut events: MessageReader<FileDragDropped>,
    entities: &Entities,
    mut commands: Commands,
) {
    for event in events.read() {
        if !entities.contains(event.window) {
            continue;
        }
        commands
            .entity(event.window)
            .try_remove::<WindowFileHoverState>();
        commands.trigger(event.clone());
    }
}

fn apply_cancel(
    mut events: MessageReader<FileDragCancelled>,
    entities: &Entities,
    mut commands: Commands,
) {
    for event in events.read() {
        if !entities.contains(event.window) {
            continue;
        }
        commands
            .entity(event.window)
            .try_remove::<WindowFileHoverState>();
    }
}

fn start_drag_out(
    mut requests: MessageReader<StartFileDragOutRequest>,
    entities: &Entities,
    pending: Query<(), With<PendingFileDragOut>>,
    mut dispatched: MessageWriter<FileDragOutDispatched>,
    mut completed: MessageWriter<FileDragOutCompleted>,
    mut commands: Commands,
) {
    let mut started = HashSet::new();
    for request in requests.read() {
        if request.paths.is_empty() {
            completed.write(FileDragOutCompleted {
                window: request.window,
                accepted: false,
                error: Some("drag-out requires at least one file path".to_string()),
            });
            continue;
        }
        if request.paths.iter().any(|path| path.as_os_str().is_empty()) {
            completed.write(FileDragOutCompleted {
                window: request.window,
                accepted: false,
                error: Some("drag-out path must not be empty".to_string()),
            });
            continue;
        }
        if !entities.contains(request.window) {
            completed.write(FileDragOutCompleted {
                window: request.window,
                accepted: false,
                error: Some("drag-out target window does not exist".to_string()),
            });
            continue;
        }
        if pending.contains(request.window) || !started.insert(request.window) {
            completed.write(FileDragOutCompleted {
                window: request.window,
                accepted: false,
                error: Some("file drag-out already in progress for window".to_string()),
            });
            continue;
        }
        commands
            .entity(request.window)
            .try_insert(PendingFileDragOut {
                paths: request.paths.clone(),
            });
        let event = FileDragOutDispatched {
            window: request.window,
            paths: request.paths.clone(),
        };
        dispatched.write(event.clone());
        commands.trigger(event);
    }
}

fn finish_drag_out(
    mut events: MessageReader<FileDragOutCompleted>,
    entities: &Entities,
    mut commands: Commands,
) {
    for event in events.read() {
        if !entities.contains(event.window) {
            continue;
        }
        commands
            .entity(event.window)
            .try_remove::<PendingFileDragOut>();
    }
}
