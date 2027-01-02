use super::auth::{Credentials, Source};
use super::{McpCatalogServer, McpCompletion, PendingMcpOperation};
use crate::mcp_config::ConfigFile;
use crate::mcp_config::{McpConfigLoaded, McpConfigWritten};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use vmux_ecs::{
    Active, AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, EntityTarget, OperationCompleted,
};
use vmux_profile::McpCredentials;
use vmux_profile::mcp_credentials::{McpCredentialTransaction, McpOauthCredentials};
use vmux_tool::Store;
use vmux_tool::storage::StoreLease;

mod acquire;
mod apply;

pub(super) struct RemovePlugin;

impl Plugin for RemovePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncIoTaskPlugin::<StoreLease>::default(),
            AsyncIoTaskPlugin::<CredentialLease>::default(),
            AsyncIoTaskPlugin::<Credential>::default(),
            AsyncIoTaskPlugin::<CredentialRemoved>::default(),
            AsyncIoTaskPlugin::<CredentialRestored>::default(),
            AsyncIoTaskPlugin::<McpConfigLoaded>::default(),
            AsyncIoTaskPlugin::<McpConfigWritten>::default(),
            acquire::AcquirePlugin,
            apply::ApplyPlugin,
        ))
        .configure_sets(Update, AsyncIoTaskSet::all().before(RemoveSet))
        .configure_sets(
            Update,
            (Stage::Acquire, Stage::Commit).chain().in_set(RemoveSet),
        )
        .add_systems(Update, begin.before(RemoveSet));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Acquire,
    Commit,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct RemoveSet;
#[derive(Component)]
struct PhaseState(Phase);
enum Phase {
    StoreLock,
    CredentialLock,
    Manifest,
    Credential,
    Prepare,
    WriteManifest,
    RemoveCredential,
    RestoreManifest,
    RestoreCredential,
    Complete,
}
#[derive(QueryFilter)]
pub(super) struct ActiveIdle {
    _active: With<Active>,
    _store_lease: Without<AsyncIoTask<StoreLease>>,
    _cred_lease: Without<AsyncIoTask<CredentialLease>>,
    _cred: Without<AsyncIoTask<Credential>>,
    _cred_removed: Without<AsyncIoTask<CredentialRemoved>>,
    _cred_restored: Without<AsyncIoTask<CredentialRestored>>,
    _config_loaded: Without<AsyncIoTask<McpConfigLoaded>>,
    _config_written: Without<AsyncIoTask<McpConfigWritten>>,
}
#[derive(Component)]
struct Failure(String);
#[derive(Component)]
struct CredentialLease {
    _lease: McpCredentialTransaction,
}
#[derive(Component)]
struct Manifest(Option<ConfigFile>);
#[derive(Component)]
struct Credential(Option<McpOauthCredentials>);
#[derive(Component)]
struct CredentialRemoved;
#[derive(Component)]
struct CredentialRestored;

fn begin(
    requests: Query<
        (
            Entity,
            &PendingMcpOperation,
            &EntityTarget<McpCatalogServer>,
        ),
        Without<Active>,
    >,
    servers: Query<&McpCatalogServer>,
    credentials: Query<(
        Entity,
        &McpCredentials,
        Option<&vmux_profile::ProfileDirectories>,
    )>,
    mut commands: Commands,
) {
    for (entity, request, server) in &requests {
        if !request.disconnect {
            continue;
        }
        let resolved = match (
            credentials
                .single()
                .ok()
                .filter(|(owner, _, _)| request.owner == *owner),
            servers.get(Entity::from(*server)).ok(),
        ) {
            (None, _) => Err("MCP source Profile changed"),
            (_, None) => Err("MCP server is no longer available"),
            (Some(current), Some(selected)) => Ok((current, selected)),
        };
        let ((owner, credentials, directories), server) = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<PendingMcpOperation>()
                    .insert(McpCompletion {
                        id: request.id.clone(),
                        disconnect: true,
                        success: false,
                        message: error.into(),
                    });
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.into()),
                });
                continue;
            }
        };
        let store = match directories {
            Some(paths) => Store::from((paths.0.config.clone(), paths.0.home.clone())),
            None => Store::default(),
        };
        commands
            .entity(entity)
            .remove::<PendingMcpOperation>()
            .insert((
                Active,
                Source {
                    generation: request.generation,
                    id: request.id.clone(),
                    owner,
                    disconnect: true,
                },
                Credentials(credentials.clone()),
                server.clone(),
                store,
                PhaseState(Phase::StoreLock),
            ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_tasks::{IoTaskPool, TaskPoolBuilder, futures_lite::future};
    use std::thread;
    use std::time::{Duration, Instant};
    use vmux_ecs::time::TimePlugin;
    use vmux_ecs::{OperationBundle, OperationError, OperationRetained, OperationState, TaskError};
    use vmux_profile::mcp_credentials::{
        McpCredentialAccess, McpCredentialStableRevision, McpCredentialStorage,
        McpCredentialTransactionFuture,
    };
    use vmux_tool::io::ObservationIoPlugin;

    #[test]
    fn credential_removal_failure_restores_configuration_and_reports_rollback_failure() {
        IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((
            directory.path().join("config"),
            directory.path().join("home"),
        ));
        let server = McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        };
        let mut original = ConfigFile::default();
        original.servers.insert(
            server.id.clone(),
            crate::mcp_config::ServerOverride::Define(crate::mcp_config::ServerSpec::from(&server)),
        );
        crate::mcp_config::McpConfigStore::from(store.paths.config_dir.as_path())
            .write(&ConfigFile::default())
            .unwrap();
        let access = McpCredentialAccess::default();
        let transaction = future::block_on(McpCredentialTransactionFuture::from(&access)).unwrap();
        let store_lease = future::block_on(vmux_tool::LeaseAcquire::from(&store.execution));
        let credentials = McpCredentials {
            access: access.clone(),
            storage: McpCredentialStorage::from((
                vmux_profile::Profile::from("native-disconnect-contract"),
                vmux_profile::Paths::from(()),
            )),
        };
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::super::McpConnectionPlugin,
        ));
        let owner = app.world_mut().spawn_empty().id();
        let catalog = app.world_mut().spawn(server).id();
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("mcp.disconnect")
                    .unwrap()
                    .running(),
                OperationRetained,
                EntityTarget::<McpCatalogServer>::new(catalog),
                super::super::McpConnectionOperation,
                Active,
                PhaseState(Phase::RemoveCredential),
                Source {
                    generation: 1,
                    id: "linear".into(),
                    owner,
                    disconnect: true,
                },
                store.clone(),
                Credentials(credentials),
                Manifest(Some(original.clone())),
                Credential(None),
                StoreLease {
                    _lease: store_lease,
                },
                CredentialLease {
                    _lease: transaction,
                },
                TaskError::<CredentialRemoved>::failed("mock removal failure".into()),
                TaskError::<CredentialRestored>::failed("mock credential rollback failure".into()),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.world().get::<Active>(operation).is_some() {
            app.update();
            assert!(
                Instant::now() < deadline,
                "disconnect rollback did not drain"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            ConfigFile::try_from(&crate::mcp_config::McpConfigStore::from(
                store.paths.config_dir.as_path(),
            ))
            .unwrap()
            .servers,
            original.servers
        );
        assert_eq!(
            app.world().get::<OperationState>(operation),
            Some(&OperationState::Failed)
        );
        assert_eq!(
            app.world()
                .get::<OperationError>(operation)
                .unwrap()
                .0
                .as_str(),
            "mock removal failure; credential rollback failed: mock credential rollback failure"
        );
        assert!(app.world().get::<StoreLease>(operation).is_none());
        assert!(app.world().get::<CredentialLease>(operation).is_none());
        assert!(app.world().get::<OperationRetained>(operation).is_none());
        assert!(
            McpCredentialStableRevision::try_from(&access)
                .unwrap()
                .0
                .is_multiple_of(2)
        );
    }

    #[test]
    fn begin_uses_profile_directories_instead_of_global_tool_store() {
        IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let profile = vmux_profile::Profile::from("isolated-mcp-profile");
        let paths = vmux_profile::Paths::from((profile.clone(), directory.path().to_path_buf()));
        let expected_store = Store::from((paths.config.clone(), paths.home.clone()));
        let credentials = McpCredentials {
            access: McpCredentialAccess::default(),
            storage: McpCredentialStorage::from((profile, paths.clone())),
        };
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::super::McpConnectionPlugin,
        ));
        let owner = app
            .world_mut()
            .spawn((credentials, vmux_profile::ProfileDirectories(paths)))
            .id();
        let catalog = app
            .world_mut()
            .spawn(McpCatalogServer {
                id: "linear".into(),
                url: "https://mcp.linear.app/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            })
            .id();
        let connect = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("mcp.connect").unwrap().running(),
                EntityTarget::<McpCatalogServer>::new(catalog),
                PendingMcpOperation {
                    generation: 1,
                    owner,
                    id: "linear".into(),
                    disconnect: false,
                },
            ))
            .id();
        let disconnect = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("mcp.disconnect")
                    .unwrap()
                    .running(),
                EntityTarget::<McpCatalogServer>::new(catalog),
                PendingMcpOperation {
                    generation: 2,
                    owner,
                    id: "linear".into(),
                    disconnect: true,
                },
            ))
            .id();

        app.update();

        assert_eq!(app.world().get::<Store>(connect), Some(&expected_store));
        assert_eq!(app.world().get::<Store>(disconnect), Some(&expected_store));
    }
}
