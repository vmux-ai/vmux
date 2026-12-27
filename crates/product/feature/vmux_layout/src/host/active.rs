use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_ecs::Active;
use vmux_ecs::LastActivatedAt;

use crate::pane::{LeafPane, Pane, PaneSplit};
use crate::presentation::Retiring;
use crate::space::Space;
use crate::stack::{LiveStack, Stack};
use crate::tab::{LiveTab, Tab};

use super::command::LayoutRequestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ActiveSystemSet {
    Descendants,
    Space,
}

pub(crate) struct ActivePlugin;

impl Plugin for ActivePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            ensure_space
                .in_set(ActiveSystemSet::Space)
                .after(crate::window::WindowFocusSet)
                .run_if(space_selection_changed),
        )
        .add_systems(
            Update,
            (clear_retiring, ensure_tab, ensure_stack, ensure_branch)
                .chain()
                .in_set(ActiveSystemSet::Descendants)
                .after(LayoutRequestSet::Handle)
                .after(crate::window::TabLayoutSpawnSet)
                .run_if(descendant_selection_changed),
        );
    }
}

fn space_selection_changed(
    spaces: Query<
        (),
        (
            With<Space>,
            Or<(Added<Space>, Changed<LastActivatedAt>, Changed<Active>)>,
        ),
    >,
    mains: Query<(), (With<crate::window::Main>, Changed<Children>)>,
    all_spaces: Query<(), With<Space>>,
    mut removed_active: RemovedComponents<Active>,
    mut removed_activated_at: RemovedComponents<LastActivatedAt>,
) -> bool {
    !spaces.is_empty()
        || !mains.is_empty()
        || removed_active
            .read()
            .any(|entity| all_spaces.contains(entity))
        || removed_activated_at
            .read()
            .any(|entity| all_spaces.contains(entity))
}

fn descendant_selection_changed(
    descendants: Query<
        (),
        (
            Or<(With<Tab>, With<Stack>, With<Pane>)>,
            Or<(
                Added<Tab>,
                Added<Stack>,
                Added<Pane>,
                Changed<LastActivatedAt>,
                Changed<Active>,
                Changed<Retiring>,
            )>,
        ),
    >,
    containers: Query<
        (),
        (
            Or<(With<Space>, With<Pane>, With<PaneSplit>)>,
            Changed<Children>,
        ),
    >,
    all_descendants: Query<(), Or<(With<Tab>, With<Stack>, With<Pane>)>>,
    mut removed_active: RemovedComponents<Active>,
    mut removed_activated_at: RemovedComponents<LastActivatedAt>,
) -> bool {
    !descendants.is_empty()
        || !containers.is_empty()
        || removed_active
            .read()
            .any(|entity| all_descendants.contains(entity))
        || removed_activated_at
            .read()
            .any(|entity| all_descendants.contains(entity))
}

fn clear_retiring(
    selected: Populated<Entity, (With<Retiring>, With<Active>, Or<(With<Tab>, With<Stack>)>)>,
    mut commands: Commands,
) {
    for entity in &selected {
        commands.entity(entity).remove::<Active>();
    }
}

fn ensure_space(
    mains: Populated<&Children, With<crate::window::Main>>,
    spaces: Populated<(Entity, Option<&LastActivatedAt>, Has<Active>), With<Space>>,
    mut commands: Commands,
) {
    for children in &mains {
        let mut entries = Vec::new();
        for child in children.iter() {
            if let Ok((entity, ts, active)) = spaces.get(child) {
                entries.push((entity, ts.map(|t| t.0).unwrap_or(0), active));
            }
        }
        let Some(&(target, _, _)) = entries.iter().max_by_key(|(_, ts, _)| *ts) else {
            continue;
        };
        for (entity, _, active) in entries {
            if entity == target && !active {
                commands.entity(entity).insert(Active);
            } else if entity != target && active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

fn ensure_tab(
    spaces: Populated<&Children, With<Space>>,
    tabs: Populated<(&LastActivatedAt, Has<Active>), LiveTab>,
    mut commands: Commands,
) {
    for children in &spaces {
        let mut entries = Vec::new();
        for child in children.iter() {
            if let Ok((ts, active)) = tabs.get(child) {
                entries.push((child, ts.0, active));
            }
        }
        let Some(&(target, _, _)) = entries.iter().max_by_key(|(_, ts, _)| *ts) else {
            continue;
        };
        for (entity, _, active) in entries {
            if entity == target && !active {
                commands.entity(entity).insert(Active);
            } else if entity != target && active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

fn ensure_stack(
    leaves: Populated<&Children, LeafPane>,
    stacks: Populated<(&LastActivatedAt, Has<Active>), LiveStack>,
    mut commands: Commands,
) {
    for children in &leaves {
        let mut entries = Vec::new();
        for child in children.iter() {
            if let Ok((ts, active)) = stacks.get(child) {
                entries.push((child, ts.0, active));
            }
        }
        let Some(&(target, _, _)) = entries.iter().max_by_key(|(_, ts, _)| *ts) else {
            continue;
        };
        for (entity, _, active) in entries {
            if entity == target && !active {
                commands.entity(entity).insert(Active);
            } else if entity != target && active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

fn ensure_branch(
    splits: Populated<&Children, With<PaneSplit>>,
    branches: Populated<(Option<&LastActivatedAt>, Has<Active>), With<Pane>>,
    mut commands: Commands,
) {
    for children in &splits {
        let mut entries = Vec::new();
        for child in children.iter() {
            if let Ok((ts, active)) = branches.get(child) {
                entries.push((child, ts.map(|t| t.0).unwrap_or(0), active));
            }
        }
        let Some(&(target, _, _)) = entries.iter().max_by_key(|(_, ts, _)| *ts) else {
            continue;
        };
        for (entity, _, active) in entries {
            if entity == target && !active {
                commands.entity(entity).insert(Active);
            } else if entity != target && active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_active_tab_marks_max_last_activated_child() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, ensure_tab);
        let space = app.world_mut().spawn(Space).id();
        let older = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
            .id();
        let newer = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(5), ChildOf(space)))
            .id();
        app.update();
        assert!(app.world().entity(newer).contains::<Active>());
        assert!(!app.world().entity(older).contains::<Active>());
        let active_count = app
            .world_mut()
            .query_filtered::<Entity, (With<Tab>, With<Active>)>()
            .iter(app.world())
            .count();
        assert_eq!(active_count, 1);
    }

    #[test]
    fn ensure_active_tab_moves_active_off_stale_child() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, ensure_tab);
        let space = app.world_mut().spawn(Space).id();
        let stale = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(1), Active, ChildOf(space)))
            .id();
        let newer = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(5), ChildOf(space)))
            .id();
        app.update();
        assert!(app.world().entity(newer).contains::<Active>());
        assert!(!app.world().entity(stale).contains::<Active>());
    }

    #[test]
    fn ensure_active_space_marks_max_last_activated_space() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, ensure_space);
        let main = app.world_mut().spawn(crate::window::Main).id();
        let older = app
            .world_mut()
            .spawn((Space, LastActivatedAt(1), ChildOf(main)))
            .id();
        let newer = app
            .world_mut()
            .spawn((Space, LastActivatedAt(9), ChildOf(main)))
            .id();
        app.update();
        assert!(app.world().entity(newer).contains::<Active>());
        assert!(!app.world().entity(older).contains::<Active>());
    }

    #[test]
    fn ensure_active_space_keeps_one_active_space_per_window() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, ensure_space);
        let first_main = app.world_mut().spawn(crate::window::Main).id();
        let second_main = app.world_mut().spawn(crate::window::Main).id();
        let first = app
            .world_mut()
            .spawn((Space, LastActivatedAt(2), ChildOf(first_main)))
            .id();
        let second = app
            .world_mut()
            .spawn((Space, LastActivatedAt(1), ChildOf(second_main)))
            .id();

        app.update();

        assert!(app.world().entity(first).contains::<Active>());
        assert!(app.world().entity(second).contains::<Active>());
    }
}
