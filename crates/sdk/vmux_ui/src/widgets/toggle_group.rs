use std::collections::{HashMap, HashSet};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
pub struct ToggleGroupPlugin;

impl ToggleGroupPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<ToggleGroupPressRequest>()
            .add_message::<ToggleGroupClearRequest>()
            .configure_sets(Update, ToggleGroupSet::Apply)
            .add_systems(Update, (press, clear).chain().in_set(ToggleGroupSet::Apply));
    }
}

#[vmux_ecs::system_set]
pub enum ToggleGroupSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToggleGroupMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToggleGroupEntry {
    pub id: String,
    pub mode: ToggleGroupMode,
    pub allow_empty: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToggleGroupItem {
    pub group_id: String,
    pub value: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToggleGroupPressed;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleGroupPressRequest {
    pub group_id: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleGroupClearRequest {
    pub group_id: String,
}

fn press(
    mut requests: MessageReader<ToggleGroupPressRequest>,
    groups: Query<&ToggleGroupEntry>,
    items: Query<(
        Entity,
        &ToggleGroupItem,
        Has<ToggleGroupPressed>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    let rules: HashMap<String, (ToggleGroupMode, bool)> = groups
        .iter()
        .map(|group| (group.id.clone(), (group.mode, group.allow_empty)))
        .collect();
    let mut pressed: HashMap<Entity, bool> = items
        .iter()
        .map(|(entity, _, is_pressed, _)| (entity, is_pressed))
        .collect();
    let initial = pressed.clone();

    for request in requests.read() {
        let (mode, allow_empty) = rules
            .get(&request.group_id)
            .copied()
            .unwrap_or((ToggleGroupMode::Single, true));
        let Some((target, _, _, disabled)) = items.iter().find(|(_, item, _, _)| {
            item.group_id == request.group_id && item.value == request.value
        }) else {
            continue;
        };
        if disabled {
            continue;
        }
        let currently_on = pressed.get(&target).copied().unwrap_or(false);
        if currently_on {
            let active_count = items
                .iter()
                .filter(|(entity, item, _, _)| {
                    item.group_id == request.group_id
                        && pressed.get(entity).copied().unwrap_or(false)
                })
                .count();
            if allow_empty || active_count > 1 {
                pressed.insert(target, false);
            }
        } else {
            if mode == ToggleGroupMode::Single {
                for (entity, item, _, _) in &items {
                    if item.group_id == request.group_id && entity != target {
                        pressed.insert(entity, false);
                    }
                }
            }
            pressed.insert(target, true);
        }
    }

    for (entity, desired) in pressed {
        let was = initial.get(&entity).copied().unwrap_or(false);
        if desired && !was {
            commands.entity(entity).try_insert(ToggleGroupPressed);
        } else if !desired && was {
            commands.entity(entity).try_remove::<ToggleGroupPressed>();
        }
    }
}

fn clear(
    mut requests: MessageReader<ToggleGroupClearRequest>,
    groups: Query<&ToggleGroupEntry>,
    pressed: Query<(Entity, &ToggleGroupItem), With<ToggleGroupPressed>>,
    mut commands: Commands,
) {
    let rules: HashMap<String, bool> = groups
        .iter()
        .map(|group| (group.id.clone(), group.allow_empty))
        .collect();
    let targets: HashSet<String> = requests
        .read()
        .filter(|req| rules.get(&req.group_id).copied().unwrap_or(true))
        .map(|req| req.group_id.clone())
        .collect();
    if targets.is_empty() {
        return;
    }
    for (entity, item) in &pressed {
        if targets.contains(&item.group_id) {
            commands.entity(entity).try_remove::<ToggleGroupPressed>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_group_supports_single_and_multiple_modes() {
        let mut app = App::new();
        app.add_plugins(ToggleGroupPlugin);

        app.world_mut().spawn(ToggleGroupEntry {
            id: "align".into(),
            mode: ToggleGroupMode::Single,
            allow_empty: false,
        });
        let left = app
            .world_mut()
            .spawn((
                ToggleGroupItem {
                    group_id: "align".into(),
                    value: "left".into(),
                },
                ToggleGroupPressed,
            ))
            .id();
        let center = app
            .world_mut()
            .spawn(ToggleGroupItem {
                group_id: "align".into(),
                value: "center".into(),
            })
            .id();

        app.world_mut().write_message(ToggleGroupPressRequest {
            group_id: "align".into(),
            value: "left".into(),
        });
        app.update();
        assert!(app.world().get::<ToggleGroupPressed>(left).is_some());

        app.world_mut().write_message(ToggleGroupPressRequest {
            group_id: "align".into(),
            value: "center".into(),
        });
        app.update();
        assert!(app.world().get::<ToggleGroupPressed>(left).is_none());
        assert!(app.world().get::<ToggleGroupPressed>(center).is_some());
    }
}
