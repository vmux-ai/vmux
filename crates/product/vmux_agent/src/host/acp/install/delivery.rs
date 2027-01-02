use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, MessageWriter, Populated, Query,
    RelationshipTarget, Res, Single, SystemSet, With, Without,
};
use vmux_api::protocol::{ClientMessage, ManagedMcpServer};
use vmux_contract::session::{
    AgentId, Preparation, PreparationPhase, RunError, RunState, Session, SessionId, SessionMcpScope,
};
use vmux_ecs::{Cwd, ProcessAnchor};
use vmux_manifest::settings::DefaultShell;
use vmux_profile::ActiveProfileQuery;
use vmux_transport::{ServiceConnected, ServiceRequest};

use super::{ActiveInstallCatalog, InstallPhase};
use crate::AcpSessionId;
use crate::host::acp::environment::AcpEnvironment;
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};
use crate::host::acp::installer::SpawnMessage;
use crate::host::acp::registry::{Catalog, CatalogSource};
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallOutcome, AcpInstallTaskOutcome, AcpInstallWaiter,
    AcpInstallWaiters, AcpLaunch, AcpPackageChanged, AcpSpawnQueued,
};
use crate::host::page_opener::RetryRequested;
use crate::policy::AcpRegistryPolicy;

pub(super) struct DeliveryPlugin;

impl Plugin for DeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DeliveryPhase::Prepare, DeliveryPhase::Emit)
                .chain()
                .in_set(InstallPhase::Delivery),
        )
        .add_systems(
            Update,
            (resolve, prepare_mcp, deliver_failures)
                .chain()
                .in_set(DeliveryPhase::Prepare),
        )
        .add_systems(
            Update,
            (mark_ready_deliveries, deliver)
                .chain()
                .in_set(DeliveryPhase::Emit),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DeliveryPhase {
    Prepare,
    Emit,
}

fn resolve(
    mut jobs: Populated<(
        Entity,
        &AcpInstallKey,
        &AcpInstallTaskOutcome,
        &mut AcpInstallJob,
    )>,
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policies: Query<&AcpRegistryPolicy>,
    mut package_changes: MessageWriter<AcpPackageChanged>,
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
    for (entity, key, result, mut job) in &mut jobs {
        commands.entity(entity).remove::<AcpInstallTaskOutcome>();
        let accepted = key.profile.is_none_or(|expected_profile| {
            active.as_ref().is_some_and(|active| {
                active.profile == expected_profile
                    && active.agents == key.agents
                    && Some(active.catalog) == key.catalog
                    && active.revision == key.catalog_revision
            })
        });
        if !accepted {
            job.outcome = Some(AcpInstallOutcome {
                launch: Err("agent installation canceled".into()),
            });
            continue;
        }
        let package_added = result.agent.as_ref().is_ok_and(|agent| agent.package_added);
        let launch = match &result.agent {
            Ok(agent) => Ok(AcpLaunch {
                command: agent.command.clone(),
                args: agent.args.clone(),
                env: AcpEnvironment::from((
                    agent.env.clone(),
                    result.login_env.as_slice(),
                    agent.path_prepend.clone(),
                ))
                .into(),
            }),
            Err(_) if !key.fallback_command.is_empty() => Ok(AcpLaunch {
                command: key.fallback_command.clone(),
                args: key.fallback_args.clone(),
                env: AcpEnvironment::from((
                    key.fallback_env.clone(),
                    result.login_env.as_slice(),
                    None,
                ))
                .into(),
            }),
            Err(error) => Err(error.clone()),
        };
        job.outcome = Some(AcpInstallOutcome { launch });
        if package_added {
            package_changes.write(AcpPackageChanged {
                agent_id: key.agent_id.clone(),
            });
        }
    }
}

fn prepare_mcp(
    profiles: Query<ActiveProfileQuery>,
    registry: Option<Res<vmux_tool::McpRegistryInstalled>>,
    jobs: Query<&AcpInstallJob>,
    waiters: Query<
        (Entity, &SessionId, &AgentId, &Cwd, &AcpInstallWaiter),
        (
            With<Session>,
            Without<RetryRequested>,
            Without<vmux_tool::PendingMcpResolve>,
            Without<vmux_tool::McpResolveOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    if registry.is_none() {
        return;
    }
    let Ok(profile) = profiles.single() else {
        return;
    };
    let paths = &profile.directories.0;
    for (entity, sid, agent, cwd, waiter) in &waiters {
        if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
            continue;
        }
        let Ok(job) = jobs.get(waiter.job) else {
            continue;
        };
        let Some(outcome) = &job.outcome else {
            continue;
        };
        let Ok(launch) = &outcome.launch else {
            continue;
        };
        commands
            .entity(entity)
            .insert(vmux_tool::PendingMcpResolve {
                config_dir: paths.config.clone(),
                profile_dir: PathBuf::from(vmux_profile::StateDirectory(paths)),
                cwd: Some(cwd.0.clone()),
                agent_id: Some(agent.0.clone()),
                env: launch.env.clone(),
            });
    }
}

fn deliver_failures(
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut jobs: Populated<(Entity, &mut AcpInstallJob, Option<&AcpInstallWaiters>)>,
    mut waiters: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            &AcpInstallWaiter,
            &mut RunState,
        ),
        (With<Session>, Without<RetryRequested>),
    >,
    mut commands: Commands,
) {
    for (job_entity, mut job, related) in &mut jobs {
        if !job
            .outcome
            .as_ref()
            .is_some_and(|outcome| outcome.launch.is_err())
        {
            continue;
        }
        let Some(AcpInstallOutcome {
            launch: Err(message),
        }) = job.outcome.take()
        else {
            continue;
        };
        if let Some(related) = related {
            for entity in related.iter() {
                let Ok((_, sid, agent, waiter, mut state)) = waiters.get_mut(entity) else {
                    continue;
                };
                if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
                    continue;
                }
                *state = RunState::Errored;
                commands
                    .entity(entity)
                    .insert((
                        RunError(format!("ACP installation failed: {message}")),
                        Preparation::default(),
                    ))
                    .remove::<(
                        AcpInstallWaiter,
                        vmux_tool::PendingMcpResolve,
                        vmux_tool::McpResolveOutcome,
                        vmux_ecs::Loading,
                    )>();
            }
        }
        commands.entity(job_entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReadyForDelivery;

fn mark_ready_deliveries(
    connected: Option<Single<(), With<ServiceConnected>>>,
    profiles: Query<ActiveProfileQuery>,
    mcp_registry: Option<Res<vmux_tool::McpRegistryInstalled>>,
    jobs: Query<(Entity, &AcpInstallJob, Option<&AcpInstallWaiters>), Without<ReadyForDelivery>>,
    waiters: Query<
        (
            &SessionId,
            &AgentId,
            &AcpInstallWaiter,
            Option<&vmux_tool::McpResolveOutcome>,
        ),
        (With<Session>, Without<RetryRequested>),
    >,
    mut commands: Commands,
) {
    let has_profile = mcp_registry.is_some() && profiles.single().is_ok();
    for (job_entity, job, related) in &jobs {
        if !job
            .outcome
            .as_ref()
            .is_some_and(|outcome| outcome.launch.is_ok())
        {
            continue;
        }
        let mut has_waiters = false;
        let mut waiting_mcp = false;
        if let Some(related) = related {
            for entity in related.iter() {
                let Ok((sid, agent, waiter, resolved)) = waiters.get(entity) else {
                    continue;
                };
                if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
                    continue;
                }
                has_waiters = true;
                waiting_mcp |= has_profile && resolved.is_none();
            }
        }
        if (has_waiters && connected.is_none()) || waiting_mcp {
            continue;
        }
        commands.entity(job_entity).insert(ReadyForDelivery);
    }
}

fn deliver(
    default_shells: Query<&DefaultShell>,
    env_config: Option<Res<AcpEnvConfig>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut jobs: Populated<
        (Entity, &mut AcpInstallJob, Option<&AcpInstallWaiters>),
        With<ReadyForDelivery>,
    >,
    mut waiters: Query<
        (
            &SessionId,
            &AgentId,
            &Cwd,
            &ProcessAnchor,
            Option<&AcpSessionId>,
            &AcpInstallWaiter,
            Option<&vmux_tool::McpResolveOutcome>,
            Option<&SessionMcpScope>,
            &mut RunState,
        ),
        (With<Session>, Without<RetryRequested>),
    >,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (job_entity, mut job, related) in &mut jobs {
        let Some(AcpInstallOutcome { launch: Ok(launch) }) = job.outcome.take() else {
            continue;
        };
        let related = related
            .map(|related| related.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for entity in related {
            let Ok((sid, agent, cwd, anchor, resume, waiter, resolved, mcp_scope, mut state)) =
                waiters.get_mut(entity)
            else {
                continue;
            };
            if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
                continue;
            }
            let managed_mcp_servers = ManagedMcpList::from((resolved, mcp_scope)).0;
            let resolved_env = env_config
                .as_deref()
                .cloned()
                .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
            let msg = ClientMessage::from(SpawnMessage {
                launch: &launch,
                default_shell: default_shells.iter().next().map(|shell| shell.0.clone()),
                env_config: resolved_env,
                session_id: sid,
                agent_id: agent,
                cwd,
                anchor,
                resume,
                managed_mcp_servers,
            });
            service_requests.write(ServiceRequest(msg));
            *state = RunState::Idle;
            commands
                .entity(entity)
                .insert((
                    AcpSpawnQueued,
                    Preparation {
                        phase: PreparationPhase::Preparing,
                        ..Default::default()
                    },
                ))
                .remove::<(AcpInstallWaiter, vmux_tool::McpResolveOutcome)>();
        }
        commands.entity(job_entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

struct ManagedMcpList(Vec<ManagedMcpServer>);

impl
    From<(
        Option<&vmux_tool::McpResolveOutcome>,
        Option<&SessionMcpScope>,
    )> for ManagedMcpList
{
    fn from(
        (resolved, mcp_scope): (
            Option<&vmux_tool::McpResolveOutcome>,
            Option<&SessionMcpScope>,
        ),
    ) -> Self {
        let servers = resolved.map_or_else(Vec::new, |result| {
            result
                .managed
                .iter()
                .filter(|server| {
                    mcp_scope.is_none_or(|scope| {
                        !scope
                            .disabled_servers
                            .iter()
                            .any(|entry| entry == &server.name)
                    })
                })
                .cloned()
                .collect()
        });
        Self(servers)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy_ecs::prelude::*;
    use vmux_api::protocol::{ClientMessage, ManagedMcpTransport, ProcessId};
    use vmux_transport::ServiceConnected;

    use super::*;

    #[test]
    fn deliver_filters_managed_mcp_servers_by_session_mcp_scope() {
        let mut app = App::new();
        app.add_message::<ServiceRequest>()
            .add_message::<AcpPackageChanged>()
            .add_plugins(DeliveryPlugin);
        app.world_mut().spawn(ServiceConnected);
        let job = app
            .world_mut()
            .spawn(AcpInstallJob {
                package: None,
                task: None,
                outcome: Some(AcpInstallOutcome {
                    launch: Ok(AcpLaunch {
                        command: "agent".into(),
                        args: Vec::new(),
                        env: Vec::new(),
                    }),
                }),
            })
            .id();
        app.world_mut().spawn((
            Session,
            SessionId("s1".into()),
            AgentId("claude-acp".into()),
            Cwd(PathBuf::from("/tmp")),
            ProcessAnchor(ProcessId::default()),
            RunState::Idle,
            AcpInstallWaiter {
                job,
                sid: "s1".into(),
                agent_id: "claude-acp".into(),
            },
            SessionMcpScope {
                disabled_servers: vec!["notion".into()],
            },
            vmux_tool::McpResolveOutcome {
                managed: vec![
                    ManagedMcpServer {
                        name: "linear".into(),
                        transport: ManagedMcpTransport::Http,
                        url: Some("https://mcp.linear.app/mcp".into()),
                        ..Default::default()
                    },
                    ManagedMcpServer {
                        name: "notion".into(),
                        transport: ManagedMcpTransport::Http,
                        url: Some("https://mcp.notion.com/mcp".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ));

        app.update();

        let requests: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(requests.len(), 1);
        let ClientMessage::SpawnAcpAgentWithMcp(spawn) = &requests[0].0 else {
            panic!("expected SpawnAcpAgentWithMcp");
        };
        let names: Vec<&str> = spawn
            .managed_mcp_servers
            .iter()
            .map(|server| server.name.as_str())
            .collect();
        assert_eq!(names, vec!["linear"]);
    }

    #[test]
    fn install_failure_clears_transcript_loading_on_waiting_session() {
        let mut app = App::new();
        app.add_message::<ServiceRequest>()
            .add_message::<AcpPackageChanged>()
            .add_plugins(DeliveryPlugin);
        app.world_mut().spawn(ServiceConnected);
        let job = app
            .world_mut()
            .spawn(AcpInstallJob {
                package: None,
                task: None,
                outcome: Some(AcpInstallOutcome {
                    launch: Err("download failed".into()),
                }),
            })
            .id();
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("s2".into()),
                AgentId("claude-acp".into()),
                Cwd(PathBuf::from("/tmp")),
                ProcessAnchor(ProcessId::default()),
                RunState::Idle,
                vmux_ecs::Loading,
                AcpInstallWaiter {
                    job,
                    sid: "s2".into(),
                    agent_id: "claude-acp".into(),
                },
            ))
            .id();

        app.update();

        assert!(app.world().get::<vmux_ecs::Loading>(session).is_none());
        assert_eq!(
            app.world().get::<RunState>(session),
            Some(&RunState::Errored)
        );
    }
}
