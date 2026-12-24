use bevy::ecs::system::Commands;
use bevy::prelude::*;
#[cfg(test)]
use bevy::window::Window;
use moonshine_save::prelude::*;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::{Active, EffectiveStartupUrl};
use vmux_flex::prelude::*;

impl Plugin for SpaceLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::active::ActivePlugin)
            .register_stored::<Space>()
            .register_stored::<SpaceId>()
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

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::space"]
#[require(
    Save,
    SpaceId,
    vmux_ecs::CollectionView,
    EffectiveStartupDir,
    EffectiveStartupUrl,
    SpaceOfflineMode,
    crate::profile::Profile
)]
pub struct Space;

#[derive(Bundle)]
pub struct SpaceBundle {
    pub space: Space,
    pub node: Node,
    pub transform: Transform,
    pub visibility: Visibility,
}

impl Default for SpaceBundle {
    fn default() -> Self {
        Self {
            space: Space,
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            transform: Transform::default(),
            visibility: Visibility::default(),
        }
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq, Hash)]
#[reflect(Component)]
#[type_path = "vmux_desktop::space"]
#[require(Save)]
pub struct SpaceId(pub String);

impl SpaceId {
    pub fn normalized(input: &str) -> Self {
        let mut segments = Vec::new();
        for segment in input.split('/') {
            let mut output = String::new();
            let mut pending_dash = false;
            for character in segment.chars().flat_map(char::to_lowercase) {
                if character.is_ascii_alphanumeric() {
                    if pending_dash && !output.is_empty() {
                        output.push('-');
                    }
                    output.push(character);
                    pending_dash = false;
                } else if !output.is_empty() {
                    pending_dash = true;
                }
            }
            if !output.is_empty() {
                segments.push(output);
            }
        }
        if segments.is_empty() {
            Self("space".into())
        } else {
            Self(segments.join("/"))
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct CurrentSpace;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectiveStartupDir(pub Option<std::path::PathBuf>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpaceOfflineMode(pub bool);

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct EffectiveStartupSet;

#[derive(bevy::ecs::system::SystemParam)]
pub struct FocusedSpace<'w, 's> {
    startup_pages:
        Query<'w, 's, &'static vmux_ecs::page::PageManifest, With<vmux_ecs::page::StartupPage>>,
    focused_window: crate::window::FocusedWindow<'w, 's>,
    hierarchy: crate::window::WindowHierarchy<'w, 's>,
    offline_modes: Query<'w, 's, &'static SpaceOfflineMode, With<Space>>,
    spaces: Query<
        'w,
        's,
        (
            Entity,
            &'static SpaceId,
            &'static EffectiveStartupDir,
            &'static EffectiveStartupUrl,
            &'static crate::profile::Profile,
            Has<CurrentSpace>,
            Has<Active>,
        ),
        With<Space>,
    >,
}

impl FocusedSpace<'_, '_> {
    fn selected(
        &self,
    ) -> Option<(
        Entity,
        &SpaceId,
        &EffectiveStartupDir,
        &EffectiveStartupUrl,
        &crate::profile::Profile,
    )> {
        let focused = self.focused_window.entity().and_then(|focused_window| {
            self.spaces
                .iter()
                .filter(|(entity, _, _, _, _, _, _)| {
                    self.hierarchy.get(*entity) == Some(focused_window)
                })
                .find(|(_, _, _, _, _, current, _)| *current)
                .or_else(|| {
                    self.spaces
                        .iter()
                        .filter(|(entity, _, _, _, _, _, _)| {
                            self.hierarchy.get(*entity) == Some(focused_window)
                        })
                        .find(|(_, _, _, _, _, _, active)| *active)
                })
        });
        focused
            .or_else(|| {
                if self
                    .spaces
                    .iter()
                    .any(|(space, _, _, _, _, _, _)| self.hierarchy.get(space).is_some())
                {
                    return None;
                }
                self.spaces
                    .iter()
                    .find(|(_, _, _, _, _, current, _)| *current)
                    .or_else(|| {
                        self.spaces
                            .iter()
                            .find(|(_, _, _, _, _, _, active)| *active)
                    })
                    .or_else(|| self.spaces.iter().next())
            })
            .map(|(entity, id, startup_dir, startup_url, profile, _, _)| {
                (entity, id, startup_dir, startup_url, profile)
            })
    }

    pub fn get(&self) -> Option<(Entity, Option<std::path::PathBuf>)> {
        self.selected()
            .map(|(entity, _, startup_dir, _, _)| (entity, startup_dir.0.clone()))
    }

    pub fn entity(&self) -> Option<Entity> {
        self.selected().map(|(entity, _, _, _, _)| entity)
    }

    pub fn id(&self) -> Option<&str> {
        self.selected().map(|(_, id, _, _, _)| id.0.as_str())
    }

    pub fn profile(&self) -> Option<&str> {
        self.selected()
            .map(|(_, _, _, _, profile)| profile.name.as_str())
    }

    pub fn startup_dir(&self) -> Option<&std::path::Path> {
        self.selected()
            .and_then(|(_, _, startup_dir, _, _)| startup_dir.0.as_deref())
    }

    pub fn startup_url(&self) -> Option<&str> {
        self.selected()
            .map(|(_, _, _, startup_url, _)| startup_url.0.as_str())
            .filter(|url| !url.is_empty())
    }

    pub fn resolved_startup_url(&self) -> String {
        vmux_ecs::page::ResolvedStartupPageUrl::from((
            self.startup_pages.single().ok(),
            self.startup_url(),
        ))
        .0
    }

    pub fn offline_only(&self) -> bool {
        self.entity()
            .and_then(|entity| self.offline_modes.get(entity).ok())
            .is_some_and(|mode| mode.0)
    }
}

fn sync_current(
    spaces: Query<(Entity, Has<Active>, Has<CurrentSpace>), With<Space>>,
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

#[derive(bevy::ecs::system::SystemParam)]
pub struct SpaceOfPane<'w, 's> {
    leaf_panes: Query<'w, 's, Entity, (With<crate::pane::Pane>, Without<crate::pane::PaneSplit>)>,
    hierarchy: SpaceHierarchy<'w, 's>,
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct SpaceHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    spaces: Query<'w, 's, (), With<Space>>,
    ids: Query<'w, 's, &'static SpaceId>,
    offline_modes: Query<'w, 's, &'static SpaceOfflineMode>,
}

impl SpaceOfPane<'_, '_> {
    pub fn resolve(&self, pane_id: &str) -> Option<Entity> {
        let bits = pane_id.parse::<u64>().ok()?;
        let pane = self.leaf_panes.iter().find(|pane| pane.to_bits() == bits)?;
        self.hierarchy.get(pane)
    }
}

impl SpaceHierarchy<'_, '_> {
    pub fn get(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.spaces.get(current).is_ok() {
                return Some(current);
            }
            match self.child_of.get(current) {
                Ok(parent) => current = parent.parent(),
                Err(_) => return None,
            }
        }
    }

    pub fn id(&self, entity: Entity) -> Option<String> {
        let space = self.get(entity)?;
        self.ids.get(space).ok().map(|id| id.0.clone())
    }

    pub fn offline_only(&self, entity: Entity) -> bool {
        let Some(space) = self.get(entity) else {
            return false;
        };
        self.offline_modes.get(space).is_ok_and(|mode| mode.0)
    }
}

fn sync_container_visibility(
    mut spaces: Query<(&mut Node, &mut Visibility, Has<Active>), With<Space>>,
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

    use bevy::ecs::system::RunSystemOnce;

    fn active_space(app: &mut App, id: &str) -> Entity {
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let root = app
            .world_mut()
            .spawn(bevy_cef::prelude::HostWindow(window))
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
        app.add_plugins(MinimalPlugins)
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
