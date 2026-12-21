use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;

use vmux_ecs::Order;

pub struct DialogStackPlugin;

impl Plugin for DialogStackPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DialogOpenRequest>()
            .add_message::<DialogCloseRequest>()
            .add_message::<DialogEscapeRequest>()
            .add_message::<DialogDismissAllRequest>()
            .configure_sets(Update, DialogStackSet::Apply)
            .add_systems(
                Update,
                (
                    open,
                    ApplyDeferred,
                    close,
                    ApplyDeferred,
                    escape,
                    ApplyDeferred,
                    dismiss_all,
                )
                    .chain()
                    .in_set(DialogStackSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum DialogStackSet {
    Apply,
}

#[derive(SystemParam)]
pub struct DialogStack<'w, 's> {
    open_layers: Query<
        'w,
        's,
        (Entity, &'static DialogLayer, Option<&'static Order>),
        With<DialogLayerOpen>,
    >,
}

impl DialogStack<'_, '_> {
    pub fn order(&self) -> Vec<String> {
        let mut entries: Vec<(u32, Entity, &str)> = self
            .open_layers
            .iter()
            .map(|(entity, layer, order)| {
                (order.map_or(0, |order| order.0), entity, layer.id.as_str())
            })
            .collect();
        entries.sort_by_key(|(order, entity, _)| (*order, *entity));
        entries
            .into_iter()
            .map(|(_, _, id)| id.to_string())
            .collect()
    }

    pub fn scroll_locked(&self) -> bool {
        self.open_layers.iter().any(|(_, layer, _)| layer.modal)
    }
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
    layers: Query<(Entity, &DialogLayer, Option<&Order>, Has<DialogLayerOpen>)>,
    mut commands: Commands,
) {
    let mut next_order = layers
        .iter()
        .filter(|(_, _, _, is_open)| *is_open)
        .filter_map(|(_, _, order, _)| order.map(|order| order.0))
        .max()
        .map_or(0, |max| max.saturating_add(1));
    for request in requests.read() {
        let Some((entity, _, _, _)) = layers
            .iter()
            .find(|(_, layer, _, _)| layer.id == request.id)
        else {
            continue;
        };
        commands
            .entity(entity)
            .try_insert((DialogLayerOpen, Order(next_order)));
        next_order = next_order.saturating_add(1);
    }
}

fn close(
    mut requests: MessageReader<DialogCloseRequest>,
    layers: Query<(Entity, &DialogLayer, Has<DialogLayerOpen>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, layer, is_open) in &layers {
            if layer.id == request.id && is_open {
                commands
                    .entity(entity)
                    .try_remove::<(DialogLayerOpen, Order)>();
            }
        }
    }
}

fn escape(
    mut requests: MessageReader<DialogEscapeRequest>,
    open_layers: Query<(Entity, &DialogLayer, Option<&Order>), With<DialogLayerOpen>>,
    mut commands: Commands,
) {
    let mut stack: Vec<(u32, Entity, bool)> = open_layers
        .iter()
        .map(|(entity, layer, order)| (order.map_or(0, |order| order.0), entity, layer.dismissible))
        .collect();
    stack.sort_by_key(|(order, entity, _)| (*order, *entity));
    for _ in requests.read() {
        let Some(&(_, top_entity, dismissible)) = stack.last() else {
            break;
        };
        if !dismissible {
            continue;
        }
        stack.pop();
        commands
            .entity(top_entity)
            .try_remove::<(DialogLayerOpen, Order)>();
    }
}

fn dismiss_all(
    mut requests: MessageReader<DialogDismissAllRequest>,
    open_layers: Query<Entity, (With<DialogLayer>, With<DialogLayerOpen>)>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    for entity in &open_layers {
        commands
            .entity(entity)
            .try_remove::<(DialogLayerOpen, Order)>();
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::RunSystemOnce;

    use super::*;

    fn read_stack(app: &mut App) -> (Vec<String>, bool) {
        app.world_mut()
            .run_system_once(|stack: DialogStack| (stack.order(), stack.scroll_locked()))
            .unwrap()
    }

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
        assert_eq!(
            read_stack(&mut app),
            (vec!["settings".to_string(), "confirm".to_string()], true)
        );

        app.world_mut().write_message(DialogEscapeRequest);
        app.update();
        assert!(app.world().get::<DialogLayerOpen>(inner).is_none());
        assert!(app.world().get::<DialogLayerOpen>(outer).is_some());
        assert_eq!(read_stack(&mut app), (vec!["settings".to_string()], true));

        app.world_mut().write_message(DialogEscapeRequest);
        app.update();
        assert!(app.world().get::<DialogLayerOpen>(outer).is_none());
        assert_eq!(read_stack(&mut app), (Vec::new(), false));
    }
}
