use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_time::Clock;

use crate::UnixMillis;

#[vmux_ecs::system_set]
pub struct DragDropSet;

pub struct DragDropPlugin;

impl Plugin for DragDropPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<DragSession>>()
            .iter(app.world())
            .next()
            .is_some()
        {
            return;
        }
        app.world_mut()
            .spawn((Name::new("Drag session"), DragSession::default()));
        app.add_message::<StartDrag>()
            .add_message::<UpdateDragTarget>()
            .add_message::<CompleteDrop>()
            .add_message::<CancelDrag>()
            .add_message::<DragStarted>()
            .add_message::<DropCompleted>()
            .add_message::<DragCancelled>()
            .add_systems(
                Update,
                (
                    start.run_if(on_message::<StartDrag>),
                    update_target.run_if(on_message::<UpdateDragTarget>),
                    complete.run_if(on_message::<CompleteDrop>),
                    cancel.run_if(on_message::<CancelDrag>),
                )
                    .chain()
                    .in_set(DragDropSet),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragKind {
    #[default]
    FilePath,
    Task,
    Bookmark,
    Tab,
    Pane,
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragItem {
    pub id: String,
    pub label: String,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragPayload {
    pub kind: DragKind,
    pub custom_kind: Option<String>,
    pub source_id: Option<String>,
    pub items: Vec<DragItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragTarget {
    pub target_id: String,
    pub zone: Option<String>,
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveDrag {
    pub session_id: u64,
    pub source_entity: Option<Entity>,
    pub payload: DragPayload,
    pub target: Option<DragTarget>,
    pub started_at_ms: i64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DragSession {
    pub next_session_id: u64,
    pub active: Option<ActiveDrag>,
}

impl Default for DragSession {
    fn default() -> Self {
        Self {
            next_session_id: 1,
            active: None,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StartDrag {
    pub source_entity: Option<Entity>,
    pub payload: DragPayload,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct UpdateDragTarget {
    pub session_id: u64,
    pub target: Option<DragTarget>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompleteDrop {
    pub session_id: u64,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CancelDrag {
    pub session_id: Option<u64>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DragStarted {
    pub session_id: u64,
    pub source_entity: Option<Entity>,
    pub payload: DragPayload,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DropCompleted {
    pub session_id: u64,
    pub source_entity: Option<Entity>,
    pub payload: DragPayload,
    pub target: DragTarget,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DragCancelled {
    pub session_id: u64,
    pub payload: DragPayload,
}

fn start(
    mut requests: MessageReader<StartDrag>,
    clock: Option<Res<Clock>>,
    mut sessions: Query<&mut DragSession>,
    mut started: MessageWriter<DragStarted>,
    mut cancelled: MessageWriter<DragCancelled>,
) {
    let Some(mut session) = sessions.iter_mut().next() else {
        return;
    };
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| clock.unix_millis());
    for request in requests.read() {
        if request.payload.items.is_empty() {
            continue;
        }
        if let Some(previous) = session.active.take() {
            cancelled.write(DragCancelled {
                session_id: previous.session_id,
                payload: previous.payload,
            });
        }
        let session_id = session.next_session_id;
        session.next_session_id = session.next_session_id.saturating_add(1);
        session.active = Some(ActiveDrag {
            session_id,
            source_entity: request.source_entity,
            payload: request.payload.clone(),
            target: None,
            started_at_ms: now,
        });
        started.write(DragStarted {
            session_id,
            source_entity: request.source_entity,
            payload: request.payload.clone(),
        });
    }
}

fn update_target(
    mut requests: MessageReader<UpdateDragTarget>,
    mut sessions: Query<&mut DragSession>,
) {
    let Some(mut session) = sessions.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        if let Some(active) = session.active.as_mut()
            && active.session_id == request.session_id
        {
            active.target = request.target.clone();
        }
    }
}

fn complete(
    mut requests: MessageReader<CompleteDrop>,
    mut sessions: Query<&mut DragSession>,
    mut completed: MessageWriter<DropCompleted>,
    mut cancelled: MessageWriter<DragCancelled>,
) {
    let Some(mut session) = sessions.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        let matches = session
            .active
            .as_ref()
            .is_some_and(|active| active.session_id == request.session_id);
        if !matches {
            continue;
        }
        let Some(active) = session.active.take() else {
            continue;
        };
        if let Some(target) = active.target
            && target.accepted
        {
            completed.write(DropCompleted {
                session_id: active.session_id,
                source_entity: active.source_entity,
                payload: active.payload,
                target,
            });
        } else {
            cancelled.write(DragCancelled {
                session_id: active.session_id,
                payload: active.payload,
            });
        }
    }
}

fn cancel(
    mut requests: MessageReader<CancelDrag>,
    mut sessions: Query<&mut DragSession>,
    mut cancelled: MessageWriter<DragCancelled>,
) {
    let Some(mut session) = sessions.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        let should_cancel = match (session.active.as_ref(), request.session_id) {
            (Some(_), None) => true,
            (Some(active), Some(expected)) => active.session_id == expected,
            (None, _) => false,
        };
        if !should_cancel {
            continue;
        }
        if let Some(active) = session.active.take() {
            cancelled.write(DragCancelled {
                session_id: active.session_id,
                payload: active.payload,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_time::Instant;

    fn sample_payload() -> DragPayload {
        DragPayload {
            kind: DragKind::Task,
            custom_kind: None,
            source_id: Some("tasks-board".into()),
            items: vec![
                DragItem {
                    id: "TSK-1".into(),
                    label: "Ship drag contract".into(),
                    path: None,
                },
                DragItem {
                    id: "TSK-2".into(),
                    label: "Wire tests".into(),
                    path: None,
                },
            ],
        }
    }

    #[test]
    fn drag_drop_completes_when_target_accepts_and_serializes_payload() {
        let payload = sample_payload();
        let encoded = serde_json::to_string(&payload).unwrap();
        let decoded: DragPayload = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, payload);

        let clock = Clock::fake_at(Instant::now(), 42_000);
        let mut app = App::new();
        app.insert_resource(clock)
            .add_plugins((DragDropPlugin, DragDropPlugin));
        let source = app.world_mut().spawn_empty().id();

        app.world_mut().write_message(StartDrag {
            source_entity: Some(source),
            payload: payload.clone(),
        });
        app.update();

        let active = app
            .world_mut()
            .query::<&DragSession>()
            .single(app.world())
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .clone();
        assert_eq!(active.session_id, 1);
        assert_eq!(active.started_at_ms, 42_000);
        assert_eq!(active.source_entity, Some(source));

        app.world_mut().write_message(UpdateDragTarget {
            session_id: 1,
            target: Some(DragTarget {
                target_id: "column-in-progress".into(),
                zone: Some("end".into()),
                accepted: true,
            }),
        });
        app.world_mut()
            .write_message(CompleteDrop { session_id: 1 });
        app.update();

        assert!(
            app.world_mut()
                .query::<&DragSession>()
                .single(app.world())
                .unwrap()
                .active
                .is_none()
        );
        let dropped: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<DropCompleted>>()
            .drain()
            .collect();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].session_id, 1);
        assert_eq!(dropped[0].payload, payload);
        assert_eq!(dropped[0].target.target_id, "column-in-progress");
    }

    #[test]
    fn unaccepted_drop_or_cancel_emits_drag_cancelled_and_ignores_stale_session() {
        let mut app = App::new();
        app.add_plugins(DragDropPlugin);

        app.world_mut().write_message(StartDrag {
            source_entity: None,
            payload: sample_payload(),
        });
        app.update();

        app.world_mut().write_message(UpdateDragTarget {
            session_id: 99,
            target: Some(DragTarget {
                target_id: "wrong".into(),
                zone: None,
                accepted: true,
            }),
        });
        app.world_mut()
            .write_message(CompleteDrop { session_id: 1 });
        app.update();

        assert!(
            app.world_mut()
                .query::<&DragSession>()
                .single(app.world())
                .unwrap()
                .active
                .is_none()
        );
        let cancelled: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<DragCancelled>>()
            .drain()
            .collect();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].session_id, 1);

        app.world_mut().write_message(StartDrag {
            source_entity: None,
            payload: sample_payload(),
        });
        app.update();
        app.world_mut().write_message(CancelDrag {
            session_id: Some(2),
        });
        app.update();

        assert!(
            app.world_mut()
                .query::<&DragSession>()
                .single(app.world())
                .unwrap()
                .active
                .is_none()
        );
        let cancelled: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<DragCancelled>>()
            .drain()
            .collect();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].session_id, 2);
    }
}
