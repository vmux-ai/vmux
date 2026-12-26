use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Entity, IntoScheduleConfigs, MessageWriter, Query, RelationshipTarget, Res, Single,
    With, Without,
};
use bevy_ecs::system::SystemParam;
use vmux_ecs::profile::{ActiveProfileQuery, ProfilePaths};
use vmux_ecs::service::{ServiceConnected, ServiceRequest};
use vmux_ecs::session::{AgentId, RunState, Session, SessionId, SessionMcpScope};
use vmux_ecs::{Cwd, ProcessAnchor};
use vmux_feature::settings::DefaultShell;

use super::{InstallContext, InstallPhase};
use crate::AcpSessionId;
use crate::host::acp::environment::AcpEnvironment;
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};
use crate::host::acp::installer::SpawnMessage;
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallOutcome, AcpInstallTaskOutcome, AcpInstallWaiter,
    AcpInstallWaiters, AcpLaunch, AcpPackageChanged, AcpSpawnQueued,
};

pub(super) struct DeliveryPlugin;

impl Plugin for DeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve, prepare_mcp, deliver_failures, deliver)
                .chain()
                .in_set(InstallPhase::Delivery),
        );
    }
}

#[derive(SystemParam)]
struct McpResolution<'w, 's> {
    profiles: Query<'w, 's, ActiveProfileQuery>,
    registry: Option<Res<'w, vmux_tool::McpRegistryInstalled>>,
}

impl McpResolution<'_, '_> {
    fn paths(&self) -> Option<&ProfilePaths> {
        self.registry.as_ref()?;
        self.profiles
            .single()
            .ok()
            .map(|current| &current.directories.0)
    }

    fn enabled(&self) -> bool {
        self.paths().is_some()
    }
}

fn resolve(
    mut jobs: Query<(
        Entity,
        &AcpInstallKey,
        &AcpInstallTaskOutcome,
        &mut AcpInstallJob,
    )>,
    context: InstallContext,
    mut package_changes: MessageWriter<AcpPackageChanged>,
    mut commands: Commands,
) {
    for (entity, key, result, mut job) in &mut jobs {
        commands.entity(entity).remove::<AcpInstallTaskOutcome>();
        if !context.accepts(key) {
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
                env: AcpEnvironment::build(
                    agent.env.clone(),
                    &result.login_env,
                    agent.path_prepend.clone(),
                )
                .into(),
            }),
            Err(_) if !key.fallback_command.is_empty() => Ok(AcpLaunch {
                command: key.fallback_command.clone(),
                args: key.fallback_args.clone(),
                env: AcpEnvironment::build(key.fallback_env.clone(), &result.login_env, None)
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
    mcp: McpResolution,
    jobs: Query<&AcpInstallJob>,
    waiters: Query<
        (Entity, &SessionId, &AgentId, &Cwd, &AcpInstallWaiter),
        (
            With<Session>,
            Without<crate::host::page_opener::RetryRequested>,
            Without<vmux_tool::McpResolveRequest>,
            Without<vmux_tool::McpResolveOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    let Some(paths) = mcp.paths() else {
        return;
    };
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
            .insert(vmux_tool::McpResolveRequest {
                config_dir: paths.config(),
                profile_dir: paths.profile(),
                cwd: Some(cwd.0.clone()),
                agent_id: Some(agent.0.clone()),
                env: launch.env.clone(),
            });
    }
}

fn deliver_failures(
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut jobs: Query<(Entity, &mut AcpInstallJob, Option<&AcpInstallWaiters>)>,
    mut waiters: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            &AcpInstallWaiter,
            &mut RunState,
        ),
        (
            With<Session>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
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
                        vmux_ecs::session::RunError(format!("ACP installation failed: {message}")),
                        vmux_ecs::session::Preparation::default(),
                    ))
                    .remove::<(
                        AcpInstallWaiter,
                        vmux_tool::McpResolveRequest,
                        vmux_tool::McpResolveOutcome,
                        vmux_ecs::session::TranscriptLoading,
                    )>();
            }
        }
        commands.entity(job_entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct DeliveryRuntime<'w> {
    default_shell: Option<Res<'w, DefaultShell>>,
    env_config: Option<Res<'w, AcpEnvConfig>>,
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
}

fn deliver(
    mcp: McpResolution,
    connected: Option<Single<(), With<ServiceConnected>>>,
    runtime: DeliveryRuntime,
    mut jobs: Query<(Entity, &mut AcpInstallJob, Option<&AcpInstallWaiters>)>,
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
        (
            With<Session>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
    >,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let has_profile = mcp.enabled();
    for (job_entity, mut job, related) in &mut jobs {
        if !job
            .outcome
            .as_ref()
            .is_some_and(|outcome| outcome.launch.is_ok())
        {
            continue;
        }
        let related = related
            .map(|related| related.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut has_waiters = false;
        let mut waiting_mcp = false;
        for entity in &related {
            let Ok((sid, agent, _, _, _, waiter, resolved, _, _)) = waiters.get(*entity) else {
                continue;
            };
            if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
                continue;
            }
            has_waiters = true;
            waiting_mcp |= has_profile && resolved.is_none();
        }
        if (has_waiters && connected.is_none()) || waiting_mcp {
            continue;
        }
        let Some(AcpInstallOutcome { launch: Ok(launch) }) = job.outcome.take() else {
            continue;
        };
        for entity in related {
            let Ok((sid, agent, cwd, anchor, resume, waiter, resolved, mcp_scope, mut state)) =
                waiters.get_mut(entity)
            else {
                continue;
            };
            if waiter.sid != sid.0 || waiter.agent_id != agent.0 {
                continue;
            }
            let managed_mcp_servers = ManagedMcpList::from_resolved(resolved, mcp_scope).0;
            let resolved_env = runtime
                .env_config
                .as_deref()
                .cloned()
                .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
            let spawn = SpawnMessage {
                launch: launch.clone(),
                default_shell: runtime
                    .default_shell
                    .as_deref()
                    .map(|shell| shell.0.clone()),
                env_config: resolved_env,
            };
            let msg = spawn.build(sid, agent, cwd, anchor, resume, managed_mcp_servers);
            service_requests.write(ServiceRequest(msg));
            *state = RunState::Idle;
            commands
                .entity(entity)
                .insert((
                    AcpSpawnQueued,
                    vmux_ecs::session::Preparation {
                        phase: vmux_ecs::session::PreparationPhase::Preparing,
                        ..Default::default()
                    },
                ))
                .remove::<(AcpInstallWaiter, vmux_tool::McpResolveOutcome)>();
        }
        commands.entity(job_entity).despawn();
        if let Some(wake) = &runtime.wake {
            wake.0.wake_by_ref();
        }
    }
}

struct ManagedMcpList(Vec<vmux_api::protocol::ManagedMcpServer>);

impl ManagedMcpList {
    fn from_resolved(
        resolved: Option<&vmux_tool::McpResolveOutcome>,
        mcp_scope: Option<&SessionMcpScope>,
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
    use vmux_api::protocol::{ClientMessage, ManagedMcpServer, ManagedMcpTransport, ProcessId};
    use vmux_ecs::service::ServiceConnected;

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
            ProcessAnchor(ProcessId::new()),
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
                ProcessAnchor(ProcessId::new()),
                RunState::Idle,
                vmux_ecs::session::TranscriptLoading,
                AcpInstallWaiter {
                    job,
                    sid: "s2".into(),
                    agent_id: "claude-acp".into(),
                },
            ))
            .id();

        app.update();

        assert!(
            app.world()
                .get::<vmux_ecs::session::TranscriptLoading>(session)
                .is_none()
        );
        assert_eq!(
            app.world().get::<RunState>(session),
            Some(&RunState::Errored)
        );
    }
}
