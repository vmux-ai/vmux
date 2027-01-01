use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use vmux_ecs::{Active, Ready};
use vmux_flag::{Definition, FlagSet, Index, InstallationScope, ReleaseProvider, State};
use vmux_manifest::manifest::{FeatureManifest, FeatureManifestOwner};
use vmux_remote::AccountStatus;
use vmux_transport::DeviceId;
use vmux_transport::service_contract::AccountRelayAssertion;

use crate::relay::RelayStage;
use crate::{
    ACCOUNT_CLOUD_FLAG, Account, Binding, BindingState, CloudAvailable, Connection, RelayAssertion,
    Root,
};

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
            (evaluate, cancel)
                .chain()
                .after(FlagSet::Evaluate)
                .before(crate::connection::Flow::Intent),
        )
        .add_systems(Update, publish_remote_status.after(RelayStage::Exchange));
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
    If(provider): If<Single<Entity, With<ReleaseProvider>>>,
    If(scope): If<Single<Entity, With<InstallationScope>>>,
    If(source_manifest): If<
        Single<(Entity, &FeatureManifest), With<FeatureManifestOwner<crate::Feature>>>,
    >,
    mut commands: Commands,
) {
    let (source, manifest) = source_manifest.into_inner();
    let Some((index, declaration)) = manifest
        .flags
        .iter()
        .enumerate()
        .find(|(_, declaration)| declaration.key == ACCOUNT_CLOUD_FLAG)
    else {
        return;
    };
    commands.spawn((
        AccountCloudToggle,
        crate::flag_registry::BridgedToggle,
        Definition {
            source,
            index,
            scope: *scope,
        },
        Name::new(declaration.key.clone()),
        ChildOf(*provider),
    ));
}

fn evaluate(
    index: Option<Res<Index>>,
    states: Query<&State>,
    roots: Populated<(Entity, Has<SecureCredentials>, Has<CloudAvailable>), With<Root>>,
    mut commands: Commands,
) {
    let enabled = index
        .as_deref()
        .and_then(|index| index.0.get(ACCOUNT_CLOUD_FLAG).copied())
        .and_then(|entity| states.get(entity).ok())
        .is_some_and(|state| state.enabled);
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
    connections: Populated<(Entity, &ChildOf), With<Connection>>,
    mut commands: Commands,
) {
    for (connection, parent) in &connections {
        if !roots.contains(parent.parent()) {
            commands.entity(connection).despawn();
        }
    }
}

fn publish_remote_status(
    roots: Query<
        (Entity, Option<&RelayAssertion>, Option<&AccountStatus>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, Option<&Binding>), With<Account>>,
    stale: Query<
        Entity,
        (
            With<AccountStatus>,
            Or<(Without<Root>, Without<Active>, Without<Ready>)>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &stale {
        commands.entity(entity).remove::<AccountStatus>();
    }
    for (root, assertion, existing) in &roots {
        let signed_in = accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| {
                    let state = BindingState::from(binding);
                    state.linked && state.valid
                })
        });
        let relay_assertion =
            signed_in
                .then_some(assertion)
                .flatten()
                .map(|assertion| AccountRelayAssertion {
                    device_id: DeviceId::from(assertion.device_id.to_string()),
                    assertion: assertion.compact.clone(),
                });
        let next = AccountStatus {
            ready: true,
            signed_in,
            relay_assertion,
        };
        if existing != Some(&next) {
            commands.entity(root).insert(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vmux_flag::flag::{self, Configuration, Context, Source};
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
                    vmux_flag::ProviderBundle::from("production"),
                    ReleaseProvider,
                ))
                .id();
            app.world_mut().spawn((
                Name::new("Installation flags"),
                InstallationScope,
                Context::from("device-a"),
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
                    flags: BTreeMap::from([("account.cloud".into(), Configuration::from(enabled))]),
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
                key: vmux_flag::Key::from(ACCOUNT_CLOUD_FLAG),
                value: vmux_flag::Value::Bool(true),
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
            .query::<&mut vmux_flag::EnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .insert(
                ACCOUNT_CLOUD_FLAG.to_string(),
                vmux_flag::Value::Bool(false),
            );
        fixture.app.update();
        assert!(!fixture.available());
        assert!(fixture.app.world().get_entity(connection).is_err());

        let world = fixture.app.world_mut();
        world
            .query::<&mut vmux_flag::EnvOverrides>()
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
                key: vmux_flag::Key::from(ACCOUNT_CLOUD_FLAG),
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
            .unwrap() = vmux_flag::OverridePolicy::DEVELOPMENT;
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
            .insert(vmux_flag::DevelopmentOverride(flag::Value::Boolean(true)));
        fixture.app.update();
        assert!(fixture.available());
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&vmux_flag::LocalOverrides>()
                .single(fixture.app.world())
                .unwrap()
                .0
                .get(ACCOUNT_CLOUD_FLAG),
            Some(&vmux_flag::Value::Bool(true))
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
                .query::<&vmux_flag::LocalOverrides>()
                .single(fixture.app.world())
                .unwrap()
                .0
                .contains_key(ACCOUNT_CLOUD_FLAG)
        );
    }

    #[test]
    fn projects_active_ready_account_status_and_clears_on_sign_out() {
        let mut fixture = Fixture::new(true);
        let device_id = uuid::Uuid::new_v4();
        let account = fixture
            .app
            .world_mut()
            .spawn((
                Account,
                Binding {
                    server: "accounts.vmux.ai:443".into(),
                    account_id: Some(uuid::Uuid::new_v4().to_string()),
                    credential_generation: 1,
                },
                ChildOf(fixture.root),
            ))
            .id();
        fixture.app.world_mut().entity_mut(fixture.root).insert((
            Active,
            Ready,
            RelayAssertion {
                account,
                device_id,
                compact: "a1.claims.sig".into(),
                refresh_at: None,
            },
        ));
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<AccountStatus>(fixture.root),
            Some(&AccountStatus {
                ready: true,
                signed_in: true,
                relay_assertion: Some(AccountRelayAssertion {
                    device_id: DeviceId::from(device_id.to_string()),
                    assertion: "a1.claims.sig".into(),
                }),
            })
        );
        fixture
            .app
            .world_mut()
            .entity_mut(account)
            .remove::<Binding>();
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<AccountStatus>(fixture.root),
            Some(&AccountStatus {
                ready: true,
                signed_in: false,
                relay_assertion: None,
            })
        );
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.root)
            .remove::<Active>();
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<AccountStatus>(fixture.root)
                .is_none()
        );
    }
}
