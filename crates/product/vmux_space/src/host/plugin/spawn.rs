use std::time::{SystemTime, UNIX_EPOCH};

use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use vmux_contract::EffectiveStartupUrl;
use vmux_contract::layout::space::{EffectiveStartupDir, Space, SpaceBundle, SpaceId};
use vmux_contract::layout::{TabLayoutSpawnContent, TabLayoutSpawnRequest};
use vmux_ecs::{Active, LastActivatedAt, Order};
use vmux_manifest::settings::SettingsDocument;

use crate::settings::{GlobalStartupUrl, SpaceConfig, SpaceKey, StartupDir};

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
            let start = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos() as usize)
                % PLANETS.len();
            (0..PLANETS.len())
                .map(|i| PLANETS[(start + i) % PLANETS.len()].to_string())
                .chain((2usize..).map(|n| format!("{}-{n}", PLANETS[start])))
                .find(|c| {
                    !spaces
                        .iter(world)
                        .any(|(_, n)| n.is_some_and(|n| n.as_str() == c))
                })
                .unwrap_or_else(|| PLANETS[start].to_string())
        } else {
            self.requested_name
        };
        let base = SpaceId::from(name.as_str());
        let id = if !spaces.iter(world).any(|(existing, _)| existing == &base) {
            base.0
        } else {
            (2usize..)
                .map(|n| SpaceId(format!("{}-{n}", base.0)))
                .find(|c| !spaces.iter(world).any(|(e, _)| e == c))
                .map_or(base.0, |c| c.0)
        };
        let to_deactivate: Vec<Entity> = world
            .query_filtered::<(Entity, &ChildOf), (With<Space>, With<Active>)>()
            .iter(world)
            .filter_map(|(e, p)| (p.parent() == self.main).then_some(e))
            .collect();
        for entity in to_deactivate {
            world.entity_mut(entity).remove::<Active>();
        }
        let configured = world
            .query::<&SpaceConfig>()
            .iter(world)
            .next()
            .map(|c| c.spaces.clone())
            .unwrap_or_default();
        let global_dir = world
            .query::<&SettingsDocument>()
            .iter(world)
            .next()
            .and_then(|d| d.values.get("terminal"))
            .and_then(|t| t.get("startup_dir"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let global_url = world
            .query::<&GlobalStartupUrl>()
            .iter(world)
            .next()
            .map(|u| u.0.clone())
            .unwrap_or_default();
        let startup_dir = StartupDir::try_from((&configured, global_dir.as_deref(), &id, None))
            .ok()
            .map(|d| d.path);
        let startup_url = self.default_startup.map(|d| {
            GlobalStartupUrl::from((&SpaceKey(id.clone()), &configured, global_url.as_str(), d)).0
        });
        let space = world
            .spawn((
                SpaceId(id.clone()),
                Name::new(id),
                Order::END,
                Active,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                SpaceBundle::default(),
                ChildOf(self.main),
            ))
            .id();
        let content = if let Some(url) = startup_url {
            world.entity_mut(space).insert((
                EffectiveStartupDir(startup_dir.clone()),
                EffectiveStartupUrl(url.clone()),
            ));
            self.requested_url
                .as_deref()
                .filter(|u| !u.is_empty())
                .or((!url.is_empty()).then_some(url.as_str()))
                .map(|u| TabLayoutSpawnContent::from((u, None)))
                .unwrap_or_default()
        } else {
            TabLayoutSpawnContent::from((SpacePlugin::manifest().url, None))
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
