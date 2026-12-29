use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;

use vmux_ecs::{Disabled, Order};

pub struct RovingFocusPlugin;

impl Plugin for RovingFocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RovingFocusRequest>()
            .add_message::<RovingStepRequest>()
            .add_message::<RovingTypeaheadRequest>()
            .add_message::<RovingClearRequest>()
            .configure_sets(Update, RovingFocusSet::Apply)
            .add_systems(
                Update,
                (focus, step, typeahead, clear)
                    .chain()
                    .in_set(RovingFocusSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum RovingFocusSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RovingStep {
    #[default]
    Next,
    Previous,
    First,
    Last,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RovingGroup {
    pub id: String,
    pub wrap: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RovingItem {
    pub group_id: String,
    pub id: String,
    pub label: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RovingFocused;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RovingFocusRequest {
    pub group_id: String,
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RovingStepRequest {
    pub group_id: String,
    pub step: RovingStep,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RovingTypeaheadRequest {
    pub group_id: String,
    pub prefix: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RovingClearRequest {
    pub group_id: String,
}

#[derive(QueryData)]
struct RovingItemQuery {
    entity: Entity,
    item: &'static RovingItem,
    order: Option<&'static Order>,
    focused: Has<RovingFocused>,
    disabled: Has<Disabled>,
}

fn focus(
    mut requests: MessageReader<RovingFocusRequest>,
    items: Query<RovingItemQuery>,
    mut commands: Commands,
) {
    let mut winners: HashMap<String, Entity> = HashMap::new();
    for request in requests.read() {
        for row in &items {
            if !row.disabled && row.item.group_id == request.group_id && row.item.id == request.id {
                winners.insert(request.group_id.clone(), row.entity);
                break;
            }
        }
    }
    if winners.is_empty() {
        return;
    }
    for row in &items {
        let Some(&winner) = winners.get(&row.item.group_id) else {
            continue;
        };
        if row.entity == winner {
            if !row.focused {
                commands.entity(row.entity).try_insert(RovingFocused);
            }
        } else if row.focused {
            commands.entity(row.entity).try_remove::<RovingFocused>();
        }
    }
}

fn step(
    mut requests: MessageReader<RovingStepRequest>,
    groups: Query<&RovingGroup>,
    items: Query<RovingItemQuery>,
    mut commands: Commands,
) {
    let wrap_map: HashMap<String, bool> = groups
        .iter()
        .map(|group| (group.id.clone(), group.wrap))
        .collect();
    let mut by_group: HashMap<String, Vec<(Entity, u32)>> = HashMap::new();
    let mut focused_by_group: HashMap<String, Entity> = HashMap::new();
    for row in &items {
        if row.focused {
            focused_by_group.insert(row.item.group_id.clone(), row.entity);
        }
        if !row.disabled {
            by_group
                .entry(row.item.group_id.clone())
                .or_default()
                .push((row.entity, row.order.map_or(u32::MAX, |value| value.0)));
        }
    }
    for entries in by_group.values_mut() {
        entries.sort_by_key(|(entity, order)| (*order, entity.index()));
    }

    let mut winners: HashMap<String, Entity> = HashMap::new();
    for request in requests.read() {
        let Some(entries) = by_group.get(&request.group_id) else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        let wrap = wrap_map.get(&request.group_id).copied().unwrap_or(true);
        let current = winners
            .get(&request.group_id)
            .or_else(|| focused_by_group.get(&request.group_id))
            .copied();
        let current_idx = current.and_then(|entity| {
            entries
                .iter()
                .position(|(candidate, _)| *candidate == entity)
        });
        let next_idx = match request.step {
            RovingStep::First => 0,
            RovingStep::Last => entries.len() - 1,
            RovingStep::Next => match current_idx {
                None => 0,
                Some(idx) if idx + 1 < entries.len() => idx + 1,
                Some(_) if wrap => 0,
                Some(idx) => idx,
            },
            RovingStep::Previous => match current_idx {
                None => entries.len() - 1,
                Some(0) if wrap => entries.len() - 1,
                Some(0) => 0,
                Some(idx) => idx - 1,
            },
        };
        winners.insert(request.group_id.clone(), entries[next_idx].0);
    }
    if winners.is_empty() {
        return;
    }
    for row in &items {
        let Some(&winner) = winners.get(&row.item.group_id) else {
            continue;
        };
        if row.entity == winner {
            if !row.focused {
                commands.entity(row.entity).try_insert(RovingFocused);
            }
        } else if row.focused {
            commands.entity(row.entity).try_remove::<RovingFocused>();
        }
    }
}

fn typeahead(
    mut requests: MessageReader<RovingTypeaheadRequest>,
    items: Query<RovingItemQuery>,
    mut commands: Commands,
) {
    let mut by_group: HashMap<String, Vec<(Entity, u32, String)>> = HashMap::new();
    let mut focused_by_group: HashMap<String, Entity> = HashMap::new();
    for row in &items {
        if row.focused {
            focused_by_group.insert(row.item.group_id.clone(), row.entity);
        }
        if !row.disabled {
            by_group
                .entry(row.item.group_id.clone())
                .or_default()
                .push((
                    row.entity,
                    row.order.map_or(u32::MAX, |value| value.0),
                    row.item.label.to_lowercase(),
                ));
        }
    }
    for entries in by_group.values_mut() {
        entries.sort_by_key(|(entity, order, _)| (*order, entity.index()));
    }

    let mut winners: HashMap<String, Entity> = HashMap::new();
    for request in requests.read() {
        let needle = request.prefix.trim().to_lowercase();
        if needle.is_empty() {
            continue;
        }
        let Some(entries) = by_group.get(&request.group_id) else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        let current = winners
            .get(&request.group_id)
            .or_else(|| focused_by_group.get(&request.group_id))
            .copied();
        let start = current
            .and_then(|entity| {
                entries
                    .iter()
                    .position(|(candidate, _, _)| *candidate == entity)
            })
            .map_or(0, |idx| (idx + 1) % entries.len());
        for offset in 0..entries.len() {
            let idx = (start + offset) % entries.len();
            if entries[idx].2.starts_with(&needle) {
                winners.insert(request.group_id.clone(), entries[idx].0);
                break;
            }
        }
    }
    if winners.is_empty() {
        return;
    }
    for row in &items {
        let Some(&winner) = winners.get(&row.item.group_id) else {
            continue;
        };
        if row.entity == winner {
            if !row.focused {
                commands.entity(row.entity).try_insert(RovingFocused);
            }
        } else if row.focused {
            commands.entity(row.entity).try_remove::<RovingFocused>();
        }
    }
}

fn clear(
    mut requests: MessageReader<RovingClearRequest>,
    focused: Query<(Entity, &RovingItem), With<RovingFocused>>,
    mut commands: Commands,
) {
    let groups: HashSet<String> = requests.read().map(|req| req.group_id.clone()).collect();
    if groups.is_empty() {
        return;
    }
    for (entity, item) in &focused {
        if groups.contains(&item.group_id) {
            commands.entity(entity).try_remove::<RovingFocused>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roving_focus_steps_wraps_and_matches_typeahead() {
        let mut app = App::new();
        app.add_plugins(RovingFocusPlugin);

        app.world_mut().spawn(RovingGroup {
            id: "tabs".into(),
            wrap: true,
        });
        let alpha = app
            .world_mut()
            .spawn((
                RovingItem {
                    group_id: "tabs".into(),
                    id: "alpha".into(),
                    label: "Alpha".into(),
                },
                Order(0),
            ))
            .id();
        let beta = app
            .world_mut()
            .spawn((
                RovingItem {
                    group_id: "tabs".into(),
                    id: "beta".into(),
                    label: "Beta".into(),
                },
                Order(1),
                Disabled,
            ))
            .id();
        let gamma = app
            .world_mut()
            .spawn((
                RovingItem {
                    group_id: "tabs".into(),
                    id: "gamma".into(),
                    label: "Gamma".into(),
                },
                Order(2),
            ))
            .id();
        let atlas = app
            .world_mut()
            .spawn((
                RovingItem {
                    group_id: "tabs".into(),
                    id: "atlas".into(),
                    label: "Atlas".into(),
                },
                Order(3),
            ))
            .id();

        app.world_mut().write_message(RovingFocusRequest {
            group_id: "tabs".into(),
            id: "alpha".into(),
        });
        app.update();
        assert!(app.world().get::<RovingFocused>(alpha).is_some());

        app.world_mut().write_message(RovingStepRequest {
            group_id: "tabs".into(),
            step: RovingStep::Next,
        });
        app.update();
        assert!(app.world().get::<RovingFocused>(beta).is_none());
        assert!(app.world().get::<RovingFocused>(gamma).is_some());

        app.world_mut().write_message(RovingTypeaheadRequest {
            group_id: "tabs".into(),
            prefix: "at".into(),
        });
        app.update();
        assert!(app.world().get::<RovingFocused>(atlas).is_some());

        app.world_mut().write_message(RovingTypeaheadRequest {
            group_id: "tabs".into(),
            prefix: "a".into(),
        });
        app.update();
        assert!(app.world().get::<RovingFocused>(alpha).is_some());
    }
}
