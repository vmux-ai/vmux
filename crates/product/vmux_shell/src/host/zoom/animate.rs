use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::time::{Clock, Deadline, Instant};
use vmux_flex::prelude::*;

use crate::{
    active_pane::FocusedStack,
    host::store::LayoutRestoreCommitted,
    pane::{LeafPane, Pane, PaneSplit},
};

use super::{PaneZoomAnimation, PaneZoomTransition, Zoomed};

pub(super) struct ZoomAnimatePlugin;

impl Plugin for ZoomAnimatePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (Step::Prepare, Step::Apply)
                .chain()
                .before(LayoutSystems::Layout),
        )
        .add_systems(
            PostUpdate,
            (clear_on_pane_removal, restore_on_commit, ApplyDeferred)
                .chain()
                .in_set(Step::Prepare),
        )
        .add_systems(
            PostUpdate,
            (sync_visibility, animate).chain().in_set(Step::Apply),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Prepare,
    Apply,
}

fn clear_on_pane_removal(
    mut removed: RemovedComponents<Pane>,
    panes: Query<(), With<Pane>>,
    leaves: Query<(), LeafPane>,
    splits: Query<(), With<PaneSplit>>,
    active_stack: FocusedStack,
    zoomed: Query<(Entity, &Zoomed)>,
    transitions: Query<(Entity, &PaneZoomTransition)>,
    mut commands: Commands,
) {
    let removed: Vec<Entity> = removed.read().collect();
    let active_stack = active_stack.as_ref();
    for (tab, zoomed) in &zoomed {
        let removed_leaf = removed.contains(&zoomed.leaf) || !leaves.contains(zoomed.leaf);
        let removed_hidden = zoomed
            .hidden
            .iter()
            .any(|entity| removed.contains(entity) || !panes.contains(*entity));
        let split_leaf = splits.contains(zoomed.leaf);
        let focused_elsewhere = active_stack.is_some_and(|active| {
            active.tab == Some(tab) && active.pane.is_some_and(|pane| pane != zoomed.leaf)
        });
        if removed_leaf || removed_hidden || split_leaf || focused_elsewhere {
            commands
                .entity(tab)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>)>();
            commands.entity(tab).remove::<Zoomed>();
        }
    }
    for (tab, transition) in &transitions {
        let zoom_cleared = transition.target_zoomed && !zoomed.contains(tab);
        let invalid_leaf = !leaves.contains(transition.leaf);
        let invalid_hidden = transition
            .hidden
            .iter()
            .any(|entity| !panes.contains(*entity));
        if zoom_cleared || invalid_leaf || invalid_hidden {
            commands
                .entity(tab)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>)>();
        }
    }
}

fn restore_on_commit(
    mut committed: PopulatedMessageReader<LayoutRestoreCommitted>,
    zoomed: Query<(Entity, &Zoomed)>,
    panes: Query<(), LeafPane>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    splits: Query<&PaneSplit>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    committed.clear();
    for (tab, zoom) in &zoomed {
        if !panes.contains(zoom.leaf) {
            commands.entity(tab).remove::<Zoomed>();
            continue;
        }
        let mut hidden = Vec::new();
        let mut current = zoom.leaf;
        while current != tab {
            let Ok(parent) = parents.get(current).map(Relationship::get) else {
                break;
            };
            if splits.contains(parent)
                && let Ok(list) = children.get(parent)
            {
                for child in list.iter() {
                    if child != current {
                        hidden.push(child);
                    }
                }
            }
            current = parent;
        }
        if hidden.is_empty() {
            commands.entity(tab).remove::<Zoomed>();
            continue;
        }
        let mut split_entities = Vec::new();
        for &entity in &hidden {
            if let Ok(mut node) = nodes.get_mut(entity) {
                node.flex_grow = 0.0;
                node.display = Display::None;
            }
            if let Ok(parent) = parents.get(entity).map(Relationship::get)
                && splits.contains(parent)
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        for split_entity in split_entities {
            let Ok(direction) = splits.get(split_entity).map(|s| s.direction) else {
                continue;
            };
            if let Ok(mut node) = nodes.get_mut(split_entity) {
                match direction {
                    crate::pane::PaneSplitDirection::Row => node.column_gap = Val::Px(0.0),
                    crate::pane::PaneSplitDirection::Column => node.row_gap = Val::Px(0.0),
                }
            }
        }
        commands
            .entity(zoom.leaf)
            .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        commands.entity(tab).insert(Zoomed {
            leaf: zoom.leaf,
            hidden,
        });
    }
}

fn sync_visibility(
    zoomed: Populated<(Entity, &Zoomed), Added<Zoomed>>,
    transitions: Query<(), With<PaneZoomTransition>>,
    parents: Query<&ChildOf>,
    splits: Query<&PaneSplit>,
    mut nodes: Query<&mut Node>,
) {
    for (tab, zoomed) in &zoomed {
        if transitions.contains(tab) {
            continue;
        }
        let mut split_entities = Vec::new();
        for &entity in &zoomed.hidden {
            if let Ok(mut node) = nodes.get_mut(entity) {
                node.flex_grow = 0.0;
                node.display = Display::None;
            }
            if let Ok(parent) = parents.get(entity).map(Relationship::get)
                && splits.contains(parent)
                && !split_entities.contains(&parent)
            {
                split_entities.push(parent);
            }
        }
        for split_entity in split_entities {
            let Ok(direction) = splits.get(split_entity).map(|s| s.direction) else {
                continue;
            };
            if let Ok(mut node) = nodes.get_mut(split_entity) {
                match direction {
                    crate::pane::PaneSplitDirection::Row => node.column_gap = Val::Px(0.0),
                    crate::pane::PaneSplitDirection::Column => node.row_gap = Val::Px(0.0),
                }
            }
        }
    }
}

fn animate(
    clock: Res<Clock>,
    mut transitions: Populated<(Entity, &mut PaneZoomTransition)>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    let now = Instant::from(&*clock);
    for (tab, mut transition) in &mut transitions {
        transition.elapsed = now
            .saturating_duration_since(transition.started)
            .as_secs_f32()
            .min(PaneZoomTransition::DURATION);
        let linear = transition.elapsed / PaneZoomTransition::DURATION;
        let progress = linear * linear * (3.0 - 2.0 * linear);
        for weight in &transition.weights {
            if let Ok(mut node) = nodes.get_mut(weight.entity) {
                node.display = Display::Flex;
                node.flex_grow = weight.start + (weight.end - weight.start) * progress;
            }
        }
        for gap in &transition.gaps {
            let Ok(mut node) = nodes.get_mut(gap.entity) else {
                continue;
            };
            let value = Val::Px(gap.start + (gap.end - gap.start) * progress);
            match gap.direction {
                crate::pane::PaneSplitDirection::Row => node.column_gap = value,
                crate::pane::PaneSplitDirection::Column => node.row_gap = value,
            }
        }
        if transition.elapsed >= PaneZoomTransition::DURATION {
            if transition.target_zoomed {
                for entity in &transition.hidden {
                    if let Ok(mut node) = nodes.get_mut(*entity) {
                        node.flex_grow = 0.0;
                        node.display = Display::None;
                    }
                }
            }
            commands
                .entity(tab)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>)>();
        } else {
            commands
                .entity(tab)
                .insert(Deadline::<PaneZoomAnimation>::from((
                    &*clock,
                    Duration::from_millis(16),
                )));
        }
    }
}
