use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

use crate::host::command::LayoutRequestSet;
use crate::stack::{ActiveTabParam, LayoutFocus};
use crate::tab::{Tab, TabHierarchy};

use super::break_pane::PaneDetacher;
use super::{ArrangementSet, Pane, PaneSize, PaneSplit, PaneSplitDirection, PaneStacks, Zoomed};

pub(super) struct JoinPanePlugin;

impl Plugin for JoinPanePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<JoinPaneRequest>()
            .add_message::<MovePaneRequest>()
            .add_systems(
                Update,
                apply
                    .in_set(LayoutRequestSet::Handle)
                    .in_set(ArrangementSet),
            );
    }
}

#[vmux_command::command("join_pane")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct JoinPaneRequest {
    pub target_tab: Option<String>,
    pub direction: Option<String>,
}

#[vmux_command::command("move_pane")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MovePaneRequest {
    pub target_tab: Option<String>,
    pub direction: Option<String>,
}

struct JoinDirectionSpec<'a>(Option<&'a str>);

impl JoinDirectionSpec<'_> {
    fn resolve(self) -> PaneSplitDirection {
        match self
            .0
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("column" | "vertical" | "v" | "bottom" | "top") => PaneSplitDirection::Column,
            _ => PaneSplitDirection::Row,
        }
    }
}

#[derive(SystemParam)]
struct TabTargetResolver<'w, 's> {
    tabs: Query<
        'w,
        's,
        (&'static Tab, &'static LastActivatedAt),
        Without<crate::presentation::Retiring>,
    >,
}

impl TabTargetResolver<'_, '_> {
    fn resolve(
        &self,
        source_tab: Entity,
        requested: Option<&str>,
        siblings: &[Entity],
    ) -> Option<Entity> {
        if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(bits) = raw.parse::<u64>()
                && let Some(entity) = Entity::try_from_bits(bits)
                && siblings.contains(&entity)
            {
                return Some(entity);
            }
            if let Ok(index) = raw.parse::<usize>()
                && index >= 1
                && index <= siblings.len()
            {
                return Some(siblings[index - 1]);
            }
            let lower = raw.to_ascii_lowercase();
            return siblings.iter().copied().find(|&entity| {
                self.tabs
                    .get(entity)
                    .is_ok_and(|(tab, _)| tab.name.to_ascii_lowercase() == lower)
            });
        }
        siblings
            .iter()
            .copied()
            .filter(|&entity| entity != source_tab)
            .max_by_key(|&entity| self.tabs.get(entity).map(|(_, ts)| ts.0).unwrap_or(0))
    }
}

#[derive(SystemParam)]
struct PaneJoiner<'w, 's> {
    detacher: PaneDetacher<'w, 's>,
}

impl PaneJoiner<'_, '_> {
    fn insert_into_target(
        &mut self,
        source_pane: Entity,
        target_leaf: Entity,
        direction: PaneSplitDirection,
    ) {
        let Ok(target_parent) = self
            .detacher
            .parents
            .get(target_leaf)
            .map(Relationship::get)
        else {
            return;
        };
        let leaf_node = Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Stretch,
            ..default()
        };
        if self
            .detacher
            .splits
            .get(target_parent)
            .is_ok_and(|split| split.direction == direction)
        {
            self.detacher.commands.entity(source_pane).insert((
                ChildOf(target_parent),
                PaneSize { flex_grow: 1.0 },
                leaf_node,
            ));
            return;
        }
        let preserved_grow = self
            .detacher
            .pane_sizes
            .get(target_leaf)
            .map(|s| s.flex_grow)
            .unwrap_or(1.0);
        let gap = self
            .detacher
            .settings
            .as_deref()
            .map_or(crate::event::PANE_GAP_PX, |s| s.pane.gap);
        let mut split_node =
            crate::geometry::PaneSplitOps(&PaneSplit { direction }).split_node(preserved_grow, gap);
        split_node.min_height = Val::Px(0.0);
        let new_split = self
            .detacher
            .commands
            .spawn((
                Pane,
                PaneSplit { direction },
                PaneSize {
                    flex_grow: preserved_grow,
                },
                Transform::default(),
                Visibility::default(),
                split_node,
                LastActivatedAt::now(),
                ChildOf(target_parent),
            ))
            .id();
        self.detacher.commands.entity(target_leaf).insert((
            ChildOf(new_split),
            PaneSize { flex_grow: 1.0 },
            leaf_node.clone(),
        ));
        self.detacher.commands.entity(source_pane).insert((
            ChildOf(new_split),
            PaneSize { flex_grow: 1.0 },
            leaf_node,
        ));
    }
}

fn apply(
    mut joins: MessageReader<JoinPaneRequest>,
    mut moves: MessageReader<MovePaneRequest>,
    active_tab: ActiveTabParam,
    tab_hierarchy: TabHierarchy,
    focus: LayoutFocus,
    pane_stacks: PaneStacks,
    targets: TabTargetResolver,
    mut joiner: PaneJoiner,
) {
    let pending: Vec<(Option<String>, Option<String>)> = joins
        .read()
        .map(|r| (r.target_tab.clone(), r.direction.clone()))
        .chain(
            moves
                .read()
                .map(|r| (r.target_tab.clone(), r.direction.clone())),
        )
        .collect();
    for (target_spec, direction_spec) in pending {
        let Some(source_tab) = active_tab.get() else {
            continue;
        };
        let Some(source_pane) = focus.pane(source_tab) else {
            continue;
        };
        let siblings = tab_hierarchy.siblings(source_tab);
        let Some(target_tab) = targets.resolve(source_tab, target_spec.as_deref(), &siblings)
        else {
            continue;
        };
        if target_tab == source_tab {
            continue;
        }
        let Some(target_leaf) = focus.pane(target_tab) else {
            continue;
        };
        if target_leaf == source_pane {
            continue;
        }
        let direction = JoinDirectionSpec(direction_spec.as_deref()).resolve();
        let sole_in_source = focus.leaves(source_tab).len() <= 1;
        if !sole_in_source && !joiner.detacher.detach_from_split(source_pane) {
            continue;
        }
        joiner.insert_into_target(source_pane, target_leaf, direction);
        joiner
            .detacher
            .commands
            .entity(source_tab)
            .remove::<Zoomed>();
        joiner
            .detacher
            .commands
            .entity(target_tab)
            .remove::<Zoomed>();
        if sole_in_source {
            joiner.detacher.commands.entity(source_tab).despawn();
        }
        joiner
            .detacher
            .commands
            .entity(target_tab)
            .insert(LastActivatedAt::now());
        joiner
            .detacher
            .commands
            .entity(source_pane)
            .insert(LastActivatedAt::now());
        let active_stack = focus
            .stack(source_pane)
            .or_else(|| pane_stacks.first(source_pane))
            .unwrap_or(source_pane);
        joiner.detacher.commands.trigger(vmux_ecs::ActivateRequest {
            entity: active_stack,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Space;
    use crate::stack::Stack;
    use vmux_ecs::Active;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, JoinPanePlugin));
        app
    }

    #[test]
    fn join_pane_moves_pane_into_target_tab_split_and_removes_empty_source_tab() {
        let mut app = test_app();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab_a = app
            .world_mut()
            .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(space)))
            .id();
        let pane_a = app
            .world_mut()
            .spawn((Pane::bundle(), LastActivatedAt(1), ChildOf(tab_a)))
            .id();
        app.world_mut()
            .spawn((Stack::bundle(), LastActivatedAt(1), ChildOf(pane_a)));

        let tab_b = app
            .world_mut()
            .spawn((Tab::bundle(), Active, LastActivatedAt(10), ChildOf(space)))
            .id();
        let pane_b = app
            .world_mut()
            .spawn((Pane::bundle(), LastActivatedAt(10), ChildOf(tab_b)))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt(10), ChildOf(pane_b)))
            .id();

        app.world_mut().write_message(JoinPaneRequest {
            target_tab: Some(tab_a.to_bits().to_string()),
            direction: Some("column".into()),
        });
        app.update();

        assert!(app.world().get::<Tab>(tab_b).is_none());
        let parent_a = app.world().get::<ChildOf>(pane_a).unwrap().parent();
        let parent_b = app.world().get::<ChildOf>(pane_b).unwrap().parent();
        assert_eq!(parent_a, parent_b);
        assert_eq!(
            app.world().get::<PaneSplit>(parent_a).unwrap().direction,
            PaneSplitDirection::Column
        );
        assert_eq!(
            app.world().get::<ChildOf>(parent_a).unwrap().parent(),
            tab_a
        );
        assert_eq!(
            app.world().get::<ChildOf>(stack_b).unwrap().parent(),
            pane_b
        );
    }

    #[test]
    fn join_pane_rejects_self_join_cleanly() {
        let mut app = test_app();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab_a = app
            .world_mut()
            .spawn((Tab::bundle(), Active, LastActivatedAt(10), ChildOf(space)))
            .id();
        let pane_a = app
            .world_mut()
            .spawn((Pane::bundle(), LastActivatedAt(10), ChildOf(tab_a)))
            .id();
        app.world_mut()
            .spawn((Stack::bundle(), LastActivatedAt(10), ChildOf(pane_a)));

        app.world_mut().write_message(JoinPaneRequest {
            target_tab: Some(tab_a.to_bits().to_string()),
            direction: None,
        });
        app.update();

        assert!(app.world().get::<Tab>(tab_a).is_some());
        assert_eq!(app.world().get::<ChildOf>(pane_a).unwrap().parent(), tab_a);
    }
}
