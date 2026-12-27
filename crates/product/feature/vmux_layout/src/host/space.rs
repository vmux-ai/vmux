use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_transform::prelude::*;
#[cfg(test)]
use bevy_window::Window;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::Active;
pub use vmux_ecs::layout::space::{
    CurrentSpace, EffectiveStartupDir, FocusedSpace, Space, SpaceBundle, SpaceHierarchy, SpaceId,
    SpaceOfPane, SpaceOfflineMode,
};
use vmux_flex::prelude::*;

impl Plugin for SpaceLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<Space, Transform>()
            .add_plugins((
                crate::active::ActivePlugin,
                WorkspaceStoredPlugin::<Space>::default(),
                WorkspaceStoredPlugin::<SpaceId>::default(),
            ))
            .configure_sets(
                Update,
                (
                    CurrentSpaceSet.in_set(vmux_ecs::LayoutSet::CurrentSpace),
                    EffectiveStartupSet.in_set(vmux_ecs::LayoutSet::EffectiveStartup),
                ),
            )
            .add_systems(
                Update,
                sync_current
                    .in_set(CurrentSpaceSet)
                    .after(crate::active::ActiveSystemSet::Space),
            )
            .add_systems(
                PostUpdate,
                sync_container_visibility.before(LayoutSystems::Layout),
            );
    }
}

pub struct SpaceLayoutPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CurrentSpaceSet;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct EffectiveStartupSet;

fn sync_current(
    spaces: Populated<(Entity, Has<Active>, Has<CurrentSpace>), With<Space>>,
    focused_window: crate::window::FocusedWindow,
    hierarchy: crate::window::WindowHierarchy,
    mut commands: Commands,
) {
    let focused = focused_window.entity().and_then(|focused| {
        spaces
            .iter()
            .filter(|(_, active, _)| *active)
            .map(|(entity, _, _)| entity)
            .find(|space| hierarchy.get(*space) == Some(focused))
    });
    let current = focused.or_else(|| {
        if spaces
            .iter()
            .any(|(space, _, _)| hierarchy.get(space).is_some())
        {
            return None;
        }
        spaces
            .iter()
            .find(|(_, active, _)| *active)
            .map(|(entity, _, _)| entity)
    });
    for (entity, _, selected) in &spaces {
        if current == Some(entity) && !selected {
            commands.entity(entity).insert(CurrentSpace);
        } else if current != Some(entity) && selected {
            commands.entity(entity).remove::<CurrentSpace>();
        }
    }
}

fn sync_container_visibility(
    mut spaces: Populated<(&mut Node, &mut Visibility, Has<Active>), With<Space>>,
) {
    for (mut node, mut vis, active) in &mut spaces {
        let target_display = if active { Display::Flex } else { Display::None };
        if node.display != target_display {
            node.display = target_display;
        }
        let target_vis = if active {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *vis != target_vis {
            *vis = target_vis;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_cef::prelude::HostWindow;

    use bevy_ecs::system::RunSystemOnce;

    fn active_space(app: &mut App, id: &str) -> Entity {
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let root = app
            .world_mut()
            .spawn((HostWindow(window), crate::window::WindowHost(window)))
            .id();
        let main = app
            .world_mut()
            .spawn((crate::window::Main, ChildOf(root)))
            .id();
        app.world_mut()
            .spawn((
                Space,
                SpaceId(id.to_string()),
                vmux_ecs::Active,
                ChildOf(main),
            ))
            .id()
    }

    #[test]
    fn current_space_tracks_active_space() {
        let mut app = App::new();
        app.add_systems(Update, sync_current);
        let space = active_space(&mut app, "default");
        app.update();
        assert!(app.world().get::<CurrentSpace>(space).is_some());
    }

    #[test]
    fn current_space_clears_when_no_space_is_active() {
        let mut app = App::new();
        app.add_systems(Update, sync_current);
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.update();
        assert!(app.world().get::<CurrentSpace>(space).is_none());
    }

    #[test]
    fn current_space_retains_its_typed_id() {
        let mut app = App::new();
        app.add_systems(Update, sync_current);
        let space = active_space(&mut app, "work");
        app.update();
        assert_eq!(
            app.world()
                .get::<SpaceId>(space)
                .filter(|_| app.world().get::<CurrentSpace>(space).is_some())
                .map(|id| id.0.as_str()),
            Some("work")
        );
    }

    #[test]
    fn space_of_walks_up_to_nearest_space() {
        let mut app = App::new();
        let space = app
            .world_mut()
            .spawn((Space, SpaceId("s".to_string())))
            .id();
        let tab = app
            .world_mut()
            .spawn((crate::tab::Tab::default(), ChildOf(space)))
            .id();
        let stack = app.world_mut().spawn(ChildOf(tab)).id();
        let found = app
            .world_mut()
            .run_system_once(move |hierarchy: SpaceHierarchy| hierarchy.get(stack))
            .unwrap();
        assert_eq!(found, Some(space));
    }

    #[test]
    fn space_container_bundle_is_absolute_fill_node() {
        assert_eq!(
            SpaceBundle::default().node.position_type,
            PositionType::Absolute
        );
    }

    #[test]
    fn space_owns_the_persisted_collection_view() {
        let mut app = App::new();
        let space = app.world_mut().spawn(Space).id();

        assert_eq!(
            app.world().get::<vmux_ecs::CollectionView>(space),
            Some(&vmux_ecs::CollectionView::List)
        );
    }

    #[test]
    fn inactive_space_container_is_hidden_but_alive() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, sync_container_visibility);
        let active = app
            .world_mut()
            .spawn((SpaceBundle::default(), vmux_ecs::Active))
            .id();
        let bg = app.world_mut().spawn(SpaceBundle::default()).id();
        app.update();
        assert_eq!(
            app.world().get::<Node>(active).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            *app.world().get::<Visibility>(active).unwrap(),
            Visibility::Visible
        );
        assert_eq!(app.world().get::<Node>(bg).unwrap().display, Display::None);
        assert_eq!(
            *app.world().get::<Visibility>(bg).unwrap(),
            Visibility::Hidden
        );
        assert!(app.world().get_entity(bg).is_ok());
    }
}
