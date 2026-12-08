pub use crate::{Hierarchy as PaneHierarchy, Pane, PaneSplit, PaneSplitDirection};
use bevy::ecs::system::Commands;
use bevy::ecs::system::SystemParam;
use bevy::prelude::Changed;
use bevy::prelude::*;
use moonshine_save::prelude::*;
use vmux_ecs::store::StoreAppExt;
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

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
            .register_required_components::<PaneSplit, Save>()
            .register_stored::<Pane>()
            .register_stored::<PaneSplit>()
            .register_type::<PaneSplitDirection>()
            .add_systems(PostUpdate, sync_direction);
    }
}

#[derive(SystemParam)]
pub struct PaneTree<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
}

impl PaneTree<'_, '_> {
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
                    .spawn((Pane::bundle(), activity, entrance))
                    .id();
                self.commands.entity(anchor).insert_children(0, &[pane]);
                return pane;
            }
            return self
                .commands
                .spawn((Pane::bundle(), activity, entrance, ChildOf(anchor)))
                .id();
        }
        self.split_leaf(anchor, direction, existing_tabs, activate_new, before)
    }

    pub(crate) fn spawn_split(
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
        let (existing, new) = if before {
            let new = self
                .commands
                .spawn((Pane::bundle(), new_activity, entrance, ChildOf(active)))
                .id();
            let existing = self
                .commands
                .spawn((Pane::bundle(), existing_activity, ChildOf(active)))
                .id();
            (existing, new)
        } else {
            let existing = self
                .commands
                .spawn((Pane::bundle(), existing_activity, ChildOf(active)))
                .id();
            let new = self
                .commands
                .spawn((Pane::bundle(), new_activity, entrance, ChildOf(active)))
                .id();
            (existing, new)
        };
        for tab in existing_tabs {
            self.commands.entity(*tab).insert(ChildOf(existing));
        }
        self.commands
            .entity(active)
            .insert(Pane::split_bundle(direction));
        (existing, new)
    }
}

fn sync_direction(
    settings: Option<Res<crate::settings::LayoutSettings>>,
    mut panes: Query<(&PaneSplit, &mut Node), Changed<PaneSplit>>,
) {
    let gap = settings
        .as_deref()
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
            .spawn((Pane::bundle(), LastActivatedAt::now()))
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
            .spawn((Pane::bundle(), LastActivatedAt::now(), ChildOf(tab)))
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
}
