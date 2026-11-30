use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs, MessageWriter, Plugin, Query, RelationshipTarget,
    Res, Single, Update, With, Without,
};
use vmux_ecs::profile::CurrentProfile;
use vmux_ecs::service::{ServiceConnected, ServiceRequest};
use vmux_ecs::{Cwd, ProcessAnchor};
use vmux_session::{AgentId, RunState, Session, SessionId};
use vmux_setting::AppSettings;

use super::{InstallContext, InstallPhase};
use crate::AcpSessionId;
use crate::host::acp::environment::AcpEnvironment;
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallOutcome, AcpInstallResult, AcpInstallWaiter,
    AcpInstallWaiters, AcpLaunch, AcpPackageChanged, AcpSpawnQueued,
};

pub(super) struct DeliveryPlugin;

impl Plugin for DeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve, prepare_mcp, deliver)
                .chain()
                .in_set(InstallPhase::Delivery),
        );
    }
}

fn resolve(
    mut jobs: Query<(
        Entity,
        &AcpInstallKey,
        &AcpInstallResult,
        &mut AcpInstallJob,
    )>,
    context: InstallContext,
    mut package_changes: MessageWriter<AcpPackageChanged>,
    mut commands: Commands,
) {
    for (entity, key, result, mut job) in &mut jobs {
        commands.entity(entity).remove::<AcpInstallResult>();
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
                .into_inner(),
            }),
            Err(_) if !key.fallback_command.is_empty() => Ok(AcpLaunch {
                command: key.fallback_command.clone(),
                args: key.fallback_args.clone(),
                env: AcpEnvironment::build(key.fallback_env.clone(), &result.login_env, None)
                    .into_inner(),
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
    profile: CurrentProfile,
    jobs: Query<&AcpInstallJob>,
    waiters: Query<
        (Entity, &SessionId, &AgentId, &Cwd, &AcpInstallWaiter),
        (
            With<Session>,
            Without<crate::host::page_opener::RetryRequested>,
            Without<vmux_tool::McpResolveRequest>,
            Without<vmux_tool::McpResolveResult>,
        ),
    >,
    mut commands: Commands,
) {
    let Some(paths) = profile.paths() else {
        return;
    };
    for (entity, sid, agent, cwd, waiter) in &waiters {
        if !waiter.matches(sid, agent) {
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

fn deliver(
    profile: CurrentProfile,
    connected: Option<Single<(), With<ServiceConnected>>>,
    settings: Option<Res<AppSettings>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut jobs: Query<(Entity, &mut AcpInstallJob, Option<&AcpInstallWaiters>)>,
    mut waiters: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            &Cwd,
            &ProcessAnchor,
            Option<&AcpSessionId>,
            &AcpInstallWaiter,
            Option<&vmux_tool::McpResolveResult>,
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
    let has_profile = profile.paths().is_some();
    for (job_entity, mut job, related) in &mut jobs {
        let Some(outcome) = &job.outcome else {
            continue;
        };
        let related = related
            .map(|related| related.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let has_waiters = related.iter().any(|entity| {
            waiters
                .get(*entity)
                .is_ok_and(|(_, sid, agent, _, _, _, waiter, _, _)| waiter.matches(sid, agent))
        });
        if has_waiters && outcome.launch.is_ok() && connected.is_none() {
            continue;
        }
        let waiting_mcp = has_profile
            && outcome.launch.is_ok()
            && related.iter().any(|entity| {
                waiters
                    .get(*entity)
                    .is_ok_and(|(_, sid, agent, _, _, _, waiter, resolved, _)| {
                        waiter.matches(sid, agent) && resolved.is_none()
                    })
            });
        if waiting_mcp {
            continue;
        }
        let outcome = job.outcome.take().unwrap();
        for entity in related {
            let Ok((_, sid, agent, cwd, anchor, resume, waiter, resolved, mut state)) =
                waiters.get_mut(entity)
            else {
                continue;
            };
            if !waiter.matches(sid, agent) {
                continue;
            }
            match &outcome.launch {
                Ok(launch) => {
                    let managed_mcp_servers = resolved
                        .map(|result| result.managed.clone())
                        .unwrap_or_default();
                    service_requests.write(ServiceRequest(launch.message_for(
                        sid,
                        agent,
                        cwd,
                        anchor,
                        resume,
                        settings.as_deref(),
                        managed_mcp_servers,
                    )));
                    *state = RunState::Idle;
                    commands
                        .entity(entity)
                        .insert(AcpSpawnQueued)
                        .remove::<(AcpInstallWaiter, vmux_tool::McpResolveResult)>();
                }
                Err(message) => {
                    *state = RunState::Errored;
                    commands
                        .entity(entity)
                        .insert(vmux_session::RunError(message.clone()))
                        .remove::<(
                            AcpInstallWaiter,
                            vmux_tool::McpResolveRequest,
                            vmux_tool::McpResolveResult,
                        )>();
                }
            }
        }
        commands.entity(job_entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
