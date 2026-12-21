use std::collections::HashSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
pub struct PopoverPlugin;

impl PopoverPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<PopoverOpenRequest>()
            .add_message::<PopoverCloseRequest>()
            .add_message::<PopoverToggleRequest>()
            .add_message::<PopoverDismissAllRequest>()
            .configure_sets(Update, PopoverSet::Apply)
            .add_systems(
                Update,
                (open, close, toggle, dismiss_all)
                    .chain()
                    .in_set(PopoverSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum PopoverSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PopoverPlacement {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PopoverEntry {
    pub id: String,
    pub placement: PopoverPlacement,
    pub modal: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopoverOpen;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PopoverOpenRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PopoverCloseRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PopoverToggleRequest {
    pub id: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopoverDismissAllRequest;

fn open(
    mut requests: MessageReader<PopoverOpenRequest>,
    popovers: Query<(Entity, &PopoverEntry, Has<PopoverOpen>, Has<Disabled>)>,
    mut commands: Commands,
) {
    let mut target = None;
    for request in requests.read() {
        if let Some((entity, _, _, disabled)) = popovers
            .iter()
            .find(|(_, entry, _, _)| entry.id == request.id)
            && !disabled
        {
            target = Some(entity);
        }
    }
    let Some(winner) = target else {
        return;
    };
    for (entity, _, is_open, _) in &popovers {
        if entity == winner {
            if !is_open {
                commands.entity(entity).try_insert(PopoverOpen);
            }
        } else if is_open {
            commands.entity(entity).try_remove::<PopoverOpen>();
        }
    }
}

fn close(
    mut requests: MessageReader<PopoverCloseRequest>,
    popovers: Query<(Entity, &PopoverEntry), With<PopoverOpen>>,
    mut commands: Commands,
) {
    let ids: HashSet<String> = requests.read().map(|req| req.id.clone()).collect();
    if ids.is_empty() {
        return;
    }
    for (entity, entry) in &popovers {
        if ids.contains(&entry.id) {
            commands.entity(entity).try_remove::<PopoverOpen>();
        }
    }
}

fn toggle(
    mut requests: MessageReader<PopoverToggleRequest>,
    popovers: Query<(Entity, &PopoverEntry, Has<PopoverOpen>, Has<Disabled>)>,
    mut commands: Commands,
) {
    let mut current_open: HashSet<Entity> = popovers
        .iter()
        .filter_map(|(entity, _, is_open, _)| is_open.then_some(entity))
        .collect();
    let initial_open = current_open.clone();
    let mut changed = false;

    for request in requests.read() {
        let Some((entity, _, _, disabled)) = popovers
            .iter()
            .find(|(_, entry, _, _)| entry.id == request.id)
        else {
            continue;
        };
        if disabled {
            continue;
        }
        changed = true;
        if current_open.contains(&entity) {
            current_open.remove(&entity);
        } else {
            current_open.clear();
            current_open.insert(entity);
        }
    }
    if !changed {
        return;
    }
    for entity in &initial_open {
        if !current_open.contains(entity) {
            commands.entity(*entity).try_remove::<PopoverOpen>();
        }
    }
    for entity in &current_open {
        if !initial_open.contains(entity) {
            commands.entity(*entity).try_insert(PopoverOpen);
        }
    }
}

fn dismiss_all(
    mut requests: MessageReader<PopoverDismissAllRequest>,
    open_popovers: Query<Entity, (With<PopoverEntry>, With<PopoverOpen>)>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    for entity in &open_popovers {
        commands.entity(entity).try_remove::<PopoverOpen>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_enforces_single_active_and_dismisses_all() {
        let mut app = App::new();
        app.add_plugins(PopoverPlugin);

        let a = app
            .world_mut()
            .spawn(PopoverEntry {
                id: "filters".into(),
                placement: PopoverPlacement::Bottom,
                modal: false,
            })
            .id();
        let b = app
            .world_mut()
            .spawn(PopoverEntry {
                id: "share".into(),
                placement: PopoverPlacement::Top,
                modal: true,
            })
            .id();

        app.world_mut().write_message(PopoverOpenRequest {
            id: "filters".into(),
        });
        app.update();
        assert!(app.world().get::<PopoverOpen>(a).is_some());
        assert!(app.world().get::<PopoverOpen>(b).is_none());

        app.world_mut()
            .write_message(PopoverToggleRequest { id: "share".into() });
        app.update();
        assert!(app.world().get::<PopoverOpen>(a).is_none());
        assert!(app.world().get::<PopoverOpen>(b).is_some());

        app.world_mut().write_message(PopoverDismissAllRequest);
        app.update();
        assert!(app.world().get::<PopoverOpen>(a).is_none());
        assert!(app.world().get::<PopoverOpen>(b).is_none());
    }
}
