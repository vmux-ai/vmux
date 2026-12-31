use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemState;
use vmux_api::protocol::{AgentCommandResult, AgentPayload, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_contract::AgentPaneDirection;
use vmux_contract::agent::{
    AgentCommandResponse, AgentReply, AgentRequestApplySet, AgentRequestBlocked, AgentRequestReady,
    CommandOrigin,
};
use vmux_contract::layout::tab::TabHierarchy;
use vmux_contract::layout::target::LayoutTargets;
use vmux_contract::session::Session;
use vmux_contract::space::WorkspaceCwd;
use vmux_ecs::{Cwd, EntityTarget, LayoutSet, OperationBundle, OperationRetained, OperationState};
use vmux_manifest::settings::SettingsDocument;

use super::allocation::PendingAgentPlacement;
use super::targeting::{
    ActivateRunCandidate, AgentTerminalRegion, CollectRunCandidates, RunCandidates,
    RunTerminalCandidate, TouchPaneSpawnSeq,
};
use super::{AgentRun, AgentRunWithPlacementOverride, PlacementMode};
use crate::launch::TerminalLaunch;
use crate::{Terminal, TerminalReinputRequest, TerminalStackSpawnSet};

pub(super) struct AgentRunDispatchPlugin;

impl Plugin for AgentRunDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(prepare_run)
            .add_observer(send_explicit_run)
            .add_observer(resolve_implicit_run)
            .add_observer(try_append_run)
            .add_observer(try_reuse_run)
            .add_systems(
                Update,
                (initialize_regions, ApplyDeferred, run_agent_commands)
                    .chain()
                    .in_set(AgentRequestApplySet)
                    .before(LayoutSet::PlacementCommit)
                    .before(TerminalStackSpawnSet),
            );
    }
}

#[derive(Component)]
struct ReceivedRun(AgentRequestReady);

impl From<&ReceivedRun> for Option<(AgentRun, bool)> {
    fn from(received: &ReceivedRun) -> Self {
        if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentRun>>::try_from(&received.0.request)
        {
            return Some((payload, false));
        }
        let payload =
            AgentPayload::<Option<AgentRunWithPlacementOverride>>::try_from(&received.0.request)
                .ok()?
                .0?;
        Some((payload.0, true))
    }
}

#[derive(Component)]
struct BlockedRun(String);

#[derive(Component)]
pub(super) struct PendingRunReply {
    pub(super) placement: Entity,
    pub(super) reply: AgentReply,
}

#[derive(EntityEvent)]
struct PrepareRun {
    #[event_target]
    operation: Entity,
}

#[derive(Component)]
struct ExplicitTerminalRun {
    process_id: ProcessId,
    anchor: Option<ProcessId>,
    origin: CommandOrigin,
    command: String,
    done_marker: Option<String>,
    reply: AgentReply,
}

#[derive(EntityEvent)]
struct DispatchExplicitRun {
    #[event_target]
    operation: Entity,
}

#[derive(Component)]
struct ImplicitRun {
    run: AgentRun,
    reply: AgentReply,
    focus: bool,
}

#[derive(EntityEvent)]
struct ResolveImplicitRun {
    #[event_target]
    operation: Entity,
}

#[derive(EntityEvent)]
struct TryAppendRun {
    #[event_target]
    operation: Entity,
}

#[derive(EntityEvent)]
struct TryReuseRun {
    #[event_target]
    operation: Entity,
}

#[derive(Component)]
pub(super) struct PreparedRun {
    pub(super) run: AgentRun,
    pub(super) anchor: ProcessId,
    pub(super) reply: AgentReply,
    pub(super) owner: Entity,
    pub(super) pane: Entity,
    pub(super) cwd: PathBuf,
    pub(super) focus: bool,
}

#[derive(EntityEvent)]
pub(super) struct AllocateRun {
    #[event_target]
    pub(super) operation: Entity,
}

fn initialize_regions(
    owners: Query<Entity, (With<ProcessId>, With<ChildOf>, Without<AgentTerminalRegion>)>,
    mut commands: Commands,
) {
    for owner in &owners {
        commands
            .entity(owner)
            .insert(AgentTerminalRegion::default());
    }
}

fn run_agent_commands(
    world: &mut World,
    inputs: &mut SystemState<(
        MessageReader<AgentRequestReady>,
        MessageReader<AgentRequestBlocked>,
    )>,
) {
    let (requests, blocked) = {
        let Ok((mut requests, mut blocked)) = inputs.get_mut(world) else {
            return;
        };
        (
            requests.read().cloned().collect::<Vec<_>>(),
            blocked.read().cloned().collect::<Vec<_>>(),
        )
    };
    for request in requests {
        let received = ReceivedRun(request);
        let blocked_reason = Option::<(AgentRun, bool)>::from(&received)
            .and_then(|(run, _)| run.anchor)
            .and_then(|anchor| {
                blocked
                    .iter()
                    .find(|reason| reason.anchor == anchor)
                    .map(|reason| reason.reason.clone())
            });
        let mut entity = world.spawn((
            Name::new("Agent terminal placement"),
            OperationBundle::named("terminal.agent.placement"),
            OperationRetained,
            received,
        ));
        if let Some(reason) = blocked_reason {
            entity.insert(BlockedRun(reason));
        }
        let operation = entity.id();
        world.trigger(PrepareRun { operation });
        world.flush();
    }
}

fn prepare_run(
    event: On<PrepareRun>,
    requests: Query<(&ReceivedRun, Option<&BlockedRun>)>,
    settings: Query<&SettingsDocument>,
    targets: LayoutTargets,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok((received, blocked)) = requests.get(operation) else {
        return;
    };
    let request = &received.0;
    let Some((run, placement_override)) = Option::<(AgentRun, bool)>::from(received) else {
        commands.entity(operation).despawn();
        return;
    };
    let reply = AgentReply::from(request.request_id);
    let error = 'check: {
        if let Some(reason) = blocked {
            break 'check reason.0.clone();
        }
        let allow_override = settings
            .iter()
            .next()
            .and_then(|doc| doc.values.get("agent"))
            .and_then(|agent| agent.get("allow_run_placement_override"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !allow_override
            && (placement_override
                || run.beside.is_some()
                || run.mode != PlacementMode::Auto
                || run.direction != AgentPaneDirection::Right)
        {
            break 'check AgentRun::OVERRIDE_DISABLED.into();
        }
        let raw_target = run
            .target
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let explicit_terminal = match match (run.terminal, raw_target) {
            (Some(_), Some(_)) => Err("run accepts either terminal or target, not both".into()),
            (Some(pid), None) => Ok(Some(pid)),
            (None, None) => Ok(None),
            (None, Some(raw)) => TargetSpec::try_from(raw)
                .map_err(|error| error.to_string())
                .and_then(|spec| targets.resolve(&spec, run.anchor).map_err(String::from))
                .and_then(|resolved| {
                    resolved
                        .process_id
                        .map(Some)
                        .ok_or_else(|| format!("target '{raw}' has no terminal process"))
                }),
        } {
            Ok(terminal) => terminal,
            Err(error) => break 'check error,
        };
        if let Some(process_id) = explicit_terminal {
            commands.entity(operation).insert(ExplicitTerminalRun {
                process_id,
                anchor: run.anchor,
                origin: request.origin.clone(),
                command: run.command,
                done_marker: run.done_marker,
                reply,
            });
            commands.trigger(DispatchExplicitRun { operation });
        } else {
            let focus = run.focus && matches!(request.origin, CommandOrigin::User);
            commands
                .entity(operation)
                .insert(ImplicitRun { run, reply, focus });
            commands.trigger(ResolveImplicitRun { operation });
        }
        return;
    };
    responses.write((reply, AgentCommandResult::Error(error)).into());
    commands.entity(operation).despawn();
}

fn send_explicit_run(
    event: On<DispatchExplicitRun>,
    runs: Query<&ExplicitTerminalRun>,
    terminals: Query<(Entity, &ProcessId, Option<&TerminalLaunch>), With<Terminal>>,
    nodes: Query<(Option<&ProcessId>, &ChildOf)>,
    tabs: TabHierarchy,
    mut terminal_reinput: MessageWriter<TerminalReinputRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok(explicit) = runs.get(operation) else {
        return;
    };
    let process_id = explicit.process_id;
    let result = 'run: {
        let anchor_pane = if matches!(explicit.origin, CommandOrigin::Agent { .. }) {
            let Some(anchor) = explicit.anchor else {
                break 'run AgentCommandResult::Error("self process not found".into());
            };
            let Some(pane) = nodes
                .iter()
                .find_map(|(pid, parent)| (pid == Some(&anchor)).then_some(parent.get()))
                .and_then(|stack| nodes.get(stack).ok().map(|(_, parent)| parent.get()))
            else {
                break 'run AgentCommandResult::Error("self process not found".into());
            };
            Some(pane)
        } else {
            None
        };
        let Some((terminal, _, launch)) = terminals
            .iter()
            .find(|(_, candidate, _)| **candidate == process_id)
        else {
            break 'run AgentCommandResult::Error(format!(
                "run.terminal page not found: {process_id}"
            ));
        };
        if let Some(anchor_pane) = anchor_pane {
            let target_pane = nodes
                .get(terminal)
                .ok()
                .map(|(_, parent)| parent.get())
                .and_then(|stack| nodes.get(stack).ok().map(|(_, parent)| parent.get()));
            let same_tab =
                target_pane.is_some_and(|target| tabs.entity(target) == tabs.entity(anchor_pane));
            if !same_tab {
                break 'run AgentCommandResult::Error(format!(
                    "run.terminal page not found: {process_id}"
                ));
            }
        }
        let Some(launch) = launch else {
            break 'run AgentCommandResult::Error(format!(
                "run terminal launch not found: {process_id}"
            ));
        };
        let (cmd, marker) = (explicit.command.as_str(), explicit.done_marker.as_deref());
        terminal_reinput.write(TerminalReinputRequest::from((
            process_id, launch, cmd, marker, false,
        )));
        AgentCommandResult::Text(process_id.to_string())
    };
    responses.write(AgentCommandResponse::from((explicit.reply, result)));
    commands.entity(operation).despawn();
}

fn resolve_implicit_run(
    event: On<ResolveImplicitRun>,
    runs: Query<&ImplicitRun>,
    nodes: Query<(
        Entity,
        Option<&ProcessId>,
        Option<&ChildOf>,
        Option<&TerminalLaunch>,
        Option<&EntityTarget<Session>>,
    )>,
    sessions: Query<&Cwd, With<Session>>,
    tabs: TabHierarchy,
    regions: Query<(), With<AgentTerminalRegion>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok(implicit) = runs.get(operation) else {
        return;
    };
    let reply = implicit.reply;
    let error = 'resolve: {
        let Some((anchor, owner, pane)) = implicit.run.anchor.and_then(|anchor| {
            let (owner, _, parent, _, _) = nodes
                .iter()
                .find(|(_, pid, parent, _, _)| *pid == Some(&anchor) && parent.is_some())?;
            let pane = nodes.get(parent?.get()).ok()?.2?.get();
            Some((anchor, owner, pane))
        }) else {
            break 'resolve "self process not found".into();
        };
        let mut agent_cwd = nodes
            .get(owner)
            .ok()
            .and_then(|(_, _, _, launch, _)| launch.map(|launch| launch.cwd.clone()));
        if agent_cwd.is_none() {
            let mut current = owner;
            while let Ok((_, _, parent, _, target)) = nodes.get(current) {
                if let Some(target) = target
                    && let Ok(cwd) = sessions.get(Entity::from(*target))
                {
                    agent_cwd = Some(cwd.0.to_string_lossy().into_owned());
                    break;
                }
                let Some(parent) = parent else {
                    break;
                };
                current = parent.parent();
            }
        }
        let cwd =
            match WorkspaceCwd::try_from((tabs.startup_dir(pane).as_deref(), agent_cwd.as_deref()))
                .and_then(PathBuf::try_from)
            {
                Ok(cwd) => cwd,
                Err(error) => break 'resolve error.to_string(),
            };
        if !regions.contains(owner) {
            break 'resolve "agent terminal placement owner is unavailable".into();
        }
        commands.entity(operation).insert(PreparedRun {
            run: implicit.run.clone(),
            anchor,
            reply,
            owner,
            pane,
            cwd,
            focus: implicit.focus,
        });
        commands.trigger(TryAppendRun { operation });
        return;
    };
    responses.write((reply, AgentCommandResult::Error(error)).into());
    commands.entity(operation).despawn();
}

fn try_append_run(
    event: On<TryAppendRun>,
    prepared: Query<&PreparedRun>,
    mut pending: Query<(Entity, &mut PendingAgentPlacement, &OperationState)>,
    mut commands: Commands,
) {
    let Ok(ready) = prepared.get(event.operation) else {
        return;
    };
    if ready.run.beside.is_none()
        && ready.run.mode == PlacementMode::Auto
        && let Ok(desired_cwd) = ready.cwd.canonicalize()
    {
        for (placement, mut existing, state) in &mut pending {
            let active = matches!(state, OperationState::Pending | OperationState::Running);
            let matched = existing.owner == ready.owner
                && ready.run.anchor == Some(existing.anchor)
                && existing.update_latest;
            let req = &mut existing.request;
            let Some(shell) = req.shell.as_deref() else {
                continue;
            };
            let same_cwd = req
                .cwd
                .as_deref()
                .and_then(|p| p.canonicalize().ok())
                .as_deref()
                == Some(desired_cwd.as_path());
            if !active || !matched || req.process_id.is_none() || !same_cwd {
                continue;
            }
            let (cmd, marker) = (ready.run.command.as_str(), ready.run.done_marker.as_deref());
            req.pending_input.get_or_insert_default().extend(
                TerminalReinputRequest::from((ProcessId::default(), shell, cmd, marker, false))
                    .data,
            );
            commands.entity(event.operation).insert(PendingRunReply {
                placement,
                reply: ready.reply,
            });
            return;
        }
    }
    commands.queue(CollectRunCandidates {
        operation: event.operation,
        agent_pane: ready.pane,
        desired_cwd: ready.cwd.clone(),
    });
    commands.trigger(TryReuseRun {
        operation: event.operation,
    });
}

fn try_reuse_run(
    event: On<TryReuseRun>,
    prepared: Query<(&PreparedRun, Option<&RunCandidates>)>,
    mut regions: Query<&mut AgentTerminalRegion>,
    launches: Query<&TerminalLaunch, With<Terminal>>,
    mut terminal_reinput: MessageWriter<TerminalReinputRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((ready, candidates)) = prepared.get(operation) else {
        return;
    };
    let Ok(mut region) = regions.get_mut(ready.owner) else {
        let err = AgentCommandResult::Error("agent terminal placement owner is unavailable".into());
        responses.write((ready.reply, err).into());
        commands.entity(operation).despawn();
        return;
    };
    if ready.run.beside.is_none() && ready.run.mode == PlacementMode::Auto {
        let candidates = candidates.map_or(&[][..], |found| found.0.as_slice());
        if let Ok(candidate) = RunTerminalCandidate::try_from((&*region, ready.pane, candidates)) {
            let result = match launches.get(candidate.terminal) {
                Ok(launch) => {
                    let (cmd, marker) =
                        (ready.run.command.as_str(), ready.run.done_marker.as_deref());
                    let msg =
                        TerminalReinputRequest::from((candidate.pid, launch, cmd, marker, true));
                    terminal_reinput.write(msg);
                    region.run_terminal = Some(candidate.pid);
                    region.run_pane = Some(candidate.pane);
                    commands.queue(TouchPaneSpawnSeq(candidate.pane));
                    if ready.focus {
                        commands.queue(ActivateRunCandidate(candidate));
                    }
                    AgentCommandResult::Text(candidate.pid.to_string())
                }
                Err(_) => AgentCommandResult::Error(format!(
                    "run terminal launch not found: {}",
                    candidate.pid
                )),
            };
            responses.write(AgentCommandResponse::from((ready.reply, result)));
            commands.entity(operation).despawn();
            return;
        }
    }
    commands.trigger(AllocateRun { operation });
}
