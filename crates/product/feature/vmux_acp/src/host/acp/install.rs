use super::*;
use crate::host::acp::registry::{Catalog, CatalogSource};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    App, Commands, Entity, On, Plugin, Query, Remove, Res, SystemSet, Update, With, Without,
};
use vmux_ecs::profile::CurrentProfile;

mod delivery;
mod setup;

pub(super) struct InstallPlugin;

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_tool::McpRegistryPlugin>() {
            app.add_plugins(vmux_tool::McpRegistryPlugin);
        }
        app.add_plugins((
            package::PackagePreparationPlugin,
            setup::SetupPlugin,
            delivery::DeliveryPlugin,
        ))
        .add_message::<super::AcpPackageChanged>()
        .configure_sets(
            Update,
            (
                InstallPhase::Setup,
                InstallPhase::Run,
                InstallPhase::Delivery,
            )
                .chain(),
        )
        .add_observer(cancel)
        .add_systems(
            Update,
            (poll, prepare, prepared, environment)
                .chain()
                .in_set(InstallPhase::Run),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InstallPhase {
    Setup,
    Run,
    Delivery,
}

#[derive(SystemParam)]
struct InstallContext<'w, 's> {
    profile: CurrentProfile<'w, 's>,
    catalogs: Query<'w, 's, (Entity, &'static Catalog, &'static CatalogSource)>,
    policies: Query<'w, 's, &'static crate::policy::AcpRegistryPolicy>,
}

impl InstallContext<'_, '_> {
    fn current(&self) -> Option<(Entity, &vmux_ecs::profile::ProfilePaths, Entity, &Catalog)> {
        let profile = self.profile.entity()?;
        let paths = self.profile.paths()?;
        let (entity, catalog, source) = self.catalogs.single().ok()?;
        let policy = self.policies.single().ok()?;
        if !catalog.ready
            || source.profile != Some(profile)
            || source.cache != paths.agents().join("registry.json")
            || source.url != policy.url
        {
            return None;
        }
        Some((profile, paths, entity, catalog))
    }

    fn accepts(&self, key: &AcpInstallKey) -> bool {
        let Some(expected_profile) = key.profile else {
            return true;
        };
        let Some((profile, paths, entity, catalog)) = self.current() else {
            return false;
        };
        profile == expected_profile
            && paths.agents() == key.agents
            && Some(entity) == key.catalog
            && catalog.revision == key.catalog_revision
    }
}

fn prepare(
    mut jobs: Query<
        (
            Entity,
            &AcpInstallRequest,
            &AcpInstallKey,
            &mut AcpInstallJob,
        ),
        (Without<PackageStarted>, Without<Retiring>),
    >,
    mut commands: Commands,
) {
    for (entity, request, key, mut job) in &mut jobs {
        if let Some(agent) = &request.selected_agent {
            let package = commands
                .spawn((
                    Name::new(format!("Prepare ACP package {}", request.agent_id)),
                    vmux_ecs::Operation::bundle("acp.package.prepare").unwrap(),
                    vmux_ecs::OperationRetained,
                    vmux_ecs::OperationTarget::new(entity),
                    package::Request {
                        agent: agent.clone(),
                        version: key.version.clone(),
                        store: vmux_artifact::store::PackageStore::at(request.agents.clone()),
                    },
                ))
                .id();
            job.package = Some(package);
        } else {
            commands.entity(entity).insert(AgentReady(Err(format!(
                "agent not in ACP registry: {}",
                request.agent_id
            ))));
        }
        commands
            .entity(entity)
            .remove::<AcpInstallRequest>()
            .insert(PackageStarted);
    }
}

fn prepared(
    mut jobs: Query<(Entity, &mut AcpInstallJob), Without<Retiring>>,
    packages: Query<&package::Prepared, With<package::Released>>,
    mut commands: Commands,
) {
    for (entity, mut job) in &mut jobs {
        let Some(package) = job.package else {
            continue;
        };
        let Ok(result) = packages.get(package) else {
            continue;
        };
        commands.entity(entity).insert(AgentReady(result.0.clone()));
        commands.entity(package).despawn();
        job.package = None;
    }
}

fn environment(
    mut jobs: Query<
        (
            Entity,
            &AcpInstallKey,
            &mut AcpInstallJob,
            Option<&AgentReady>,
        ),
        Without<Retiring>,
    >,
    workers: Res<vmux_job::BlockingRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    for (entity, key, mut job, ready) in &mut jobs {
        if job.task.is_some() || job.outcome.is_some() {
            continue;
        }
        let Some(ready) = ready else {
            continue;
        };
        let agent = ready.0.clone();
        let agent_id = key.agent_id.clone();
        let application_data = key
            .agents
            .parent()
            .unwrap_or(key.agents.as_path())
            .to_path_buf();
        let shell = key.shell.clone();
        match vmux_job::BlockingRuntimeOps(&workers).spawn_process(wake.clone(), move || {
            AcpInstallResult {
                agent,
                login_env: crate::host::onboarding::AgentKey(&agent_id).environment(
                    vmux_process::LoginShellEnvironment::get(&shell),
                    &application_data,
                ),
            }
        }) {
            Ok(task) => {
                job.task = Some(task);
                commands.entity(entity).remove::<AgentReady>();
            }
            Err(vmux_job::blocking::SpawnError::Full) => {}
            Err(error) => {
                job.outcome = Some(AcpInstallOutcome {
                    launch: Err(error.to_string()),
                });
                commands.entity(entity).remove::<AgentReady>();
            }
        }
    }
}

fn poll(
    mut jobs: Query<
        (
            Entity,
            &AcpInstallKey,
            &mut AcpInstallJob,
            &mut InstallState,
            Option<&AcpInstallWaiters>,
        ),
        Without<package::Request>,
    >,
    packages: Query<(), With<package::Released>>,
    progress: Query<&InstallState, With<package::Request>>,
    sessions: Query<
        (
            &vmux_session::SessionId,
            &vmux_session::AgentId,
            &AcpInstallWaiter,
        ),
        Without<crate::host::page_opener::RetryRequested>,
    >,
    context: InstallContext,
    mut commands: Commands,
) {
    for (entity, key, mut job, mut state, waiters) in &mut jobs {
        if !context.accepts(key) || waiters.is_none_or(|waiters| waiters.iter().next().is_none()) {
            commands.entity(entity).insert(Retiring);
            if let Some(package) = job.package {
                commands
                    .entity(package)
                    .insert(vmux_ecs::OperationState::Canceled);
                if packages.contains(package) {
                    commands.entity(package).despawn();
                    job.package = None;
                }
            }
            if let Some(task) = &mut job.task {
                task.cancel();
                if task.is_finished() {
                    job.task.take();
                }
            }
            if job.package.is_none() && job.task.is_none() {
                job.outcome = Some(AcpInstallOutcome {
                    launch: Err("agent installation canceled".into()),
                });
            }
            continue;
        }
        if let Some(package) = job.package
            && let Ok(progress) = progress.get(package)
            && *state != *progress
        {
            *state = progress.clone();
            if let Some(waiters) = waiters {
                for waiter_entity in waiters.iter() {
                    if let Ok((sid, agent_id, waiter)) = sessions.get(waiter_entity)
                        && super::installer::AcpInstallWaiterOps(waiter).matches(sid, agent_id)
                    {
                        commands
                            .entity(waiter_entity)
                            .insert(vmux_session::Preparation {
                                phase: vmux_session::PreparationPhase::Installing,
                                detail: state.message.clone(),
                                percent: state.pct,
                            });
                    }
                }
            }
        }
        if let Some(result) = job.task.as_mut().and_then(|task| task.poll()) {
            job.task.take();
            match result {
                Ok(result) => {
                    commands.entity(entity).insert(result);
                }
                Err(_) => {
                    job.outcome = Some(AcpInstallOutcome {
                        launch: Err("agent installation failed unexpectedly".into()),
                    });
                }
            }
        }
    }
}

fn cancel(trigger: On<Remove<ProcessAnchor>>, mut commands: Commands) {
    if let Ok(mut entity) = commands.get_entity(trigger.event_target()) {
        entity.remove::<(
            AcpInstallWaiter,
            AcpLaunchStarted,
            AcpSpawnQueued,
            AcpInstallRequest,
            vmux_tool::McpResolveRequest,
            vmux_tool::McpResolveResult,
        )>();
    }
}
