use std::collections::HashMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
pub struct CheckboxGroupPlugin;

impl CheckboxGroupPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<CheckboxGroupToggleItemRequest>()
            .add_message::<CheckboxGroupToggleAllRequest>()
            .configure_sets(Update, CheckboxGroupSet::Apply)
            .add_systems(
                Update,
                (toggle_item, toggle_all, sync_group_state)
                    .chain()
                    .in_set(CheckboxGroupSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum CheckboxGroupSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CheckState {
    #[default]
    Unchecked,
    Checked,
    Indeterminate,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CheckboxGroupEntry {
    pub id: String,
    pub state: CheckState,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CheckboxGroupItem {
    pub group_id: String,
    pub value: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckboxGroupChecked;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckboxGroupToggleItemRequest {
    pub group_id: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckboxGroupToggleAllRequest {
    pub group_id: String,
}

fn toggle_item(
    mut requests: MessageReader<CheckboxGroupToggleItemRequest>,
    items: Query<(
        Entity,
        &CheckboxGroupItem,
        Has<CheckboxGroupChecked>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    let mut changes: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        for (entity, item, checked, disabled) in &items {
            if !disabled && item.group_id == request.group_id && item.value == request.value {
                changes
                    .entry(entity)
                    .and_modify(|(_, desired)| *desired = !*desired)
                    .or_insert((checked, !checked));
            }
        }
    }
    for (entity, (was, desired)) in changes {
        if desired && !was {
            commands.entity(entity).try_insert(CheckboxGroupChecked);
        } else if !desired && was {
            commands.entity(entity).try_remove::<CheckboxGroupChecked>();
        }
    }
}

fn toggle_all(
    mut requests: MessageReader<CheckboxGroupToggleAllRequest>,
    items: Query<(
        Entity,
        &CheckboxGroupItem,
        Has<CheckboxGroupChecked>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let enabled: Vec<(Entity, bool)> = items
            .iter()
            .filter(|(_, item, _, disabled)| !disabled && item.group_id == request.group_id)
            .map(|(entity, _, checked, _)| (entity, checked))
            .collect();
        let all_checked = !enabled.is_empty() && enabled.iter().all(|(_, checked)| *checked);
        let desired = !all_checked;
        for (entity, was) in enabled {
            if desired && !was {
                commands.entity(entity).try_insert(CheckboxGroupChecked);
            } else if !desired && was {
                commands.entity(entity).try_remove::<CheckboxGroupChecked>();
            }
        }
    }
}

fn sync_group_state(
    mut groups: Query<&mut CheckboxGroupEntry>,
    items: Query<(&CheckboxGroupItem, Has<CheckboxGroupChecked>, Has<Disabled>)>,
) {
    let mut totals: HashMap<String, (usize, usize)> = HashMap::new();
    for (item, checked, disabled) in &items {
        if disabled {
            continue;
        }
        let entry = totals.entry(item.group_id.clone()).or_insert((0, 0));
        entry.0 += 1;
        if checked {
            entry.1 += 1;
        }
    }
    for mut group in &mut groups {
        let (total, checked) = totals.get(&group.id).copied().unwrap_or((0, 0));
        group.state = if total == 0 || checked == 0 {
            CheckState::Unchecked
        } else if checked == total {
            CheckState::Checked
        } else {
            CheckState::Indeterminate
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkbox_group_derives_checked_indeterminate_and_unchecked_parent_state() {
        let mut app = App::new();
        app.add_plugins(CheckboxGroupPlugin);

        let group = app
            .world_mut()
            .spawn(CheckboxGroupEntry {
                id: "perms".into(),
                state: CheckState::Unchecked,
            })
            .id();
        let a = app
            .world_mut()
            .spawn(CheckboxGroupItem {
                group_id: "perms".into(),
                value: "read".into(),
            })
            .id();
        let b = app
            .world_mut()
            .spawn(CheckboxGroupItem {
                group_id: "perms".into(),
                value: "write".into(),
            })
            .id();

        app.world_mut()
            .write_message(CheckboxGroupToggleItemRequest {
                group_id: "perms".into(),
                value: "read".into(),
            });
        app.update();
        app.update();
        assert_eq!(
            app.world().get::<CheckboxGroupEntry>(group).unwrap().state,
            CheckState::Indeterminate
        );
        assert!(app.world().get::<CheckboxGroupChecked>(a).is_some());
        assert!(app.world().get::<CheckboxGroupChecked>(b).is_none());

        app.world_mut()
            .write_message(CheckboxGroupToggleAllRequest {
                group_id: "perms".into(),
            });
        app.update();
        app.update();
        assert_eq!(
            app.world().get::<CheckboxGroupEntry>(group).unwrap().state,
            CheckState::Checked
        );
    }
}
