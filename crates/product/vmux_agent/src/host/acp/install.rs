use super::*;
use crate::host::acp::registry::{Catalog, CatalogSource};
use crate::host::onboarding::AgentKey;
use crate::host::page_opener::RetryRequested;
use crate::platform::CredentialRead;
use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, On, Query, Remove, Res, SystemSet, With, Without};
use vmux_contract::session::{AgentId, Preparation, PreparationPhase, SessionId};
use vmux_job::worker::{Lane, SpawnError, WorkerTask};
use vmux_os::installer::store::PackageStore;
use vmux_process::LoginShellEnvironment;
use vmux_profile::ActiveProfileQuery;

mod delivery;
mod setup;

pub(super) struct InstallPlugin;

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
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

#[derive(Component, Clone, PartialEq, Eq)]
struct ActiveInstallCatalog {
    profile: Entity,
    agents: PathBuf,
    catalog: Entity,
    revision: u64,
    loading: bool,
}

impl
    TryFrom<(
        Entity,
        &vmux_profile::Paths,
        (Entity, &Catalog, &CatalogSource),
        &crate::policy::AcpRegistryPolicy,
    )> for ActiveInstallCatalog
{
    type Error = ();

    fn try_from(
        (profile, paths, (catalog, state, source), policy): (
            Entity,
            &vmux_profile::Paths,
            (Entity, &Catalog, &CatalogSource),
            &crate::policy::AcpRegistryPolicy,
        ),
    ) -> Result<Self, Self::Error> {
        if !state.ready
            || source.profile != Some(profile)
            || source.cache != paths.data.join("agents").join("registry.json")
            || source.url != policy.url
        {
            return Err(());
        }
        Ok(Self {
            profile,
            agents: paths.data.join("agents"),
            catalog,
            revision: state.revision,
            loading: state.loading,
        })
    }
}

fn prepare(
    mut jobs: Query<
        (
            Entity,
            &PendingAcpInstall,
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
                    vmux_ecs::OperationBundle::named("acp.package.prepare"),
                    vmux_ecs::OperationRetained,
                    vmux_ecs::OperationTarget::new(entity),
                    package::PendingInstall {
                        agent: agent.clone(),
                        version: key.version.clone(),
                        store: PackageStore::from(request.agents.clone()),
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
            .remove::<PendingAcpInstall>()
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
    workers: Res<vmux_job::WorkerRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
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
        match WorkerTask::try_from((&workers.0, Lane::Process, wake.clone(), move || {
            let mut login_env = LoginShellEnvironment::from(shell.as_str()).entries.to_vec();
            if let Some(variable) = Option::<&'static str>::from(AgentKey(&agent_id)) {
                match CredentialRead::try_from((application_data.as_path(), variable))
                    .map(|value| value.0)
                {
                    Ok(Some(value)) => login_env.push((variable.into(), value)),
                    Ok(None) => {}
                    Err(error) => tracing::warn!("ACP credential could not be read: {error}"),
                }
            }
            AcpInstallTaskOutcome { agent, login_env }
        })) {
            Ok(task) => {
                job.task = Some(task);
                commands.entity(entity).remove::<AgentReady>();
            }
            Err(SpawnError::Full) => {}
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
        Without<package::PendingInstall>,
    >,
    packages: Query<(), With<package::Released>>,
    progress: Query<&InstallState, With<package::PendingInstall>>,
    sessions: Query<(&SessionId, &AgentId, &AcpInstallWaiter), Without<RetryRequested>>,
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policies: Query<&crate::policy::AcpRegistryPolicy>,
    mut commands: Commands,
) {
    let active = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policies.single().ok())
        .and_then(|((current, catalog), policy)| {
            ActiveInstallCatalog::try_from((
                current.entity,
                &current.directories.0,
                catalog,
                policy,
            ))
            .ok()
        });
    for (entity, key, mut job, mut state, waiters) in &mut jobs {
        let accepted = key.profile.is_none_or(|expected_profile| {
            active.as_ref().is_some_and(|active| {
                active.profile == expected_profile
                    && active.agents == key.agents
                    && Some(active.catalog) == key.catalog
                    && active.revision == key.catalog_revision
            })
        });
        if !accepted || waiters.is_none_or(|waiters| waiters.iter().next().is_none()) {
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
                let () = (&mut *task).into();
                if bool::from(&*task) {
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
                        && waiter.sid == sid.0
                        && waiter.agent_id == agent_id.0
                    {
                        commands.entity(waiter_entity).insert(Preparation {
                            phase: PreparationPhase::Installing,
                            detail: state.message.clone(),
                            percent: state.pct,
                        });
                    }
                }
            }
        }
        if let Some(result) = job.task.as_mut().and_then(|task| task.next()) {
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
    commands.entity(trigger.event_target()).try_remove::<(
        AcpInstallWaiter,
        AcpLaunchStarted,
        AcpSpawnQueued,
        PendingAcpInstall,
        vmux_tool::PendingMcpResolve,
        vmux_tool::McpResolveOutcome,
    )>();
}
