use std::collections::HashMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

#[vmux_ecs::plugin(configure)]
pub struct TreePlugin;

impl TreePlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<TreeToggleExpandRequest>()
            .add_message::<TreeSetExpandedRequest>()
            .add_message::<TreeCollapseAllRequest>()
            .configure_sets(Update, TreeSet::Apply)
            .add_systems(
                Update,
                (toggle_expand, set_expanded, collapse_all)
                    .chain()
                    .in_set(TreeSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum TreeSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TreeNodeKey {
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeExpanded;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TreeToggleExpandRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TreeSetExpandedRequest {
    pub id: String,
    pub expanded: bool,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeCollapseAllRequest;

fn toggle_expand(
    mut requests: MessageReader<TreeToggleExpandRequest>,
    nodes: Query<(Entity, &TreeNodeKey, Has<TreeExpanded>)>,
    mut commands: Commands,
) {
    let mut changes: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        for (entity, key, is_expanded) in &nodes {
            if key.id != request.id {
                continue;
            }
            changes
                .entry(entity)
                .and_modify(|(_, desired)| *desired = !*desired)
                .or_insert((is_expanded, !is_expanded));
        }
    }
    for (entity, (was_expanded, desired)) in changes {
        if desired && !was_expanded {
            commands.entity(entity).try_insert(TreeExpanded);
        } else if !desired && was_expanded {
            commands.entity(entity).try_remove::<TreeExpanded>();
        }
    }
}

fn set_expanded(
    mut requests: MessageReader<TreeSetExpandedRequest>,
    nodes: Query<(Entity, &TreeNodeKey, Has<TreeExpanded>)>,
    mut commands: Commands,
) {
    let mut changes: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        for (entity, key, is_expanded) in &nodes {
            if key.id != request.id {
                continue;
            }
            changes
                .entry(entity)
                .and_modify(|(_, desired)| *desired = request.expanded)
                .or_insert((is_expanded, request.expanded));
        }
    }
    for (entity, (was_expanded, desired)) in changes {
        if desired && !was_expanded {
            commands.entity(entity).try_insert(TreeExpanded);
        } else if !desired && was_expanded {
            commands.entity(entity).try_remove::<TreeExpanded>();
        }
    }
}

fn collapse_all(
    mut requests: MessageReader<TreeCollapseAllRequest>,
    expanded: Query<Entity, (With<TreeNodeKey>, With<TreeExpanded>)>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    for entity in &expanded {
        commands.entity(entity).try_remove::<TreeExpanded>();
    }
}
