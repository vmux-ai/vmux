use std::collections::HashSet;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, Has, IntoScheduleConfigs, MessageReader, Name, Query,
    Res, SystemSet, With, Without,
};
use vmux_contract::agent::SwapStackSession;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::session::{
    AgentId, BackgroundWorkflow, Preparation, PreparationPhase, QueuedPrompts, RunError, RunState,
    Session, SessionId,
};
use vmux_ecs::EntityTarget;
use vmux_manifest::settings::DefaultShell;
use vmux_profile::ActiveProfileQuery;

use crate::AgentSettings;

use super::{ActiveInstallCatalog, InstallPhase};
use crate::host::acp::environment::AcpEnvConfig;
use crate::host::acp::registry::{Catalog, CatalogSource, RegistryAgent};
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallWaiter, AcpLaunchStarted, InstallState,
    PendingAcpInstall, Retiring,
};
use crate::host::local_models::LocalAgentAllowed;
use crate::host::page_opener::RetryRequested;
use crate::policy::AcpRegistryPolicy;

pub(super) struct SetupPlugin;

impl Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                SetupPhase::Invalidate,
                SetupPhase::Prepare,
                SetupPhase::Gate,
                SetupPhase::Queue,
            )
                .chain()
                .in_set(InstallPhase::Setup),
        )
        .add_systems(
            Update,
            (invalidate_requests, invalidate_waiters)
                .chain()
                .in_set(SetupPhase::Invalidate),
        )
        .add_systems(
            Update,
            (sync_active_catalog, sync_launch_eligibility)
                .chain()
                .in_set(SetupPhase::Prepare),
        )
        .add_systems(Update, gate_offline.in_set(SetupPhase::Gate))
        .add_systems(Update, (queue, start).chain().in_set(SetupPhase::Queue));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SetupPhase {
    Invalidate,
    Prepare,
    Gate,
    Queue,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct OfflineBlocked;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct LaunchEligible;

fn sync_active_catalog(
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(
        Entity,
        &Catalog,
        &CatalogSource,
        Option<&ActiveInstallCatalog>,
    )>,
    policies: Query<&AcpRegistryPolicy>,
    mut commands: Commands,
) {
    let profile = profiles.single().ok();
    let policy = policies.single().ok();
    for (entity, catalog, source, existing) in &catalogs {
        let next = profile.as_ref().zip(policy).and_then(|(current, policy)| {
            ActiveInstallCatalog::try_from((
                current.entity,
                &current.directories.0,
                (entity, catalog, source),
                policy,
            ))
            .ok()
        });
        match next {
            Some(next) if existing != Some(&next) => {
                commands.entity(entity).insert(next);
            }
            None if existing.is_some() => {
                commands.entity(entity).remove::<ActiveInstallCatalog>();
            }
            _ => {}
        }
    }
}

fn sync_launch_eligibility(
    focused: FocusedStack,
    targets: Query<&EntityTarget<Session>>,
    queues: QueuedPrompts,
    sessions: Query<
        (Entity, Has<BackgroundWorkflow>, Has<LaunchEligible>),
        (
            With<Session>,
            Without<AcpLaunchStarted>,
            Without<PendingAcpInstall>,
            Without<RetryRequested>,
        ),
    >,
    mut commands: Commands,
) {
    let focused_session = focused
        .as_ref()
        .and_then(|focused| focused.stack)
        .and_then(|stack| targets.get(stack).ok())
        .map(|target| vmux_ecs::EntityTargetOps(*target).entity());
    for (entity, is_background, eligible) in &sessions {
        let allowed = is_background || !queues.empty(entity) || focused_session == Some(entity);
        if allowed && !eligible {
            commands.entity(entity).insert(LaunchEligible);
        } else if !allowed && eligible {
            commands.entity(entity).remove::<LaunchEligible>();
        }
    }
}

fn gate_offline(
    mut commands: Commands,
    mut sessions: Query<
        (Entity, &AgentId, Has<OfflineBlocked>, Option<&mut RunState>),
        (
            With<Session>,
            With<LaunchEligible>,
            Without<AcpLaunchStarted>,
            Without<PendingAcpInstall>,
            Without<RetryRequested>,
        ),
    >,
    active_catalogs: Query<&ActiveInstallCatalog>,
    targets: Query<(Entity, &EntityTarget<Session>)>,
    spaces: SpaceHierarchy,
    focused_space: FocusedSpace,
    settings: Query<&AgentSettings>,
    env: Option<Res<AcpEnvConfig>>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let Ok(catalog) = active_catalogs.single() else {
        return;
    };
    if catalog.loading {
        return;
    }
    for (entity, agent_id, offline_blocked, run_state) in &mut sessions {
        let offline = targets
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == entity)
            .map(|(stack, _)| spaces.offline_only(stack))
            .unwrap_or_else(|| focused_space.offline_only());
        let config = settings.acp.iter().find(|cfg| cfg.id == agent_id.0);
        let blocked =
            offline && !LocalAgentAllowed::from((agent_id.0.as_str(), config, env.as_deref())).0;
        if blocked {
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
        (Entity, &AgentId),
        (
            With<Session>,
            With<LaunchEligible>,
            Without<AcpLaunchStarted>,
            Without<PendingAcpInstall>,
            Without<OfflineBlocked>,
            Without<RetryRequested>,
        ),
    >,
    definitions: Query<(&RegistryAgent, &ChildOf)>,
    active_catalogs: Query<&ActiveInstallCatalog>,
    settings: Query<&AgentSettings>,
    default_shells: Query<&DefaultShell>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let Ok(catalog) = active_catalogs.single() else {
        return;
    };
    if catalog.loading {
        return;
    }
    let shell = default_shells
        .iter()
        .next()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| DefaultShell::default().0);
    for (entity, agent_id) in &sessions {
        let fallback = settings
            .acp
            .iter()
            .find(|config| config.id == agent_id.0)
            .cloned();
        let request = PendingAcpInstall {
            profile: Some(catalog.profile),
            agents: catalog.agents.clone(),
            catalog: Some(catalog.catalog),
            catalog_revision: catalog.revision,
            selected_agent: definitions.iter().find_map(|(definition, parent)| {
                (parent.parent() == catalog.catalog && definition.id == agent_id.0)
                    .then(|| definition.clone())
            }),
            agent_id: agent_id.0.clone(),
            fallback,
            shell: shell.clone(),
        };
        commands
            .entity(entity)
            .remove::<LaunchEligible>()
            .insert(request);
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
        (Without<AcpLaunchStarted>, Without<RetryRequested>),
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
                        InstallState {
                            pct: None,
                            message: vmux_i18n::translate("agent-preparing"),
                        },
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
                Preparation {
                    phase: PreparationPhase::Installing,
                    detail: vmux_i18n::translate("agent-preparing"),
                    percent: None,
                },
            ));
    }
}

fn invalidate_requests(
    mut swaps: MessageReader<SwapStackSession>,
    targets: Query<&EntityTarget<Session>>,
    requests: Query<(Entity, &PendingAcpInstall)>,
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policies: Query<&AcpRegistryPolicy>,
    mut commands: Commands,
) {
    let mut swapping = HashSet::new();
    for request in swaps.read() {
        if let Ok(target) = targets.get(request.stack) {
            swapping.insert(vmux_ecs::EntityTargetOps(*target).entity());
        }
    }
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
    for (entity, request) in &requests {
        let key = AcpInstallKey::from(request);
        let accepted = key.profile.is_none_or(|expected_profile| {
            active.as_ref().is_some_and(|active| {
                active.profile == expected_profile
                    && active.agents == key.agents
                    && Some(active.catalog) == key.catalog
                    && active.revision == key.catalog_revision
            })
        });
        if swapping.contains(&entity) || !accepted {
            commands.entity(entity).remove::<PendingAcpInstall>();
        }
    }
}

fn invalidate_waiters(
    mut swaps: MessageReader<SwapStackSession>,
    targets: Query<&EntityTarget<Session>>,
    waiters: Query<(Entity, &SessionId, &AgentId, &AcpInstallWaiter)>,
    jobs: Query<&AcpInstallKey>,
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policies: Query<&AcpRegistryPolicy>,
    mut commands: Commands,
) {
    let mut swapping = HashSet::new();
    for request in swaps.read() {
        if let Ok(target) = targets.get(request.stack) {
            swapping.insert(vmux_ecs::EntityTargetOps(*target).entity());
        }
    }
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
    for (entity, sid, agent, waiter) in &waiters {
        let accepted = jobs.get(waiter.job).is_ok_and(|key| {
            key.profile.is_none_or(|expected_profile| {
                active.as_ref().is_some_and(|active| {
                    active.profile == expected_profile
                        && active.agents == key.agents
                        && Some(active.catalog) == key.catalog
                        && active.revision == key.catalog_revision
                })
            })
        });
        if swapping.contains(&entity)
            || !(waiter.sid == sid.0 && waiter.agent_id == agent.0)
            || !accepted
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
