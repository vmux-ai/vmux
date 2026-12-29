use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_transform::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_feature::command::CommandMessagePlugin;
use vmux_flex::prelude::*;

use crate::host::command::LayoutRequestSet;
use crate::stack::{ActiveTabParam, LayoutFocus};
#[cfg(test)]
use crate::tab::TabBundle;
use crate::tab::{Tab, TabHierarchy};

use super::break_pane::PaneDetacher;
use super::{ArrangementSet, Pane, PaneSize, PaneSplit, PaneSplitDirection, Zoomed};

pub(super) struct JoinPanePlugin;

impl Plugin for JoinPanePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                JoinPaneRequest::COMMAND_MESSAGE,
                MovePaneRequest::COMMAND_MESSAGE,
            ],
        })
        .add_message::<JoinPaneRequest>()
        .add_message::<MovePaneRequest>()
        .add_systems(
            Update,
            apply
                .in_set(LayoutRequestSet::Handle)
                .in_set(ArrangementSet),
        );
    }
}

#[vmux_feature::command::command("join_pane")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct JoinPaneRequest {
    pub target_tab: Option<String>,
    pub direction: Option<String>,
}

#[vmux_feature::command::command("move_pane")]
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

struct InsertJoinedPane {
    source_pane: Entity,
    target_leaf: Entity,
    direction: PaneSplitDirection,
    gap: f32,
}

impl Command for InsertJoinedPane {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(target_parent) = world
            .get::<ChildOf>(self.target_leaf)
            .map(Relationship::get)
        else {
            return;
        };
        let leaf_node = Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Stretch,
            ..Default::default()
        };
        if world
            .get::<PaneSplit>(target_parent)
            .is_some_and(|split| split.direction == self.direction)
        {
            if let Ok(mut entity) = world.get_entity_mut(self.source_pane) {
                entity.insert((
                    ChildOf(target_parent),
                    PaneSize { flex_grow: 1.0 },
                    leaf_node,
                ));
            }
            return;
        }
        let preserved_grow = world
            .get::<PaneSize>(self.target_leaf)
            .map_or(1.0, |s| s.flex_grow);
        let mut split_node =
            super::PaneSplitNode::from((self.direction, preserved_grow, self.gap)).0;
        split_node.min_height = Val::Px(0.0);
        let new_split = world
            .spawn((
                Pane,
                PaneSplit {
                    direction: self.direction,
                },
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
        for pane in [self.target_leaf, self.source_pane] {
            if let Ok(mut entity) = world.get_entity_mut(pane) {
                entity.insert((
                    ChildOf(new_split),
                    PaneSize { flex_grow: 1.0 },
                    leaf_node.clone(),
                ));
            }
        }
    }
}

fn apply(
    mut joins: MessageReader<JoinPaneRequest>,
    mut moves: MessageReader<MovePaneRequest>,
    active_tab: ActiveTabParam,
    tab_hierarchy: TabHierarchy,
    focus: LayoutFocus,
    tabs: Query<(&Tab, &LastActivatedAt), Without<crate::presentation::Retiring>>,
    mut detacher: PaneDetacher,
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
        let target_tab = if let Some(raw) = target_spec
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(entity) = raw
                .parse::<u64>()
                .ok()
                .and_then(Entity::try_from_bits)
                .filter(|entity| siblings.contains(entity))
            {
                Some(entity)
            } else if let Ok(index) = raw.parse::<usize>()
                && (1..=siblings.len()).contains(&index)
            {
                Some(siblings[index - 1])
            } else {
                let lower = raw.to_ascii_lowercase();
                siblings.iter().copied().find(|&entity| {
                    tabs.get(entity)
                        .is_ok_and(|(tab, _)| tab.name.to_ascii_lowercase() == lower)
                })
            }
        } else {
            siblings
                .iter()
                .copied()
                .filter(|&entity| entity != source_tab)
                .max_by_key(|&entity| tabs.get(entity).map(|(_, ts)| ts.0).unwrap_or(0))
        };
        let Some(target_tab) = target_tab else {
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
        if !sole_in_source && !detacher.detach_from_split(source_pane) {
            continue;
        }
        let gap = detacher
            .settings
            .iter()
            .next()
            .map_or(crate::event::PANE_GAP_PX, |s| s.pane.gap);
        detacher.commands.queue(InsertJoinedPane {
            source_pane,
            target_leaf,
            direction,
            gap,
        });
        detacher.commands.entity(source_tab).remove::<Zoomed>();
        detacher.commands.entity(target_tab).remove::<Zoomed>();
        if sole_in_source {
            detacher.commands.entity(source_tab).despawn();
        }
        detacher
            .commands
            .entity(target_tab)
            .insert(LastActivatedAt::now());
        detacher
            .commands
            .entity(source_pane)
            .insert(LastActivatedAt::now());
        let active_stack = focus
            .stack(source_pane)
            .or_else(|| detacher.first_stack(source_pane))
            .unwrap_or(source_pane);
        detacher.commands.trigger(vmux_ecs::ActivateRequest {
            entity: active_stack,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::PaneBundle;
    use crate::space::Space;
    use crate::stack::StackBundle;
    use vmux_ecs::Active;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            JoinPanePlugin,
        ));
        app
    }

    #[test]
    fn join_pane_moves_pane_into_target_tab_split_and_removes_empty_source_tab() {
        let mut app = test_app();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab_a = app
            .world_mut()
            .spawn((TabBundle::default(), LastActivatedAt(1), ChildOf(space)))
            .id();
        let pane_a = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(1), ChildOf(tab_a)))
            .id();
        app.world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(pane_a)));

        let tab_b = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(10),
                ChildOf(space),
            ))
            .id();
        let pane_b = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(10), ChildOf(tab_b)))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(10), ChildOf(pane_b)))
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
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(10),
                ChildOf(space),
            ))
            .id();
        let pane_a = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(10), ChildOf(tab_a)))
            .id();
        app.world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(10), ChildOf(pane_a)));

        app.world_mut().write_message(JoinPaneRequest {
            target_tab: Some(tab_a.to_bits().to_string()),
            direction: None,
        });
        app.update();

        assert!(app.world().get::<Tab>(tab_a).is_some());
        assert_eq!(app.world().get::<ChildOf>(pane_a).unwrap().parent(), tab_a);
    }
}
