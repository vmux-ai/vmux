use std::collections::{HashMap, HashSet};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::Disabled;

#[crate::plugin(configure)]
pub struct AccordionPlugin;

impl AccordionPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<AccordionToggleRequest>()
            .add_message::<AccordionSetExpandedRequest>()
            .add_message::<AccordionCollapseAllRequest>()
            .configure_sets(Update, AccordionSet::Apply)
            .add_systems(
                Update,
                (toggle, set_expanded, collapse_all)
                    .chain()
                    .in_set(AccordionSet::Apply),
            );
    }
}

#[crate::system_set]
pub enum AccordionSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccordionMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AccordionGroup {
    pub id: String,
    pub mode: AccordionMode,
    pub collapsible: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AccordionItem {
    pub group_id: String,
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccordionExpanded;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AccordionToggleRequest {
    pub group_id: String,
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AccordionSetExpandedRequest {
    pub group_id: String,
    pub id: String,
    pub expanded: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AccordionCollapseAllRequest {
    pub group_id: String,
}

fn group_rules(groups: &Query<&AccordionGroup>) -> HashMap<String, (AccordionMode, bool)> {
    let mut map = HashMap::new();
    for group in groups {
        map.insert(group.id.clone(), (group.mode, group.collapsible));
    }
    map
}

fn apply_group_state(
    group_id: &str,
    target_id: &str,
    desired_open: bool,
    mode: AccordionMode,
    collapsible: bool,
    items: &[(Entity, String, String, bool, bool)],
    state: &mut HashMap<Entity, bool>,
) {
    let Some(&(target_entity, _, _, _, disabled)) = items
        .iter()
        .find(|(_, gid, iid, _, _)| gid == group_id && iid == target_id)
    else {
        return;
    };
    if disabled {
        return;
    }
    if desired_open {
        if mode == AccordionMode::Single {
            for (entity, gid, _, _, _) in items {
                if gid == group_id && *entity != target_entity {
                    state.insert(*entity, false);
                }
            }
        }
        state.insert(target_entity, true);
    } else {
        if !collapsible {
            let expanded_count = items
                .iter()
                .filter(|(entity, gid, _, orig, _)| {
                    gid == group_id && *state.get(entity).unwrap_or(orig)
                })
                .count();
            if expanded_count <= 1 {
                return;
            }
        }
        state.insert(target_entity, false);
    }
}

fn commit_changes(
    items: &[(Entity, String, String, bool, bool)],
    state: HashMap<Entity, bool>,
    commands: &mut Commands,
) {
    for (entity, desired) in state {
        let was_expanded = items
            .iter()
            .find(|(candidate, _, _, _, _)| *candidate == entity)
            .is_some_and(|(_, _, _, expanded, _)| *expanded);
        if desired && !was_expanded {
            commands.entity(entity).try_insert(AccordionExpanded);
        } else if !desired && was_expanded {
            commands.entity(entity).try_remove::<AccordionExpanded>();
        }
    }
}

fn toggle(
    mut requests: MessageReader<AccordionToggleRequest>,
    groups: Query<&AccordionGroup>,
    items: Query<(
        Entity,
        &AccordionItem,
        Has<AccordionExpanded>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    let rules = group_rules(&groups);
    let snapshot: Vec<(Entity, String, String, bool, bool)> = items
        .iter()
        .map(|(entity, item, expanded, disabled)| {
            (
                entity,
                item.group_id.clone(),
                item.id.clone(),
                expanded,
                disabled,
            )
        })
        .collect();
    let mut state: HashMap<Entity, bool> = HashMap::new();
    for request in requests.read() {
        let (mode, collapsible) = rules
            .get(&request.group_id)
            .copied()
            .unwrap_or((AccordionMode::Single, true));
        let current = snapshot
            .iter()
            .find(|(_, gid, iid, _, _)| gid == &request.group_id && iid == &request.id)
            .map(|(entity, _, _, orig, _)| *state.get(entity).unwrap_or(orig));
        if let Some(is_open) = current {
            apply_group_state(
                &request.group_id,
                &request.id,
                !is_open,
                mode,
                collapsible,
                &snapshot,
                &mut state,
            );
        }
    }
    commit_changes(&snapshot, state, &mut commands);
}

fn set_expanded(
    mut requests: MessageReader<AccordionSetExpandedRequest>,
    groups: Query<&AccordionGroup>,
    items: Query<(
        Entity,
        &AccordionItem,
        Has<AccordionExpanded>,
        Has<Disabled>,
    )>,
    mut commands: Commands,
) {
    let rules = group_rules(&groups);
    let snapshot: Vec<(Entity, String, String, bool, bool)> = items
        .iter()
        .map(|(entity, item, expanded, disabled)| {
            (
                entity,
                item.group_id.clone(),
                item.id.clone(),
                expanded,
                disabled,
            )
        })
        .collect();
    let mut state: HashMap<Entity, bool> = HashMap::new();
    for request in requests.read() {
        let (mode, collapsible) = rules
            .get(&request.group_id)
            .copied()
            .unwrap_or((AccordionMode::Single, true));
        apply_group_state(
            &request.group_id,
            &request.id,
            request.expanded,
            mode,
            collapsible,
            &snapshot,
            &mut state,
        );
    }
    commit_changes(&snapshot, state, &mut commands);
}

fn collapse_all(
    mut requests: MessageReader<AccordionCollapseAllRequest>,
    groups: Query<&AccordionGroup>,
    expanded: Query<(Entity, &AccordionItem), With<AccordionExpanded>>,
    mut commands: Commands,
) {
    let rules = group_rules(&groups);
    let mut target_groups = HashSet::new();
    for request in requests.read() {
        let collapsible = rules
            .get(&request.group_id)
            .map(|(_, collapsible)| *collapsible)
            .unwrap_or(true);
        if collapsible {
            target_groups.insert(request.group_id.clone());
        }
    }
    if target_groups.is_empty() {
        return;
    }
    for (entity, item) in &expanded {
        if target_groups.contains(&item.group_id) {
            commands.entity(entity).try_remove::<AccordionExpanded>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_mode_closes_sibling_and_respects_collapsible_and_disabled() {
        let mut app = App::new();
        app.add_plugins(AccordionPlugin);

        app.world_mut().spawn(AccordionGroup {
            id: "faq".into(),
            mode: AccordionMode::Single,
            collapsible: false,
        });
        let a = app
            .world_mut()
            .spawn((
                AccordionItem {
                    group_id: "faq".into(),
                    id: "a".into(),
                },
                AccordionExpanded,
            ))
            .id();
        let b = app
            .world_mut()
            .spawn(AccordionItem {
                group_id: "faq".into(),
                id: "b".into(),
            })
            .id();
        let c = app
            .world_mut()
            .spawn((
                AccordionItem {
                    group_id: "faq".into(),
                    id: "c".into(),
                },
                Disabled,
            ))
            .id();

        app.world_mut().write_message(AccordionToggleRequest {
            group_id: "faq".into(),
            id: "a".into(),
        });
        app.update();
        assert!(app.world().get::<AccordionExpanded>(a).is_some());

        app.world_mut().write_message(AccordionToggleRequest {
            group_id: "faq".into(),
            id: "c".into(),
        });
        app.update();
        assert!(app.world().get::<AccordionExpanded>(c).is_none());
        assert!(app.world().get::<AccordionExpanded>(a).is_some());

        app.world_mut().write_message(AccordionToggleRequest {
            group_id: "faq".into(),
            id: "b".into(),
        });
        app.update();
        assert!(app.world().get::<AccordionExpanded>(a).is_none());
        assert!(app.world().get::<AccordionExpanded>(b).is_some());
    }

    #[test]
    fn multiple_mode_keeps_siblings_open_until_collapse_all() {
        let mut app = App::new();
        app.add_plugins(AccordionPlugin);

        app.world_mut().spawn(AccordionGroup {
            id: "sections".into(),
            mode: AccordionMode::Multiple,
            collapsible: true,
        });
        let first = app
            .world_mut()
            .spawn(AccordionItem {
                group_id: "sections".into(),
                id: "1".into(),
            })
            .id();
        let second = app
            .world_mut()
            .spawn(AccordionItem {
                group_id: "sections".into(),
                id: "2".into(),
            })
            .id();

        app.world_mut().write_message(AccordionSetExpandedRequest {
            group_id: "sections".into(),
            id: "1".into(),
            expanded: true,
        });
        app.world_mut().write_message(AccordionSetExpandedRequest {
            group_id: "sections".into(),
            id: "2".into(),
            expanded: true,
        });
        app.update();
        assert!(app.world().get::<AccordionExpanded>(first).is_some());
        assert!(app.world().get::<AccordionExpanded>(second).is_some());

        app.world_mut().write_message(AccordionCollapseAllRequest {
            group_id: "sections".into(),
        });
        app.update();
        assert!(app.world().get::<AccordionExpanded>(first).is_none());
        assert!(app.world().get::<AccordionExpanded>(second).is_none());
    }
}
