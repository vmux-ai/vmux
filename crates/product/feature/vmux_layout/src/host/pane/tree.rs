pub use crate::{Hierarchy as PaneHierarchy, Pane, PaneBundle, PaneSplit, PaneSplitDirection};
use bevy::ecs::system::Commands;
use bevy::ecs::system::SystemParam;
use bevy::prelude::Changed;
use bevy::prelude::*;
use moonshine_save::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::store::WorkspaceStoredPlugin;
use vmux_flex::prelude::*;

use super::identity::SpawnSeq;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitEntrance {
    pub direction: PaneSplitDirection,
    pub before: bool,
}

pub(super) struct TreePlugin;

impl Plugin for TreePlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<Pane, Save>()
            .register_required_components::<Pane, Transform>()
            .register_required_components::<PaneSplit, Save>()
            .register_required_components::<PaneSplit, Transform>()
            .add_plugins((
                WorkspaceStoredPlugin::<Pane>::default(),
                WorkspaceStoredPlugin::<PaneSplit>::default(),
            ))
            .register_type::<PaneSplitDirection>()
            .add_systems(PostUpdate, sync_direction);
    }
}

#[derive(SystemParam)]
pub struct PaneTree<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
    children: Query<'w, 's, &'static Children, With<Pane>>,
}

impl PaneTree<'_, '_> {
    pub fn children(&self, pane: Entity) -> Option<&Children> {
        self.children.get(pane).ok()
    }

    pub fn set_spawn_sequence(&mut self, pane: Entity, sequence: SpawnSeq) {
        self.commands.entity(pane).insert(sequence);
    }

    pub(crate) fn split_leaf(
        &mut self,
        active: Entity,
        direction: PaneSplitDirection,
        existing_tabs: &[Entity],
        activate_new: bool,
        before: bool,
    ) -> Entity {
        self.spawn_split(active, direction, existing_tabs, activate_new, before)
            .1
    }

    pub fn split_or_extend(
        &mut self,
        anchor: Entity,
        direction: PaneSplitDirection,
        existing_tabs: &[Entity],
        activate_new: bool,
        already_split: bool,
        before: bool,
    ) -> Entity {
        if already_split {
            let activity = if activate_new {
                LastActivatedAt::now()
            } else {
                LastActivatedAt(0)
            };
            let entrance = SplitEntrance { direction, before };
            if before {
                let pane = self
                    .commands
                    .spawn((PaneBundle::default(), activity, entrance))
                    .id();
                self.commands.entity(anchor).insert_children(0, &[pane]);
                return pane;
            }
            return self
                .commands
                .spawn((PaneBundle::default(), activity, entrance, ChildOf(anchor)))
                .id();
        }
        self.split_leaf(anchor, direction, existing_tabs, activate_new, before)
    }

    pub fn spawn_split(
        &mut self,
        active: Entity,
        direction: PaneSplitDirection,
        existing_tabs: &[Entity],
        activate_new: bool,
        before: bool,
    ) -> (Entity, Entity) {
        let now = LastActivatedAt::now().0;
        let (existing_activity, new_activity) = if activate_new {
            (LastActivatedAt(now.saturating_sub(1)), LastActivatedAt(now))
        } else {
            (LastActivatedAt(now), LastActivatedAt(0))
        };
        let entrance = SplitEntrance { direction, before };
        let new_bundle = (
            PaneBundle::default(),
            new_activity,
            entrance,
            ChildOf(active),
        );
        let existing_bundle = (PaneBundle::default(), existing_activity, ChildOf(active));
        let (existing, new) = if before {
            let new = self.commands.spawn(new_bundle).id();
            let existing = self.commands.spawn(existing_bundle).id();
            (existing, new)
        } else {
            let existing = self.commands.spawn(existing_bundle).id();
            let new = self.commands.spawn(new_bundle).id();
            (existing, new)
        };
        for tab in existing_tabs {
            self.commands.entity(*tab).insert(ChildOf(existing));
        }
        self.commands
            .entity(active)
            .insert(PaneSplit::bundle(direction));
        (existing, new)
    }
}

fn sync_direction(
    settings: Query<&crate::settings::LayoutSettings>,
    mut panes: Query<(&PaneSplit, &mut Node), Changed<PaneSplit>>,
) {
    let gap = settings
        .iter()
        .next()
        .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap);
    for (split, mut node) in &mut panes {
        node.flex_direction = split.direction.flex_direction();
        let gaps = split.direction.gaps(gap);
        node.column_gap = gaps.column_gap;
        node.row_gap = gaps.row_gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{stack::Stack, tab::Tab};
    use bevy::{ecs::relationship::Relationship, ecs::system::RunSystemOnce};

    #[test]
    fn split_leaf_into_two_reparents_tabs_and_splits() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let active = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt::now()))
            .id();
        let existing = app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(active)))
            .id();

        let new = app
            .world_mut()
            .run_system_once(
                move |mut tree: PaneTree,
                      children: Query<&Children, With<Pane>>,
                      stacks: Query<Entity, With<Stack>>| {
                    let existing_tabs: Vec<Entity> = children
                        .get(active)
                        .map(|children| {
                            children
                                .iter()
                                .filter(|&entity| stacks.contains(entity))
                                .collect()
                        })
                        .unwrap_or_default();
                    tree.split_leaf(active, PaneSplitDirection::Row, &existing_tabs, true, false)
                },
            )
            .unwrap();

        assert!(app.world().get::<PaneSplit>(active).is_some());
        assert_ne!(app.world().get::<ChildOf>(existing).unwrap().get(), active);
        assert!(app.world().get::<PaneSplit>(new).is_none());
    }

    #[test]
    fn split_or_extend_batched_runs_make_no_empty_panes() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt::now()))
            .id();
        let anchor = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt::now(), ChildOf(tab)))
            .id();
        let existing_stack = app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(anchor)))
            .id();

        let (first, second) = app
            .world_mut()
            .run_system_once(move |mut tree: PaneTree| {
                let existing = [existing_stack];
                let first = tree.split_or_extend(
                    anchor,
                    PaneSplitDirection::Row,
                    &existing,
                    false,
                    false,
                    false,
                );
                let second = tree.split_or_extend(
                    anchor,
                    PaneSplitDirection::Row,
                    &existing,
                    false,
                    true,
                    false,
                );
                (first, second)
            })
            .unwrap();

        let children: Vec<Entity> = app
            .world()
            .get::<Children>(anchor)
            .unwrap()
            .iter()
            .collect();
        assert_eq!(children.len(), 3);
        assert!(children.contains(&first));
        assert!(children.contains(&second));
        let stack_holders = children
            .iter()
            .filter(|&&child| {
                app.world().get::<Children>(child).is_some_and(|children| {
                    children
                        .iter()
                        .any(|entity| app.world().get::<Stack>(entity).is_some())
                })
            })
            .count();
        assert_eq!(stack_holders, 1);
        let empty_leaves = children
            .iter()
            .filter(|&&child| {
                app.world()
                    .get::<Children>(child)
                    .map(|children| children.iter().count())
                    .unwrap_or(0)
                    == 0
            })
            .count();
        assert_eq!(empty_leaves, 2);
    }

    #[test]
    fn default_split_divides_pane_area_equally_excluding_side_sheet() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, FlexPlugin));
        let root = app
            .world_mut()
            .spawn((
                LayoutContext {
                    physical_size: Vec2::new(1440.0, 900.0),
                    scale_factor: 1.0,
                },
                Transform::default(),
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(crate::event::SIDE_SHEET_GAP_PX),
                    ..default()
                },
            ))
            .id();
        app.world_mut().spawn((
            Transform::default(),
            Node {
                width: Val::Px(280.0),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(root),
        ));
        let pane_area = app
            .world_mut()
            .spawn((
                Transform::default(),
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    ..default()
                },
                ChildOf(root),
            ))
            .id();
        let tab = app
            .world_mut()
            .spawn((Tab::bundle(), LastActivatedAt::now(), ChildOf(pane_area)))
            .id();
        let split_root = app
            .world_mut()
            .spawn((
                PaneSplit::bundle(PaneSplitDirection::Row),
                LastActivatedAt::now(),
                ChildOf(tab),
            ))
            .id();
        let left = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt::now(),
                ChildOf(split_root),
            ))
            .id();
        let right = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt::now(),
                ChildOf(split_root),
            ))
            .id();

        app.update();

        let area_rect = *app.world().get::<ComputedNode>(pane_area).unwrap();
        let left_rect = *app.world().get::<ComputedNode>(left).unwrap();
        let right_rect = *app.world().get::<ComputedNode>(right).unwrap();
        let expected_area = 1440.0 - 280.0 - crate::event::SIDE_SHEET_GAP_PX;
        let expected_half = (expected_area - crate::event::PANE_GAP_PX) * 0.5;
        let left_right = NodeRect::from(left_rect).max().x;
        let right_left = NodeRect::from(right_rect).min().x;
        assert!(
            ((right_left - left_right) - crate::event::PANE_GAP_PX).abs() <= 1.0,
            "left_right={left_right} right_left={right_left} expected_gap={}",
            crate::event::PANE_GAP_PX
        );
        assert_eq!(
            crate::settings::PaneSettings::default().gap,
            crate::event::PANE_GAP_PX
        );
        assert!(
            (area_rect.size.x - expected_area).abs() <= 1.0,
            "area={:?} expected_area={expected_area}",
            area_rect.size
        );
        assert!(
            (left_rect.size.x - right_rect.size.x).abs() <= 1.0,
            "left={:?} right={:?}",
            left_rect.size,
            right_rect.size
        );
        assert!(
            (left_rect.size.x - expected_half).abs() <= 1.0,
            "area={:?} left={:?} right={:?} expected={expected_half}",
            area_rect.size,
            left_rect.size,
            right_rect.size
        );

        let (nested_a, nested_b) = app
            .world_mut()
            .run_system_once(move |mut tree: PaneTree| {
                tree.spawn_split(right, PaneSplitDirection::Row, &[], true, false)
            })
            .unwrap();
        app.update();

        let left_after = *app.world().get::<ComputedNode>(left).unwrap();
        let right_after = *app.world().get::<ComputedNode>(right).unwrap();
        let nested_a_rect = *app.world().get::<ComputedNode>(nested_a).unwrap();
        let nested_b_rect = *app.world().get::<ComputedNode>(nested_b).unwrap();
        assert!(
            (left_after.size.x - right_after.size.x).abs() <= 1.0,
            "left_after={:?} right_after={:?}",
            left_after.size,
            right_after.size
        );
        assert!(
            (left_after.size.x - expected_half).abs() <= 1.0,
            "area={:?} left_after={:?} right_after={:?} expected={expected_half}",
            area_rect.size,
            left_after.size,
            right_after.size
        );
        assert!(
            (nested_a_rect.size.x - nested_b_rect.size.x).abs() <= 1.0,
            "nested_a={:?} nested_b={:?}",
            nested_a_rect.size,
            nested_b_rect.size
        );
    }
}
