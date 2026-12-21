use std::collections::{HashMap, HashSet};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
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

#[vmux_ecs::system_set]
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
    let rules: HashMap<String, (AccordionMode, bool)> = groups
        .iter()
        .map(|group| (group.id.clone(), (group.mode, group.collapsible)))
        .collect();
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
        let Some(&(target_entity, _, _, orig_open, disabled)) = snapshot
            .iter()
            .find(|(_, gid, iid, _, _)| gid == &request.group_id && iid == &request.id)
        else {
            continue;
        };
        if disabled {
            continue;
        }
        let desired_open = !*state.get(&target_entity).unwrap_or(&orig_open);
        if desired_open {
            if mode == AccordionMode::Single {
                for (entity, gid, _, _, _) in &snapshot {
                    if gid == &request.group_id && *entity != target_entity {
                        state.insert(*entity, false);
                    }
                }
            }
            state.insert(target_entity, true);
        } else {
            let expanded_count = snapshot
                .iter()
                .filter(|(entity, gid, _, orig, _)| {
                    gid == &request.group_id && *state.get(entity).unwrap_or(orig)
                })
                .count();
            if collapsible || expanded_count > 1 {
                state.insert(target_entity, false);
            }
        }
    }
    for (entity, desired) in state {
        let was_expanded = snapshot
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
    let rules: HashMap<String, (AccordionMode, bool)> = groups
        .iter()
        .map(|group| (group.id.clone(), (group.mode, group.collapsible)))
        .collect();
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
        let Some(&(target_entity, _, _, _, disabled)) = snapshot
            .iter()
            .find(|(_, gid, iid, _, _)| gid == &request.group_id && iid == &request.id)
        else {
            continue;
        };
        if disabled {
            continue;
        }
        if request.expanded {
            if mode == AccordionMode::Single {
                for (entity, gid, _, _, _) in &snapshot {
                    if gid == &request.group_id && *entity != target_entity {
                        state.insert(*entity, false);
                    }
                }
            }
            state.insert(target_entity, true);
        } else {
            let expanded_count = snapshot
                .iter()
                .filter(|(entity, gid, _, orig, _)| {
                    gid == &request.group_id && *state.get(entity).unwrap_or(orig)
                })
                .count();
            if collapsible || expanded_count > 1 {
                state.insert(target_entity, false);
            }
        }
    }
    for (entity, desired) in state {
        let was_expanded = snapshot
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

fn collapse_all(
    mut requests: MessageReader<AccordionCollapseAllRequest>,
    groups: Query<&AccordionGroup>,
    expanded: Query<(Entity, &AccordionItem), With<AccordionExpanded>>,
    mut commands: Commands,
) {
    let rules: HashMap<String, bool> = groups
        .iter()
        .map(|group| (group.id.clone(), group.collapsible))
        .collect();
    let mut target_groups = HashSet::new();
    for request in requests.read() {
        if rules.get(&request.group_id).copied().unwrap_or(true) {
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
