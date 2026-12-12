use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

#[crate::plugin(resources(DialogStack), configure)]
pub struct DialogStackPlugin;

impl DialogStackPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<DialogOpenRequest>()
            .add_message::<DialogCloseRequest>()
            .add_message::<DialogEscapeRequest>()
            .add_message::<DialogDismissAllRequest>()
            .configure_sets(Update, DialogStackSet::Apply)
            .add_systems(
                Update,
                (open, close, escape, dismiss_all)
                    .chain()
                    .in_set(DialogStackSet::Apply),
            );
    }
}

#[crate::system_set]
pub enum DialogStackSet {
    Apply,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogStack {
    pub order: Vec<String>,
    pub scroll_locked: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DialogLayer {
    pub id: String,
    pub modal: bool,
    pub dismissible: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogLayerOpen;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DialogOpenRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DialogCloseRequest {
    pub id: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogEscapeRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogDismissAllRequest;

fn open(
    mut requests: MessageReader<DialogOpenRequest>,
    layers: Query<(Entity, &DialogLayer, Has<DialogLayerOpen>)>,
    mut stack: ResMut<DialogStack>,
    mut commands: Commands,
) {
    let mut changed = false;
    for request in requests.read() {
        let Some((entity, _, is_open)) = layers.iter().find(|(_, layer, _)| layer.id == request.id)
        else {
            continue;
        };
        if !is_open {
            commands.entity(entity).try_insert(DialogLayerOpen);
        }
        stack.order.retain(|id| id != &request.id);
        stack.order.push(request.id.clone());
        changed = true;
    }
    if changed {
        stack.scroll_locked = stack.order.iter().any(|id| {
            layers
                .iter()
                .any(|(_, layer, _)| &layer.id == id && layer.modal)
        });
    }
}

fn close(
    mut requests: MessageReader<DialogCloseRequest>,
    layers: Query<(Entity, &DialogLayer, Has<DialogLayerOpen>)>,
    mut stack: ResMut<DialogStack>,
    mut commands: Commands,
) {
    let mut changed = false;
    for request in requests.read() {
        stack.order.retain(|id| id != &request.id);
        for (entity, layer, is_open) in &layers {
            if layer.id == request.id && is_open {
                commands.entity(entity).try_remove::<DialogLayerOpen>();
            }
        }
        changed = true;
    }
    if changed {
        stack.scroll_locked = stack.order.iter().any(|id| {
            layers
                .iter()
                .any(|(_, layer, _)| &layer.id == id && layer.modal)
        });
    }
}

fn escape(
    mut requests: MessageReader<DialogEscapeRequest>,
    layers: Query<(Entity, &DialogLayer, Has<DialogLayerOpen>)>,
    mut stack: ResMut<DialogStack>,
    mut commands: Commands,
) {
    let before_len = stack.order.len();
    stack
        .order
        .retain(|id| layers.iter().any(|(_, layer, _)| &layer.id == id));
    let mut changed = stack.order.len() != before_len;
    for _ in requests.read() {
        let Some(top_id) = stack.order.last().cloned() else {
            break;
        };
        let dismissible = layers
            .iter()
            .find(|(_, layer, _)| layer.id == top_id)
            .is_some_and(|(_, layer, _)| layer.dismissible);
        if !dismissible {
            continue;
        }
        stack.order.pop();
        for (entity, layer, is_open) in &layers {
            if layer.id == top_id && is_open {
                commands.entity(entity).try_remove::<DialogLayerOpen>();
            }
        }
        changed = true;
    }
    if changed {
        stack.scroll_locked = stack.order.iter().any(|id| {
            layers
                .iter()
                .any(|(_, layer, _)| &layer.id == id && layer.modal)
        });
    }
}

fn dismiss_all(
    mut requests: MessageReader<DialogDismissAllRequest>,
    open_layers: Query<Entity, (With<DialogLayer>, With<DialogLayerOpen>)>,
    mut stack: ResMut<DialogStack>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    stack.order.clear();
    stack.scroll_locked = false;
    for entity in &open_layers {
        commands.entity(entity).try_remove::<DialogLayerOpen>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_stack_closes_only_topmost_dismissible_layer_and_tracks_scroll_lock() {
        let mut app = App::new();
        app.add_plugins(DialogStackPlugin);

        let outer = app
            .world_mut()
            .spawn(DialogLayer {
                id: "settings".into(),
                modal: true,
                dismissible: true,
            })
            .id();
        let inner = app
            .world_mut()
            .spawn(DialogLayer {
                id: "confirm".into(),
                modal: true,
                dismissible: true,
            })
            .id();

        app.world_mut().write_message(DialogOpenRequest {
            id: "settings".into(),
        });
        app.world_mut().write_message(DialogOpenRequest {
            id: "confirm".into(),
        });
        app.update();
        assert!(app.world().get::<DialogLayerOpen>(outer).is_some());
        assert!(app.world().get::<DialogLayerOpen>(inner).is_some());
        assert!(app.world().resource::<DialogStack>().scroll_locked);

        app.world_mut().write_message(DialogEscapeRequest);
        app.update();
        assert!(app.world().get::<DialogLayerOpen>(inner).is_none());
        assert!(app.world().get::<DialogLayerOpen>(outer).is_some());
        assert!(app.world().resource::<DialogStack>().scroll_locked);

        app.world_mut().write_message(DialogEscapeRequest);
        app.update();
        assert!(app.world().get::<DialogLayerOpen>(outer).is_none());
        assert!(!app.world().resource::<DialogStack>().scroll_locked);
    }
}
