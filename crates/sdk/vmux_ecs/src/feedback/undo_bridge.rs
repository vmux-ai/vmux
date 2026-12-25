use std::any::TypeId;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_time::Clock;

use crate::UnixMillis;
use crate::undo::{UndoRequest, UndoSet, UndoToast};

use super::toast::{
    DismissToast, PushToast, ToastActionTriggered, ToastPlugin, ToastQueue, ToastSet, ToastSeverity,
};

#[vmux_ecs::system_set(typed)]
pub struct UndoToastBridgeSet(TypeId);

#[vmux_ecs::phantom_default]
pub struct UndoToastBridgePlugin<T: Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> Plugin for UndoToastBridgePlugin<T> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<UndoToastBridgeState<T>>() {
            return;
        }
        let bridge_set = UndoToastBridgeSet::of::<T>();
        let undo_set = UndoSet::of::<T>();
        app.add_plugins(ToastPlugin)
            .init_resource::<UndoToastBridgeState<T>>()
            .add_systems(
                Update,
                sync::<T>
                    .in_set(bridge_set)
                    .after(undo_set)
                    .before(ToastSet),
            )
            .add_systems(
                Update,
                dispatch_action::<T>
                    .run_if(on_message::<ToastActionTriggered>)
                    .after(ToastSet),
            );
    }
}

#[derive(Resource)]
struct UndoToastBridgeState<T: Clone + Send + Sync + 'static> {
    last_entry_id: Option<u64>,
    active_token: Option<String>,
    marker: PhantomData<fn() -> T>,
}

impl<T: Clone + Send + Sync + 'static> Default for UndoToastBridgeState<T> {
    fn default() -> Self {
        Self {
            last_entry_id: None,
            active_token: None,
            marker: PhantomData,
        }
    }
}

fn sync<T: Clone + Send + Sync + 'static>(
    undo_toast: Option<Res<UndoToast<T>>>,
    clock: Option<Res<Clock>>,
    queue: Res<ToastQueue>,
    mut state: ResMut<UndoToastBridgeState<T>>,
    mut push: MessageWriter<PushToast>,
    mut dismiss: MessageWriter<DismissToast>,
) {
    let Some(undo_toast) = undo_toast else {
        return;
    };
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| clock.unix_millis());
    match undo_toast.entry.as_ref() {
        Some(entry) => {
            if state.last_entry_id == Some(entry.id) {
                return;
            }
            if let Some(previous_token) = state.active_token.as_deref() {
                for existing in &queue.entries {
                    if existing.undo_token.as_deref() == Some(previous_token) {
                        dismiss.write(DismissToast { id: existing.id });
                    }
                }
            }
            let token = format!("undo:{}:{}", std::any::type_name::<T>(), entry.id);
            let auto_dismiss_ms = undo_toast.expires_at.map(|expires_at| {
                let remaining = expires_at.saturating_sub(now);
                if remaining > 0 { remaining as u64 } else { 1 }
            });
            push.write(PushToast {
                severity: ToastSeverity::Info,
                title: entry.label.clone(),
                detail: None,
                undo_token: Some(token.clone()),
                action_label: Some("Undo".to_string()),
                auto_dismiss_ms,
            });
            state.last_entry_id = Some(entry.id);
            state.active_token = Some(token);
        }
        None => {
            if let Some(previous_token) = state.active_token.take() {
                for existing in &queue.entries {
                    if existing.undo_token.as_deref() == Some(previous_token.as_str()) {
                        dismiss.write(DismissToast { id: existing.id });
                    }
                }
            }
        }
    }
}

fn dispatch_action<T: Clone + Send + Sync + 'static>(
    mut triggered: MessageReader<ToastActionTriggered>,
    mut state: ResMut<UndoToastBridgeState<T>>,
    mut undo: MessageWriter<UndoRequest<T>>,
) {
    for event in triggered.read() {
        let Some(active) = state.active_token.as_deref() else {
            continue;
        };
        if event.undo_token.as_deref() == Some(active) {
            state.active_token = None;
            undo.write(UndoRequest::<T>::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::TriggerToastAction;
    use crate::undo::{DismissUndoToast, RecordUndo, UndoApplied, UndoConfig, UndoPlugin};
    use bevy_ecs::message::Messages;
    use web_time::{Duration, Instant};

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct SampleDeleted(String);

    #[test]
    fn bridges_undo_toast_into_global_queue_and_triggers_undo_on_action() {
        let clock = Clock::fake_at(Instant::now(), 5_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((
                UndoPlugin::<SampleDeleted>::default(),
                UndoToastBridgePlugin::<SampleDeleted>::default(),
                UndoToastBridgePlugin::<SampleDeleted>::default(),
            ))
            .insert_resource(UndoConfig::<SampleDeleted> {
                max_entries: 10,
                toast_ttl: Duration::from_secs(4),
                marker: PhantomData,
            });

        app.world_mut().write_message(RecordUndo {
            label: "Deleted file alpha".into(),
            payload: SampleDeleted("alpha".into()),
        });
        app.update();

        let queue = app.world().resource::<ToastQueue>();
        assert_eq!(queue.entries.len(), 1);
        assert_eq!(queue.entries[0].title, "Deleted file alpha");
        assert_eq!(queue.entries[0].action_label.as_deref(), Some("Undo"));
        let toast_id = queue.entries[0].id;

        app.world_mut()
            .write_message(TriggerToastAction { id: toast_id });
        app.update();
        app.update();

        assert!(app.world().resource::<ToastQueue>().entries.is_empty());
        let undone: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<UndoApplied<SampleDeleted>>>()
            .drain()
            .collect();
        assert_eq!(undone.len(), 1);
        assert_eq!(undone[0].entry.payload, SampleDeleted("alpha".into()));

        app.world_mut().write_message(RecordUndo {
            label: "Deleted file beta".into(),
            payload: SampleDeleted("beta".into()),
        });
        app.update();
        assert_eq!(app.world().resource::<ToastQueue>().entries.len(), 1);

        app.world_mut()
            .write_message(DismissUndoToast::<SampleDeleted>::default());
        app.update();
        assert!(app.world().resource::<ToastQueue>().entries.is_empty());
    }
}
