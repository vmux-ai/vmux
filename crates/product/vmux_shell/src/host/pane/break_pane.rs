use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use vmux_ecs::CreatedAt;
use vmux_ecs::LastActivatedAt;
use vmux_flex::prelude::*;
use vmux_manifest::command::CommandMessagePlugin;

use crate::host::command::LayoutRequestSet;
use crate::space::Space;
#[cfg(test)]
use crate::stack::StackBundle;
use crate::stack::{ActiveTabParam, LayoutFocus, Stack};
use crate::tab::{Tab, TabBundle};

#[cfg(test)]
use super::PaneSplitBundle;
use super::{ArrangementSet, Pane, PaneHierarchy, PaneSize, PaneSplit, Zoomed};

pub(super) struct BreakPanePlugin;

impl Plugin for BreakPanePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[BreakPaneRequest::COMMAND_MESSAGE],
        })
        .add_message::<BreakPaneRequest>()
        .add_systems(
            Update,
            extract
                .in_set(LayoutRequestSet::Handle)
                .in_set(ArrangementSet),
        );
    }
}

#[vmux_manifest::command::command("break_pane")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakPaneRequest;

#[derive(SystemParam)]
pub(super) struct PaneDetacher<'w, 's> {
    pub(super) panes: PaneHierarchy<'w, 's>,
    pub(super) stacks: Query<'w, 's, Entity, With<Stack>>,
    pub(super) splits: Query<'w, 's, &'static PaneSplit>,
    pub(super) pane_sizes: Query<'w, 's, &'static PaneSize>,
    pub(super) parents: Query<'w, 's, &'static ChildOf>,
    pub(super) nodes: Query<'w, 's, &'static mut Node, With<Pane>>,
    pub(super) settings: Query<'w, 's, &'static crate::settings::LayoutSettings>,
    pub(super) commands: Commands<'w, 's>,
}

impl PaneDetacher<'_, '_> {
    pub(super) fn first_stack(&self, pane: Entity) -> Option<Entity> {
        self.panes
            .children(pane)?
            .iter()
            .find(|&entity| self.stacks.contains(entity))
    }

    pub(super) fn detach_from_split(&mut self, pane: Entity) -> bool {
        let Ok(parent) = self.parents.get(pane).map(Relationship::get) else {
            return false;
        };
        if !self.splits.contains(parent) {
            return false;
        }
        let Some(children) = self.panes.children(parent) else {
            return false;
        };
        let siblings: Vec<Entity> = children
            .iter()
            .filter(|&entity| {
                entity != pane && (self.panes.is_leaf(entity) || self.splits.contains(entity))
            })
            .collect();
        if siblings.len() >= 2 {
            return true;
        }
        let Some(sibling) = siblings.into_iter().next() else {
            return false;
        };
        let sibling_children: Vec<Entity> = self
            .panes
            .children(sibling)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for &child in &sibling_children {
            self.commands.entity(child).insert(ChildOf(parent));
        }
        if let Ok(split) = self.splits.get(sibling) {
            let direction = split.direction;
            let gap = self
                .settings
                .iter()
                .next()
                .map_or(crate::event::PANE_GAP_PX, |s| s.pane.gap);
            self.commands.entity(sibling).remove::<ChildOf>();
            self.commands.entity(sibling).despawn();
            self.commands.entity(parent).insert(PaneSplit { direction });
            if let Ok(mut node) = self.nodes.get_mut(parent) {
                node.flex_direction = Direction::from(direction);
                let _ = crate::pane::PaneSplitGapsApplied::from((direction, &mut *node, gap));
            }
        } else {
            let flex_grow = self
                .pane_sizes
                .get(parent)
                .map(|size| size.flex_grow)
                .unwrap_or(1.0);
            self.commands.entity(parent).remove::<PaneSplit>();
            self.commands.entity(parent).insert(Node {
                flex_grow,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            });
            self.commands.entity(sibling).despawn();
        }
        true
    }
}

fn extract(
    mut requests: PopulatedMessageReader<BreakPaneRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    tabs: Query<&Tab, Without<crate::presentation::Retiring>>,
    spaces: Query<(), With<Space>>,
    mut detacher: PaneDetacher,
) {
    for _ in requests.read() {
        let Some(source_tab) = active_tab.get() else {
            continue;
        };
        let leaves = focus.leaves(source_tab);
        if leaves.len() <= 1 {
            continue;
        }
        let Some(pane) = focus.pane(source_tab) else {
            continue;
        };
        let Ok(space) = detacher.parents.get(source_tab).map(Relationship::get) else {
            continue;
        };
        if !spaces.contains(space) {
            continue;
        }
        if !detacher.detach_from_split(pane) {
            continue;
        }
        let startup_dir = tabs
            .get(source_tab)
            .ok()
            .and_then(|tab| tab.startup_dir.clone());
        let name = format!("Tab {}", tabs.iter().count() + 1);
        let new_tab = detacher
            .commands
            .spawn((
                TabBundle::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(space),
            ))
            .id();
        detacher
            .commands
            .entity(new_tab)
            .insert(Tab { name, startup_dir });
        detacher.commands.entity(source_tab).remove::<Zoomed>();
        detacher.commands.entity(pane).insert((
            ChildOf(new_tab),
            PaneSize { flex_grow: 1.0 },
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            },
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ));
        let active_stack = focus
            .stack(pane)
            .or_else(|| detacher.first_stack(pane))
            .unwrap_or(pane);
        detacher.commands.trigger(vmux_ecs::ActivateRequest {
            entity: active_stack,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::{PaneBundle, PaneSplitDirection};
    use vmux_ecs::Active;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            BreakPanePlugin,
        ));
        app
    }

    #[test]
    fn break_pane_extracts_focused_pane_into_new_tab_and_collapses_source_split() {
        let mut app = test_app();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();
        let split = app
            .world_mut()
            .spawn((
                PaneSplitBundle::from(PaneSplitDirection::Row),
                LastActivatedAt(1),
                ChildOf(tab),
            ))
            .id();
        let left = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(1), ChildOf(split)))
            .id();
        let right = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(5), ChildOf(split)))
            .id();
        let stack_left = app
            .world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(left)))
            .id();
        let stack_right = app
            .world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(5), ChildOf(right)))
            .id();

        app.world_mut().write_message(BreakPaneRequest);
        app.update();

        let tabs: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, With<Tab>>()
            .iter(app.world())
            .collect();
        assert_eq!(tabs.len(), 2);
        let new_tab = tabs.into_iter().find(|&e| e != tab).unwrap();
        assert_eq!(app.world().get::<ChildOf>(new_tab).unwrap().parent(), space);
        assert_eq!(app.world().get::<ChildOf>(right).unwrap().parent(), new_tab);
        assert_eq!(
            app.world().get::<ChildOf>(stack_right).unwrap().parent(),
            right
        );
        assert!(app.world().get::<PaneSplit>(split).is_none());
        assert_eq!(
            app.world().get::<ChildOf>(stack_left).unwrap().parent(),
            split
        );
    }

    #[test]
    fn break_pane_on_sole_pane_is_noop() {
        let mut app = test_app();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();
        let pane = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(1), ChildOf(tab)))
            .id();
        app.world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(pane)));

        app.world_mut().write_message(BreakPaneRequest);
        app.update();

        let tab_count = app
            .world_mut()
            .query_filtered::<Entity, With<Tab>>()
            .iter(app.world())
            .count();
        assert_eq!(tab_count, 1);
        assert_eq!(app.world().get::<ChildOf>(pane).unwrap().parent(), tab);
    }
}
