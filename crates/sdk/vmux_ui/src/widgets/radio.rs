use std::collections::{HashMap, HashSet};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::{Disabled, Order};

#[vmux_ecs::plugin(configure)]
pub struct RadioGroupPlugin;

impl RadioGroupPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<RadioSelectRequest>()
            .add_message::<RadioStepRequest>()
            .add_message::<RadioClearRequest>()
            .configure_sets(Update, RadioGroupSet::Apply)
            .add_systems(
                Update,
                (select, step, clear).chain().in_set(RadioGroupSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum RadioGroupSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RadioOrientation {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RadioStepDirection {
    #[default]
    Next,
    Previous,
    First,
    Last,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RadioGroup {
    pub id: String,
    pub orientation: RadioOrientation,
    pub loop_focus: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RadioItem {
    pub group_id: String,
    pub value: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadioChecked;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RadioSelectRequest {
    pub group_id: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RadioStepRequest {
    pub group_id: String,
    pub direction: RadioStepDirection,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RadioClearRequest {
    pub group_id: String,
}

fn select(
    mut requests: MessageReader<RadioSelectRequest>,
    items: Query<(Entity, &RadioItem, Has<RadioChecked>, Has<Disabled>)>,
    mut commands: Commands,
) {
    let mut winners: HashMap<String, Entity> = HashMap::new();
    for request in requests.read() {
        for (entity, item, _, disabled) in &items {
            if !disabled && item.group_id == request.group_id && item.value == request.value {
                winners.insert(request.group_id.clone(), entity);
                break;
            }
        }
    }
    if winners.is_empty() {
        return;
    }
    for (entity, item, checked, _) in &items {
        let Some(&winner) = winners.get(&item.group_id) else {
            continue;
        };
        if entity == winner {
            if !checked {
                commands.entity(entity).try_insert(RadioChecked);
            }
        } else if checked {
            commands.entity(entity).try_remove::<RadioChecked>();
        }
    }
}

type RadioItemRow<'a> = (
    Entity,
    &'a RadioItem,
    Option<&'a Order>,
    Has<RadioChecked>,
    Has<Disabled>,
);

fn step(
    mut requests: MessageReader<RadioStepRequest>,
    groups: Query<&RadioGroup>,
    items: Query<RadioItemRow>,
    mut commands: Commands,
) {
    let mut loop_map: HashMap<String, bool> = HashMap::new();
    for group in &groups {
        loop_map.insert(group.id.clone(), group.loop_focus);
    }
    let mut by_group: HashMap<String, Vec<(Entity, u32, bool)>> = HashMap::new();
    let mut checked_by_group: HashMap<String, Entity> = HashMap::new();
    for (entity, item, order, checked, disabled) in &items {
        if checked {
            checked_by_group.insert(item.group_id.clone(), entity);
        }
        if !disabled {
            by_group.entry(item.group_id.clone()).or_default().push((
                entity,
                order.map_or(u32::MAX, |value| value.0),
                checked,
            ));
        }
    }
    for entries in by_group.values_mut() {
        entries.sort_by_key(|(entity, order, _)| (*order, entity.index()));
    }

    let mut winners: HashMap<String, Entity> = HashMap::new();
    for request in requests.read() {
        let Some(entries) = by_group.get(&request.group_id) else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        let loop_focus = loop_map.get(&request.group_id).copied().unwrap_or(true);
        let current_entity = winners
            .get(&request.group_id)
            .or_else(|| checked_by_group.get(&request.group_id))
            .copied();
        let current_idx = current_entity.and_then(|entity| {
            entries
                .iter()
                .position(|(candidate, _, _)| *candidate == entity)
        });
        let next_idx = match request.direction {
            RadioStepDirection::First => 0,
            RadioStepDirection::Last => entries.len() - 1,
            RadioStepDirection::Next => match current_idx {
                None => 0,
                Some(idx) if idx + 1 < entries.len() => idx + 1,
                Some(_) if loop_focus => 0,
                Some(idx) => idx,
            },
            RadioStepDirection::Previous => match current_idx {
                None => entries.len() - 1,
                Some(0) if loop_focus => entries.len() - 1,
                Some(0) => 0,
                Some(idx) => idx - 1,
            },
        };
        winners.insert(request.group_id.clone(), entries[next_idx].0);
    }

    for (entity, item, _, checked, _) in &items {
        let Some(&winner) = winners.get(&item.group_id) else {
            continue;
        };
        if entity == winner {
            if !checked {
                commands.entity(entity).try_insert(RadioChecked);
            }
        } else if checked {
            commands.entity(entity).try_remove::<RadioChecked>();
        }
    }
}

fn clear(
    mut requests: MessageReader<RadioClearRequest>,
    checked: Query<(Entity, &RadioItem), With<RadioChecked>>,
    mut commands: Commands,
) {
    let groups: HashSet<String> = requests.read().map(|req| req.group_id.clone()).collect();
    if groups.is_empty() {
        return;
    }
    for (entity, item) in &checked {
        if groups.contains(&item.group_id) {
            commands.entity(entity).try_remove::<RadioChecked>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_select_and_step_skips_disabled_and_wraps() {
        let mut app = App::new();
        app.add_plugins(RadioGroupPlugin);

        app.world_mut().spawn(RadioGroup {
            id: "density".into(),
            orientation: RadioOrientation::Horizontal,
            loop_focus: true,
        });
        let compact = app
            .world_mut()
            .spawn((
                RadioItem {
                    group_id: "density".into(),
                    value: "compact".into(),
                },
                Order(0),
            ))
            .id();
        let disabled = app
            .world_mut()
            .spawn((
                RadioItem {
                    group_id: "density".into(),
                    value: "disabled".into(),
                },
                Order(1),
                Disabled,
            ))
            .id();
        let comfortable = app
            .world_mut()
            .spawn((
                RadioItem {
                    group_id: "density".into(),
                    value: "comfortable".into(),
                },
                Order(2),
            ))
            .id();

        app.world_mut().write_message(RadioSelectRequest {
            group_id: "density".into(),
            value: "compact".into(),
        });
        app.update();
        assert!(app.world().get::<RadioChecked>(compact).is_some());

        app.world_mut().write_message(RadioStepRequest {
            group_id: "density".into(),
            direction: RadioStepDirection::Next,
        });
        app.update();
        assert!(app.world().get::<RadioChecked>(disabled).is_none());
        assert!(app.world().get::<RadioChecked>(comfortable).is_some());

        app.world_mut().write_message(RadioStepRequest {
            group_id: "density".into(),
            direction: RadioStepDirection::Next,
        });
        app.update();
        assert!(app.world().get::<RadioChecked>(compact).is_some());

        app.world_mut().write_message(RadioClearRequest {
            group_id: "density".into(),
        });
        app.update();
        assert!(app.world().get::<RadioChecked>(compact).is_none());
    }
}
