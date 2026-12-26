use std::net::IpAddr;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
use vmux_ecs::{Active, ProfileId, Ready};

use crate::{Account, Owner, Profile, Root, RootBundle, Server, Set};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountEnvConfig {
    pub account_host: Option<String>,
    pub account_port: Option<String>,
}

struct ProcessAccountEnv;

impl From<ProcessAccountEnv> for AccountEnvConfig {
    fn from(_: ProcessAccountEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in std::env::vars() {
            match key.as_str() {
                "VMUX_ACCOUNT_HOST" => config.account_host = Some(value),
                "VMUX_ACCOUNT_PORT" => config.account_port = Some(value),
                _ => {}
            }
        }
        config
    }
}

pub struct ProfileBindingPlugin;

impl Plugin for ProfileBindingPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<AccountEnvConfig>() {
            app.insert_resource(AccountEnvConfig::from(ProcessAccountEnv));
        }
        app.add_systems(Startup, configure).add_systems(
            Update,
            bind.in_set(Set::Publish)
                .run_if(any_with_component::<Root>)
                .run_if(any_with_component::<Profile>),
        );
    }
}

fn configure(
    env_config: Res<AccountEnvConfig>,
    profiles: Query<(&ActiveProfile, &ProfileDirectories)>,
    roots: Query<(), With<Root>>,
    mut commands: Commands,
) {
    if !roots.is_empty() {
        return;
    }
    let Ok((profile, directories)) = profiles.single() else {
        return;
    };
    let allow_override = matches!(vmux_profile::BUILD_PROFILE, "dev" | "local");
    let host = if allow_override {
        env_config
            .account_host
            .as_deref()
            .map(|value| value.trim().to_string())
            .filter(|value| {
                !value.is_empty()
                    && !value.chars().any(|ch| {
                        ch.is_whitespace()
                            || ch.is_control()
                            || matches!(ch, '/' | '?' | '#' | '@' | '\\')
                    })
            })
            .unwrap_or_else(|| "accounts.vmux.ai".into())
    } else {
        "accounts.vmux.ai".into()
    };
    let default_port = if host == "localhost"
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
    {
        8788
    } else {
        443
    };
    let port = if allow_override {
        env_config
            .account_port
            .as_deref()
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port)
    } else {
        default_port
    };
    commands.spawn((
        RootBundle::at(directories.0.shared_data(), profile.0.id()),
        Active,
        Server { host, port },
    ));
}

fn bind(
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<(Entity, &ProfileId, &Name, &Owner, Has<Active>), With<Profile>>,
    mut active: Query<(&ActiveProfile, &mut Name), Without<Profile>>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else { return };
    for (current, mut label) in &mut active {
        for (entity, id, name, owner, is_active) in &profiles {
            let Ok(parent) = accounts.get(owner.0) else {
                continue;
            };
            if parent.parent() != root {
                continue;
            }
            if id.0 == current.0.id() {
                if *label != *name {
                    *label = name.clone();
                }
                if !is_active {
                    commands.entity(entity).insert(Active);
                }
            } else if is_active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::profile::{Profile as HostProfile, ProfilePaths};
    use vmux_test::TestTempDir;

    #[test]
    fn profile_binding_spawns_root_and_syncs_active_profile_label() {
        let dir = TestTempDir::new("vmux-account-binding").unwrap();
        let profile = HostProfile::named("personal");
        let paths = ProfilePaths::at(profile.clone(), dir.path().to_path_buf());
        let active_profile = ActiveProfile(profile);
        let mut app = App::new();
        app.add_plugins((crate::AccountPlugin::core(), ProfileBindingPlugin));
        let active_entity = app
            .world_mut()
            .spawn((
                active_profile,
                ProfileDirectories(paths),
                Name::new("Initial"),
            ))
            .id();
        app.update();

        let world = app.world_mut();
        let root = world
            .query_filtered::<Entity, With<Root>>()
            .single(world)
            .unwrap();
        let account = world.spawn((Account, ChildOf(root))).id();
        let personal = world
            .spawn((
                Profile,
                ProfileId("personal".into()),
                Name::new("Personal Workspace"),
                Owner(account),
            ))
            .id();
        let other = world
            .spawn((
                Profile,
                ProfileId("work".into()),
                Name::new("Work"),
                Owner(account),
                Active,
            ))
            .id();
        world.entity_mut(root).insert(Ready);

        app.update();

        assert_eq!(
            app.world().get::<Name>(active_entity).unwrap().as_str(),
            "Personal Workspace"
        );
        assert!(app.world().get::<Active>(personal).is_some());
        assert!(app.world().get::<Active>(other).is_none());
    }
}
