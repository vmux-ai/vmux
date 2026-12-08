use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
use vmux_ecs::{Active, ProfileId, Ready};

pub(crate) struct ProfileAccountPlugin;

impl bevy_app::Plugin for ProfileAccountPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, configure)
            .add_systems(Update, bind.in_set(vmux_account::Set::Publish));
    }
}

fn configure(
    profiles: Query<(&ActiveProfile, &ProfileDirectories)>,
    roots: Query<(), With<vmux_account::Root>>,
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
            .parse::<std::net::IpAddr>()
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
        vmux_account::Root::at(directories.0.shared_data(), profile.0.id()),
        Active,
        vmux_account::Server { host, port },
    ));
}

type BoundProfiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ProfileId,
        &'static Name,
        &'static vmux_account::Owner,
        Has<Active>,
    ),
    With<vmux_account::Profile>,
>;

fn bind(
    roots: ReadyRoots,
    accounts: Query<&ChildOf, With<vmux_account::Account>>,
    profiles: BoundProfiles,
    mut active: Query<(&ActiveProfile, &mut Name), Without<vmux_account::Profile>>,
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

type ReadyRoots<'w, 's> =
    Query<'w, 's, Entity, (With<vmux_account::Root>, With<Active>, With<Ready>)>;
