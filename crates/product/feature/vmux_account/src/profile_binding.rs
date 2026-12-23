use std::net::IpAddr;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
use vmux_ecs::{Active, ProfileId, Ready};

use crate::{Account, Owner, Profile, Root, Server, Set};

pub struct ProfileBindingPlugin;

impl Plugin for ProfileBindingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, configure).add_systems(
            Update,
            bind.in_set(Set::Publish)
                .run_if(any_with_component::<Root>)
                .run_if(any_with_component::<Profile>),
        );
    }
}

fn configure(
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
        std::env::var("VMUX_ACCOUNT_HOST")
            .ok()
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
        std::env::var("VMUX_ACCOUNT_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port)
    } else {
        default_port
    };
    commands.spawn((
        Root::at(directories.0.shared_data(), profile.0.id()),
        Active,
        Server { host, port },
    ));
}

type BoundProfiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ProfileId,
        &'static Name,
        &'static Owner,
        Has<Active>,
    ),
    With<Profile>,
>;

fn bind(
    roots: ReadyRoots,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: BoundProfiles,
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

type ReadyRoots<'w, 's> = Query<'w, 's, Entity, (With<Root>, With<Active>, With<Ready>)>;

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::profile::{Profile as HostProfile, ProfilePaths};

    #[test]
    fn profile_binding_spawns_root_and_syncs_active_profile_label() {
        let dir = tempfile::tempdir().unwrap();
        let profile = HostProfile::named("personal");
        let paths = ProfilePaths::at(profile.clone(), dir.path().to_path_buf());
        let active_profile = ActiveProfile(profile);
        let mut app = App::new();
        app.add_plugins((crate::AccountPlugin, ProfileBindingPlugin));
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
