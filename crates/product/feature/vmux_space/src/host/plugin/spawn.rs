use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemState};
use vmux_ecs::layout::space::{EffectiveStartupDir, Space, SpaceBundle, SpaceId};
use vmux_ecs::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_ecs::{Active, EffectiveStartupUrl, LastActivatedAt, Order};

use crate::settings::SpaceConfigRead;

use super::SpacePlugin;

const PLANETS: &[&str] = &[
    "mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune", "ceres",
    "pluto", "haumea", "makemake", "eris",
];

pub(super) struct SpawnSpace {
    pub(super) window: Entity,
    pub(super) main: Entity,
    pub(super) requested_name: String,
    pub(super) default_startup: Option<&'static str>,
    pub(super) requested_url: Option<String>,
}

impl Command for SpawnSpace {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut spaces = world.query_filtered::<(&SpaceId, Option<&Name>), With<Space>>();
        let name = if self.requested_name.is_empty() {
            let start = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or_default()
                % PLANETS.len();
            (0..PLANETS.len())
                .map(|offset| PLANETS[(start + offset) % PLANETS.len()].to_string())
                .chain((2usize..).map(|suffix| format!("{}-{suffix}", PLANETS[start])))
                .find(|candidate| {
                    !spaces
                        .iter(world)
                        .any(|(_, existing)| existing.is_some_and(|n| n.as_str() == candidate))
                })
                .expect("unique planet name")
        } else {
            self.requested_name
        };
        let base = SpaceId::normalized(&name);
        let id = if !spaces.iter(world).any(|(existing, _)| existing == &base) {
            base.0
        } else {
            (2usize..)
                .map(|suffix| SpaceId(format!("{}-{suffix}", base.0)))
                .find(|candidate| {
                    !spaces
                        .iter(world)
                        .any(|(existing, _)| existing == candidate)
                })
                .expect("unique space id")
                .0
        };
        let mut active_query =
            world.query_filtered::<(Entity, &ChildOf), (With<Space>, With<Active>)>();
        let to_deactivate: Vec<Entity> = active_query
            .iter(world)
            .filter_map(|(entity, parent)| (parent.parent() == self.main).then_some(entity))
            .collect();
        for entity in to_deactivate {
            world.entity_mut(entity).remove::<Active>();
        }
        let mut settings_state = SystemState::<SpaceConfigRead>::new(world);
        let (startup_dir, startup_url) = match settings_state.get(world) {
            Ok(settings) => (
                settings.startup_dir(&id),
                self.default_startup
                    .map(|default| settings.startup_url(&id, default)),
            ),
            Err(_) => (None, self.default_startup.map(str::to_string)),
        };
        let space = world
            .spawn((
                SpaceId(id.clone()),
                Name::new(id),
                Order::END,
                Active,
                LastActivatedAt::now(),
                SpaceBundle::default(),
                ChildOf(self.main),
            ))
            .id();
        let content = if let Some(startup_url) = startup_url {
            world.entity_mut(space).insert((
                EffectiveStartupDir(startup_dir.clone()),
                EffectiveStartupUrl(startup_url.clone()),
            ));
            self.requested_url
                .as_deref()
                .filter(|url| !url.is_empty())
                .map(|url| TabLayoutSpawnContent::url(url, None))
                .or_else(|| {
                    (!startup_url.is_empty())
                        .then(|| TabLayoutSpawnContent::url(&startup_url, None))
                })
                .unwrap_or_else(TabLayoutSpawnContent::startup_url_or_prompt)
        } else {
            TabLayoutSpawnContent::url(SpacePlugin::manifest().url, None)
        };
        if let Some(mut messages) = world.get_resource_mut::<Messages<TabLayoutSpawnRequest>>() {
            messages.write(TabLayoutSpawnRequest {
                space,
                primary_window: self.window,
                name: None,
                startup_dir,
                content,
                clear_pending_stack: true,
                focus: true,
                retire_tab: None,
            });
        }
    }
}
