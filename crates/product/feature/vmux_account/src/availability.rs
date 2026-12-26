use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use vmux_feature::manifest::{FeatureManifest, FeatureManifestOwner};
use vmux_flag::{Definition, FlagSet, Flags, InstallationScope, ReleaseProvider};

use crate::{ACCOUNT_CLOUD_FLAG, CloudAvailable, Connection, Root};

pub(crate) struct AvailabilityPlugin;

impl bevy_app::Plugin for AvailabilityPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            define
                .before(vmux_flag::Set::Accept)
                .run_if(not(any_with_component::<AccountCloudToggle>)),
        )
        .add_systems(
            Update,
            (
                evaluate.run_if(any_with_component::<Root>),
                cancel.run_if(any_with_component::<Connection>),
            )
                .chain()
                .after(FlagSet::Evaluate)
                .before(crate::connection::Flow::Intent),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_flag::FlagPlugin>(),
            "AvailabilityPlugin requires AccountPlugin or vmux_flag::FlagPlugin"
        );
    }
}

#[derive(Component)]
pub struct AccountCloudToggle;

#[derive(Component)]
pub(crate) struct SecureCredentials;

fn define(
    providers: Query<Entity, With<ReleaseProvider>>,
    scopes: Query<Entity, With<InstallationScope>>,
    sources: Query<(Entity, &FeatureManifest), With<FeatureManifestOwner<crate::Feature>>>,
    mut commands: Commands,
) {
    let Ok(provider) = providers.single() else {
        return;
    };
    let Ok(scope) = scopes.single() else {
        return;
    };
    let Ok((source, manifest)) = sources.single() else {
        return;
    };
    let (index, declaration) = manifest
        .flags
        .iter()
        .enumerate()
        .find(|(_, declaration)| declaration.key == ACCOUNT_CLOUD_FLAG)
        .expect("Account cloud declaration");
    commands.spawn((
        AccountCloudToggle,
        crate::flag_registry::BridgedToggle,
        Definition::bundle(provider, source, index, scope, declaration),
    ));
}

fn evaluate(
    flags: Flags,
    roots: Query<(Entity, Has<SecureCredentials>, Has<CloudAvailable>), With<Root>>,
    mut commands: Commands,
) {
    let enabled = flags.enabled(ACCOUNT_CLOUD_FLAG);
    for (root, credentials, available) in &roots {
        if enabled && credentials {
            if !available {
                commands.entity(root).insert(CloudAvailable);
            }
        } else if available {
            commands.entity(root).remove::<CloudAvailable>();
        }
    }
}

fn cancel(
    roots: Query<(), (With<Root>, With<CloudAvailable>)>,
    connections: Query<(Entity, &ChildOf), With<Connection>>,
    mut commands: Commands,
) {
    for (connection, parent) in &connections {
        if !roots.contains(parent.parent()) {
            commands.entity(connection).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vmux_flag::flag::{Configuration, Context, Source};
    use vmux_flag::snapshot::Document;
    use vmux_flag::{Receive, RefreshFailed, RuntimePlugin, Tick};

    use super::*;

    struct Fixture {
        app: App,
        provider: Entity,
        root: Entity,
    }

    impl Fixture {
        fn new(supported: bool) -> Self {
            let mut app = App::new();
            app.add_plugins((
                RuntimePlugin,
                crate::AccountPlugin::core(),
                AvailabilityPlugin,
            ));
            let provider = app
                .world_mut()
                .spawn((
                    vmux_flag::ProviderBundle::new("production"),
                    ReleaseProvider,
                ))
                .id();
            app.world_mut().spawn((
                Name::new("Installation flags"),
                InstallationScope,
                Context::installation("device-a"),
            ));
            let root = app.world_mut().spawn(Root).id();
            if supported {
                app.world_mut().entity_mut(root).insert(SecureCredentials);
            }
            app.world_mut().write_message(Tick(1000));
            app.update();
            Self {
                app,
                provider,
                root,
            }
        }

        fn decision(&mut self, revision: u64, enabled: bool) {
            self.app.world_mut().write_message(Receive {
                receipt: None,
                provider: self.provider,
                generation: 0,
                document: Document {
                    schema_version: 1,
                    environment: "production".into(),
                    revision,
                    issued_at: 1000,
                    valid_until: 1100,
                    flags: BTreeMap::from([(
                        "account.cloud".into(),
                        Configuration::boolean(enabled),
                    )]),
                },
                source: Source::Cloud,
            });
            self.app.update();
        }

        fn available(&self) -> bool {
            self.app.world().get::<CloudAvailable>(self.root).is_some()
        }
    }

    #[test]
    fn initial_off_and_expiry_close_admission_without_creating_a_connection() {
        let mut fixture = Fixture::new(true);
        assert!(!fixture.available());
        fixture.decision(1, true);
        assert!(fixture.available());
        fixture.app.world_mut().write_message(Tick(1100));
        fixture.app.update();
        assert!(!fixture.available());
        let mut connections = fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Connection>>();
        assert_eq!(connections.iter(fixture.app.world()).count(), 0);
    }

    #[test]
    fn current_off_and_cache_expiry_cancel_active_work_but_keep_local_records() {
        let mut fixture = Fixture::new(true);
        fixture.decision(1, true);
        let local = fixture
            .app
            .world_mut()
            .spawn((crate::Profile, ChildOf(fixture.root)))
            .id();
        let connection = fixture
            .app
            .world_mut()
            .spawn((Connection, ChildOf(fixture.root)))
            .id();
        fixture.decision(2, false);
        assert!(!fixture.available());
        assert!(fixture.app.world().get_entity(connection).is_err());
        assert!(fixture.app.world().get_entity(local).is_ok());
        fixture.decision(3, true);
        let connection = fixture
            .app
            .world_mut()
            .spawn((Connection, ChildOf(fixture.root)))
            .id();
        fixture.app.world_mut().write_message(RefreshFailed {
            provider: fixture.provider,
            generation: 0,
        });
        fixture.app.update();
        assert!(fixture.available());
        assert!(fixture.app.world().get_entity(connection).is_ok());
        fixture.app.world_mut().write_message(Tick(1100));
        fixture.app.update();
        assert!(!fixture.available());
        assert!(fixture.app.world().get_entity(connection).is_err());
        assert!(fixture.app.world().get_entity(local).is_ok());
    }

    #[test]
    fn a_cloud_on_never_bypasses_the_platform_credential_capability() {
        let mut fixture = Fixture::new(false);
        fixture.decision(1, true);
        assert!(!fixture.available());
    }

    #[test]
    fn vmux_flag_overrides_and_rollout_bucketing_drive_cloud_availability_reactively() {
        let mut fixture = Fixture::new(true);
        fixture.decision(1, false);
        assert!(!fixture.available());

        fixture
            .app
            .world_mut()
            .write_message(vmux_flag::SetLocalFlagOverrideRequest {
                key: vmux_flag::FlagKey::from(ACCOUNT_CLOUD_FLAG),
                value: vmux_flag::FlagValue::Bool(true),
            });
        fixture.app.update();
        assert!(fixture.available());
        let connection = fixture
            .app
            .world_mut()
            .spawn((Connection, ChildOf(fixture.root)))
            .id();

        let world = fixture.app.world_mut();
        world
            .query::<&mut vmux_flag::FlagEnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .insert(
                ACCOUNT_CLOUD_FLAG.to_string(),
                vmux_flag::FlagValue::Bool(false),
            );
        fixture.app.update();
        assert!(!fixture.available());
        assert!(fixture.app.world().get_entity(connection).is_err());

        let world = fixture.app.world_mut();
        world
            .query::<&mut vmux_flag::FlagEnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .remove(ACCOUNT_CLOUD_FLAG);
        fixture.app.update();
        assert!(fixture.available());

        fixture
            .app
            .world_mut()
            .write_message(vmux_flag::ClearLocalFlagOverrideRequest {
                key: vmux_flag::FlagKey::from(ACCOUNT_CLOUD_FLAG),
            });
        fixture.app.update();
        assert!(!fixture.available());
    }

    #[test]
    fn development_override_bridges_through_vmux_flag_without_clobbering_cloud_decision() {
        let mut fixture = Fixture::new(true);
        let world = fixture.app.world_mut();
        *world
            .query::<&mut vmux_flag::OverridePolicy>()
            .single_mut(world)
            .unwrap() = vmux_flag::OverridePolicy::development();
        fixture.decision(1, false);
        assert!(!fixture.available());

        let flag_entity = fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<AccountCloudToggle>>()
            .single(fixture.app.world())
            .unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(flag_entity)
            .insert(vmux_flag::DevelopmentOverride(
                vmux_flag::flag::Value::Boolean(true),
            ));
        fixture.app.update();
        assert!(fixture.available());
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&vmux_flag::FlagLocalOverrides>()
                .single(fixture.app.world())
                .unwrap()
                .0
                .get(ACCOUNT_CLOUD_FLAG),
            Some(&vmux_flag::FlagValue::Bool(true))
        );

        fixture
            .app
            .world_mut()
            .entity_mut(flag_entity)
            .remove::<vmux_flag::DevelopmentOverride>();
        fixture.app.update();
        assert!(!fixture.available());
        assert!(
            !fixture
                .app
                .world_mut()
                .query::<&vmux_flag::FlagLocalOverrides>()
                .single(fixture.app.world())
                .unwrap()
                .0
                .contains_key(ACCOUNT_CLOUD_FLAG)
        );
    }
}
