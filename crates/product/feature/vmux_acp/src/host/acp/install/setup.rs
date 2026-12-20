use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, Has, MessageReader, Name, Query, Res, With, Without,
};
use vmux_ecs::EntityTarget;
use vmux_layout::settings::DefaultShell;
use vmux_session::{AgentId, RunError, RunState, Session, SessionId};

use crate::AgentSettings;

use super::{InstallContext, InstallPhase};
use crate::host::acp::registry::RegistryAgent;
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallRequest, AcpInstallWaiter, AcpLaunchStarted,
    InstallState, Retiring,
};
use crate::host::local_models::LocalAgentPolicy;

pub(super) struct SetupPlugin;

impl Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (invalidate, queue, start)
                .chain()
                .in_set(InstallPhase::Setup),
        );
    }
}

#[derive(bevy_ecs::prelude::Component)]
struct OfflineBlocked;

fn queue(
    mut commands: Commands,
    mut sessions: Query<
        (
            Entity,
            &AgentId,
            Has<vmux_session::BackgroundWorkflow>,
            Has<OfflineBlocked>,
            Option<&mut RunState>,
        ),
        (
            With<Session>,
            Without<AcpLaunchStarted>,
            Without<AcpInstallRequest>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
    >,
    targets: Query<&EntityTarget<Session>>,
    definitions: Query<(&RegistryAgent, &ChildOf)>,
    context: InstallContext,
    focused: vmux_layout::stack::FocusedStack,
    queues: vmux_session::QueuedPrompts,
    local_policy: LocalAgentPolicy,
    settings: Option<Res<AgentSettings>>,
    default_shell: Option<Res<DefaultShell>>,
) {
    let Some(settings) = settings else {
        return;
    };
    let Some((profile_entity, paths, catalog_entity, catalog)) = context.current() else {
        return;
    };
    if catalog.loading {
        return;
    }
    let agents = paths.agents();
    let shell = default_shell
        .as_deref()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| DefaultShell::default().0);
    let focused_session = focused
        .as_ref()
        .and_then(|focused| focused.stack)
        .and_then(|stack| targets.get(stack).ok())
        .map(|target| vmux_ecs::EntityTargetOps(*target).entity());
    for (entity, agent_id, is_background, offline_blocked, run_state) in &mut sessions {
        if !is_background && queues.empty(entity) && focused_session != Some(entity) {
            continue;
        }
        if local_policy.blocks_session(entity, &agent_id.0) {
            if !offline_blocked {
                if let Some(mut state) = run_state {
                    *state = RunState::Errored;
                }
                commands.entity(entity).insert((
                    OfflineBlocked,
                    RunError(vmux_ui::i18n::translate("space-offline-blocked-error")),
                ));
            }
            continue;
        }
        if offline_blocked {
            if let Some(mut state) = run_state
                && matches!(*state, RunState::Errored)
            {
                *state = RunState::Idle;
            }
            commands
                .entity(entity)
                .remove::<(OfflineBlocked, RunError)>();
        }
        let fallback = settings
            .acp
            .iter()
            .find(|config| config.id == agent_id.0)
            .cloned();
        let request = AcpInstallRequest {
            profile: Some(profile_entity),
            agents: agents.clone(),
            catalog: Some(catalog_entity),
            catalog_revision: catalog.revision,
            selected_agent: definitions.iter().find_map(|(definition, parent)| {
                (parent.parent() == catalog_entity && definition.id == agent_id.0)
                    .then(|| definition.clone())
            }),
            agent_id: agent_id.0.clone(),
            fallback,
            shell: shell.clone(),
        };
        commands.entity(entity).insert(request);
    }
}

fn start(
    mut requests: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            &AcpInstallRequest,
            Option<&mut RunState>,
        ),
        (
            Without<AcpLaunchStarted>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
    >,
    jobs: Query<(Entity, &AcpInstallKey, Has<Retiring>)>,
    mut commands: Commands,
) {
    let mut active_jobs: Vec<_> = jobs
        .iter()
        .map(|(entity, key, retiring)| (key.clone(), entity, retiring))
        .collect();
    for (entity, session_id, agent_id, request, state) in &mut requests {
        if request.agent_id != agent_id.0 {
            commands.entity(entity).remove::<AcpInstallRequest>();
            continue;
        }
        let key = super::super::installer::AcpInstallRequestOps(request).key();
        let job = match active_jobs.iter().find(|(active, _, _)| active == &key) {
            Some((_, _, true)) => continue,
            Some((_, job, false)) => *job,
            None => {
                let job = commands
                    .spawn((
                        Name::new(format!("ACP install: {}", request.agent_id)),
                        key.clone(),
                        request.clone(),
                        InstallState::preparing(),
                        AcpInstallJob {
                            package: None,
                            task: None,
                            outcome: None,
                        },
                    ))
                    .id();
                active_jobs.push((key, job, false));
                job
            }
        };
        if let Some(mut state) = state {
            *state = RunState::Idle;
        }
        commands
            .entity(entity)
            .remove::<AcpInstallRequest>()
            .insert((
                AcpLaunchStarted,
                AcpInstallWaiter {
                    job,
                    sid: session_id.0.clone(),
                    agent_id: agent_id.0.clone(),
                },
                vmux_session::Preparation {
                    phase: vmux_session::PreparationPhase::Installing,
                    detail: vmux_ui::i18n::translate("agent-preparing"),
                    percent: None,
                },
            ));
    }
}

fn invalidate(
    mut swaps: MessageReader<vmux_ecs::agent::SwapStackSession>,
    targets: Query<&EntityTarget<Session>>,
    waiters: Query<(Entity, &SessionId, &AgentId, &AcpInstallWaiter)>,
    requests: Query<(Entity, &AcpInstallRequest)>,
    jobs: Query<&AcpInstallKey>,
    context: InstallContext,
    mut commands: Commands,
) {
    let mut swapping = std::collections::HashSet::new();
    for request in swaps.read() {
        if let Ok(target) = targets.get(request.stack) {
            swapping.insert(vmux_ecs::EntityTargetOps(*target).entity());
        }
    }
    for (entity, request) in &requests {
        if swapping.contains(&entity)
            || !context.accepts(&super::super::installer::AcpInstallRequestOps(request).key())
        {
            commands.entity(entity).remove::<AcpInstallRequest>();
        }
    }
    for (entity, sid, agent, waiter) in &waiters {
        if swapping.contains(&entity)
            || !super::super::installer::AcpInstallWaiterOps(waiter).matches(sid, agent)
            || !jobs.get(waiter.job).is_ok_and(|key| context.accepts(key))
        {
            commands.entity(entity).remove::<(
                AcpInstallWaiter,
                AcpLaunchStarted,
                vmux_tool::McpResolveRequest,
                vmux_tool::McpResolveResult,
            )>();
        }
    }
}
