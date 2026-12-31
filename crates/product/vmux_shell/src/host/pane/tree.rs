pub use crate::{
    Hierarchy as PaneHierarchy, Pane, PaneBundle, PaneSplit, PaneSplitApplied, PaneSplitBundle,
    PaneSplitDirection, PaneSplitGapsApplied, PaneSplitNode,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_transform::prelude::*;
pub use vmux_contract::layout::SplitEntrance;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_flex::prelude::*;
use vmux_store::Save;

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

fn sync_direction(
    settings: Query<&crate::settings::LayoutSettings>,
    mut panes: Populated<(&PaneSplit, &mut Node), Changed<PaneSplit>>,
) {
    let gap = settings
        .iter()
        .next()
        .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap);
    for (split, mut node) in &mut panes {
        node.flex_direction = Direction::from(split.direction);
        let _ = PaneSplitGapsApplied::from((split.direction, &mut *node, gap));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        stack::{Stack, StackBundle},
        tab::{Tab, TabBundle},
    };
    use bevy_ecs::relationship::Relationship;
    use bevy_ecs::system::Commands;
    use bevy_ecs::system::RunSystemOnce;
    use bevy_math::prelude::*;
    use vmux_ecs::{LastActivatedAt, UnixMillis};

    fn spawn_split(
        commands: &mut Commands,
        active: Entity,
        existing_tabs: &[Entity],
        activate_new: bool,
    ) -> (Entity, Entity) {
        let now = LastActivatedAt(UnixMillis::now().0).0;
        let (existing_ts, new_ts) = if activate_new {
            (LastActivatedAt(now.saturating_sub(1)), LastActivatedAt(now))
        } else {
            (LastActivatedAt(now), LastActivatedAt(0))
        };
        let entrance = SplitEntrance {
            direction: PaneSplitDirection::Row,
            before: false,
        };
        let existing = commands
            .spawn((PaneBundle::default(), existing_ts, ChildOf(active)))
            .id();
        let new = commands
            .spawn((PaneBundle::default(), new_ts, entrance, ChildOf(active)))
            .id();
        for tab in existing_tabs {
            commands.entity(*tab).insert(ChildOf(existing));
        }
        commands
            .entity(active)
            .insert(PaneSplitBundle::from(PaneSplitDirection::Row));
        (existing, new)
    }

    #[test]
    fn split_leaf_into_two_reparents_tabs_and_splits() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        let active = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(UnixMillis::now().0)))
            .id();
        let existing = app
            .world_mut()
            .spawn((
                StackBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(active),
            ))
            .id();

        let new = app
            .world_mut()
            .run_system_once(
                move |mut commands: Commands,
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
                    spawn_split(&mut commands, active, &existing_tabs, true).1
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
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(UnixMillis::now().0)))
            .id();
        let anchor = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(tab),
            ))
            .id();
        let existing_stack = app
            .world_mut()
            .spawn((
                StackBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(anchor),
            ))
            .id();

        let (first, second) = app
            .world_mut()
            .run_system_once(move |mut commands: Commands| {
                let first = spawn_split(&mut commands, anchor, &[existing_stack], false).1;
                let second = commands
                    .spawn((
                        PaneBundle::default(),
                        LastActivatedAt(0),
                        SplitEntrance {
                            direction: PaneSplitDirection::Row,
                            before: false,
                        },
                        ChildOf(anchor),
                    ))
                    .id();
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
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FlexPlugin,
        ));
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
                    flex_direction: Direction::Row,
                    column_gap: Val::Px(crate::event::SIDE_SHEET_GAP_PX),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().spawn((
            Transform::default(),
            Node {
                width: Val::Px(280.0),
                flex_shrink: 0.0,
                ..Default::default()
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
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(pane_area),
            ))
            .id();
        let split_root = app
            .world_mut()
            .spawn((
                PaneSplitBundle::from(PaneSplitDirection::Row),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(tab),
            ))
            .id();
        let left = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
                ChildOf(split_root),
            ))
            .id();
        let right = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(UnixMillis::now().0),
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
            .run_system_once(move |mut commands: Commands| {
                spawn_split(&mut commands, right, &[], true)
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
