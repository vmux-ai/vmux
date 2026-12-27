use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, Has, MessageReader, Name, Query, With, Without,
};
use bevy_ecs::system::SystemParam;
use vmux_contract::session::{AgentId, RunError, RunState, Session, SessionId};
use vmux_ecs::EntityTarget;
use vmux_feature::settings::DefaultShell;

use crate::AgentSettings;

use super::{InstallContext, InstallPhase};
use crate::host::acp::registry::RegistryAgent;
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallWaiter, AcpLaunchStarted, InstallState,
    PendingAcpInstall, Retiring,
};
use crate::host::local_models::LocalAgentPolicy;

pub(super) struct SetupPlugin;

impl Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (invalidate, gate_offline, queue, start)
                .chain()
                .in_set(InstallPhase::Setup),
        );
    }
}

#[derive(bevy_ecs::prelude::Component)]
#[component(storage = "SparseSet")]
struct OfflineBlocked;

#[derive(SystemParam)]
struct LaunchEligibility<'w, 's> {
    focused: vmux_contract::layout::stack::FocusedStack<'w, 's>,
    targets: Query<'w, 's, &'static EntityTarget<Session>>,
    queues: vmux_contract::session::QueuedPrompts<'w, 's>,
}

impl LaunchEligibility<'_, '_> {
    fn focused_session(&self) -> Option<Entity> {
        self.focused
            .as_ref()
            .and_then(|focused| focused.stack)
            .and_then(|stack| self.targets.get(stack).ok())
            .map(|target| vmux_ecs::EntityTargetOps(*target).entity())
    }

    fn allows(&self, entity: Entity, is_background: bool, focused_session: Option<Entity>) -> bool {
        is_background || !self.queues.empty(entity) || focused_session == Some(entity)
    }
}

fn gate_offline(
    mut commands: Commands,
    mut sessions: Query<
        (
            Entity,
            &AgentId,
            Has<vmux_contract::session::BackgroundWorkflow>,
            Has<OfflineBlocked>,
            Option<&mut RunState>,
        ),
        (
            With<Session>,
            Without<AcpLaunchStarted>,
            Without<PendingAcpInstall>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
    >,
    eligibility: LaunchEligibility,
    context: InstallContext,
    local_policy: LocalAgentPolicy,
    settings: Query<&AgentSettings>,
) {
    if settings.is_empty() {
        return;
    }
    let Some((_, _, _, catalog)) = context.current() else {
        return;
    };
    if catalog.loading {
        return;
    }
    let focused_session = eligibility.focused_session();
    for (entity, agent_id, is_background, offline_blocked, run_state) in &mut sessions {
        if !eligibility.allows(entity, is_background, focused_session) {
            continue;
        }
        if local_policy.blocks_session(entity, &agent_id.0) {
            if !offline_blocked {
                if let Some(mut state) = run_state {
                    *state = RunState::Errored;
                }
                commands.entity(entity).insert((
                    OfflineBlocked,
                    RunError(vmux_i18n::translate("space-offline-blocked-error")),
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
    }
}

fn queue(
    mut commands: Commands,
    sessions: Query<
        (
            Entity,
            &AgentId,
            Has<vmux_contract::session::BackgroundWorkflow>,
        ),
        (
            With<Session>,
            Without<AcpLaunchStarted>,
            Without<PendingAcpInstall>,
            Without<OfflineBlocked>,
            Without<crate::host::page_opener::RetryRequested>,
        ),
    >,
    definitions: Query<(&RegistryAgent, &ChildOf)>,
    context: InstallContext,
    eligibility: LaunchEligibility,
    settings: Query<&AgentSettings>,
    default_shells: Query<&DefaultShell>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let Some((profile_entity, paths, catalog_entity, catalog)) = context.current() else {
        return;
    };
    if catalog.loading {
        return;
    }
    let agents = paths.agents();
    let shell = default_shells
        .iter()
        .next()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| DefaultShell::default().0);
    let focused_session = eligibility.focused_session();
    for (entity, agent_id, is_background) in &sessions {
        if !eligibility.allows(entity, is_background, focused_session) {
            continue;
        }
        let fallback = settings
            .acp
            .iter()
            .find(|config| config.id == agent_id.0)
            .cloned();
        let request = PendingAcpInstall {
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
            &PendingAcpInstall,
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
            commands.entity(entity).remove::<PendingAcpInstall>();
            continue;
        }
        let key = AcpInstallKey::from(request);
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
            .remove::<PendingAcpInstall>()
            .insert((
                AcpLaunchStarted,
                AcpInstallWaiter {
                    job,
                    sid: session_id.0.clone(),
                    agent_id: agent_id.0.clone(),
                },
                vmux_contract::session::Preparation {
                    phase: vmux_contract::session::PreparationPhase::Installing,
                    detail: vmux_i18n::translate("agent-preparing"),
                    percent: None,
                },
            ));
    }
}

fn invalidate(
    mut swaps: MessageReader<vmux_contract::agent::SwapStackSession>,
    targets: Query<&EntityTarget<Session>>,
    waiters: Query<(Entity, &SessionId, &AgentId, &AcpInstallWaiter)>,
    requests: Query<(Entity, &PendingAcpInstall)>,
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
        if swapping.contains(&entity) || !context.accepts(&AcpInstallKey::from(request)) {
            commands.entity(entity).remove::<PendingAcpInstall>();
        }
    }
    for (entity, sid, agent, waiter) in &waiters {
        if swapping.contains(&entity)
            || !(waiter.sid == sid.0 && waiter.agent_id == agent.0)
            || !jobs.get(waiter.job).is_ok_and(|key| context.accepts(key))
        {
            commands.entity(entity).remove::<(
                AcpInstallWaiter,
                AcpLaunchStarted,
                vmux_tool::PendingMcpResolve,
                vmux_tool::McpResolveOutcome,
            )>();
        }
    }
}
