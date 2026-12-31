use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_contract::agent::{AgentCommandResponse, AgentReply};
use vmux_contract::layout::pane::{Pane, PlaceStackRequest, PlacementStarting, StackPlaced};
use vmux_contract::layout::stack::StackBundle;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::{LastActivatedAt, OperationState, PageMetadata, UnixMillis};

use super::super::plugin::SpawnPlacedTerminal;
use super::dispatch::{AllocateRun, PendingRunReply, PreparedRun};
use super::targeting::{
    AgentTerminalRegion, CollectBucketPanes, CollectRunCandidates, RunBucketPanes, RunCandidates,
    RunTerminalCandidate,
};
use super::{AgentRunShell, PlacementMode};
use crate::settings::{TerminalSettings, TerminalTheme};
use crate::{Terminal, TerminalReinputRequest, TerminalStackSpawnRequest};

pub(super) struct AgentRunAllocationPlugin;

impl Plugin for AgentRunAllocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(prepare_placement)
            .add_observer(plan_placement)
            .add_observer(commit_placement)
            .add_observer(validate_owner)
            .add_observer(placed);
    }
}

#[derive(EntityEvent)]
struct PlanPlacement {
    #[event_target]
    operation: Entity,
}

#[derive(Component)]
struct PlannedPlacement {
    reply: AgentReply,
    owner: Entity,
    anchor: ProcessId,
    source_stack: Entity,
    source_pane: Entity,
    target_pane: Entity,
    cwd: PathBuf,
    shell: String,
    data: Vec<u8>,
    direction: Option<PaneDirection>,
    automatic: bool,
    primary_anchor: bool,
    focus: bool,
    update_latest: bool,
}

#[derive(EntityEvent)]
struct CommitPlacement {
    #[event_target]
    operation: Entity,
}

#[derive(Component)]
pub(super) struct PendingAgentPlacement {
    reply: AgentReply,
    pub(super) owner: Entity,
    pub(super) anchor: ProcessId,
    source_stack: Entity,
    source_pane: Entity,
    stack: Entity,
    pub(super) request: TerminalStackSpawnRequest,
    pub(super) update_latest: bool,
}

fn prepare_placement(
    event: On<AllocateRun>,
    ready: Query<(&PreparedRun, Has<RunCandidates>)>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((ready, has_candidates)) = ready.get(operation) else {
        return;
    };
    if !has_candidates {
        commands.queue(CollectRunCandidates {
            operation,
            agent_pane: ready.pane,
            desired_cwd: ready.cwd.clone(),
        });
    }
    if ready.run.mode == PlacementMode::Split && ready.run.beside.is_none() {
        commands.queue(CollectBucketPanes {
            operation,
            agent_pane: ready.pane,
        });
    }
    commands.trigger(PlanPlacement { operation });
}

fn plan_placement(
    event: On<PlanPlacement>,
    ready: Query<(
        &PreparedRun,
        Option<&RunCandidates>,
        Option<&RunBucketPanes>,
    )>,
    settings: Query<&TerminalSettings>,
    regions: Query<&AgentTerminalRegion>,
    nodes: Query<(Entity, Option<&ProcessId>, Option<&ChildOf>, Has<Terminal>)>,
    tabs: TabHierarchy,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok((ready, candidates, buckets)) = ready.get(operation) else {
        return;
    };
    let Ok(settings) = settings.single() else {
        return;
    };
    let (run, owner, pane, reply) = (&ready.run, ready.owner, ready.pane, ready.reply);
    let cwd = ready.cwd.clone();
    let candidates = candidates.map_or(&[][..], |found| found.0.as_slice());
    let result = 'run: {
        let Ok(region) = regions.get(owner) else {
            break 'run AgentCommandResult::Error(
                "agent terminal placement owner is unavailable".into(),
            );
        };
        let Some(source_stack) = nodes
            .get(owner)
            .ok()
            .filter(|(_, pid, _, _)| *pid == Some(&ready.anchor))
            .and_then(|(_, _, parent, _)| parent.map(Relationship::get))
            .filter(|stack| {
                nodes
                    .get(*stack)
                    .ok()
                    .and_then(|(_, _, parent, _)| parent.map(Relationship::get))
                    == Some(pane)
            })
        else {
            break 'run AgentCommandResult::Error("agent terminal placement source changed".into());
        };
        let shell = TerminalTheme::from((settings, settings.default_theme.as_str())).shell;
        let data = TerminalReinputRequest::from((
            ProcessId::default(),
            shell.as_str(),
            run.command.as_str(),
            run.done_marker.as_deref(),
            true,
        ))
        .data;
        if let Err(error) = <()>::try_from(AgentRunShell(&shell)) {
            break 'run AgentCommandResult::Error(error);
        }
        let explicit = if let Some(pid) = run.beside {
            let target = nodes
                .iter()
                .find(|(_, candidate, _, is_terminal)| *is_terminal && *candidate == Some(&pid))
                .and_then(|(_, _, parent, _)| parent.map(Relationship::get))
                .and_then(|stack| {
                    nodes
                        .get(stack)
                        .ok()
                        .and_then(|(_, _, parent, _)| parent.map(Relationship::get))
                })
                .filter(|target_pane| tabs.entity(*target_pane) == tabs.entity(pane));
            let Some(target) = target else {
                break 'run AgentCommandResult::Error(format!("run.beside page not found: {pid}"));
            };
            Some(target)
        } else {
            None
        };
        let is_split = run.mode == PlacementMode::Split;
        let bucket = (is_split && explicit.is_none())
            .then(|| {
                let buckets = buckets?;
                RunTerminalCandidate::try_from((region, pane, candidates))
                    .ok()
                    .map(|candidate| candidate.pane)
                    .or_else(|| region.run_pane.filter(|target| *target != pane))
                    .filter(|target| buckets.panes.contains(target))
                    .or(buckets.newest)
            })
            .flatten();
        let target_pane = explicit.or(bucket).unwrap_or(pane);
        let direction =
            (is_split && bucket.is_none()).then_some(PaneDirection::from(run.direction));
        commands.entity(operation).insert(PlannedPlacement {
            reply,
            owner,
            anchor: ready.anchor,
            source_stack,
            source_pane: pane,
            target_pane,
            cwd,
            shell,
            data,
            direction,
            automatic: !is_split && explicit.is_none(),
            primary_anchor: is_split && explicit.is_none() && bucket.is_none(),
            focus: ready.focus,
            update_latest: run.beside.is_none() && !is_split,
        });
        commands.trigger(CommitPlacement { operation });
        return;
    };
    responses.write(AgentCommandResponse::from((reply, result)));
    commands.entity(operation).despawn();
}

fn commit_placement(
    event: On<CommitPlacement>,
    planned: Query<&PlannedPlacement>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok(plan) = planned.get(operation) else {
        return;
    };
    let stack = commands
        .spawn((
            StackBundle::default(),
            LastActivatedAt(if plan.focus { UnixMillis::now().0 } else { 0 }),
        ))
        .insert(PageMetadata {
            url: crate::TerminalPlugin::url().into(),
            ..Default::default()
        })
        .id();
    let request = TerminalStackSpawnRequest {
        pane: plan.target_pane,
        cwd: Some(plan.cwd.clone()),
        shell: Some(plan.shell.clone()),
        agent_run: true,
        pending_input: Some(plan.data.clone()),
        process_id: Some(ProcessId::default()),
        activate: plan.focus,
    };
    commands.entity(operation).insert(PendingAgentPlacement {
        reply: plan.reply,
        owner: plan.owner,
        anchor: plan.anchor,
        source_stack: plan.source_stack,
        source_pane: plan.source_pane,
        stack,
        request,
        update_latest: plan.update_latest,
    });
    commands.trigger(PlaceStackRequest {
        operation,
        stack,
        anchor: plan.target_pane,
        url: crate::TerminalPlugin::url().into(),
        direction: plan.direction,
        automatic: plan.automatic,
        primary_anchor: plan.primary_anchor,
        focus: plan.focus,
    });
}

fn placed(
    event: On<StackPlaced>,
    pending: Query<&PendingAgentPlacement>,
    nodes: Query<(
        Option<&ProcessId>,
        Option<&ChildOf>,
        Has<Pane>,
        Option<&Children>,
    )>,
    mut regions: Query<&mut AgentTerminalRegion>,
    replies: Query<(Entity, &PendingRunReply)>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    let owner_valid = nodes.get(pending.owner).is_ok_and(|(pid, parent, _, _)| {
        pid == Some(&pending.anchor) && parent.is_some_and(|p| p.parent() == pending.source_stack)
    });
    let source_pane_valid = nodes
        .get(pending.source_pane)
        .is_ok_and(|(_, _, is_pane, _)| is_pane);
    let valid = event.stack == pending.stack && source_pane_valid && owner_valid;
    let result = match &event.result {
        Ok(pane) if valid => {
            let mut request = pending.request.clone();
            request.pane = *pane;
            commands.trigger(SpawnPlacedTerminal {
                stack: pending.stack,
                request,
            });
            if let Ok(mut region) = regions.get_mut(pending.owner) {
                region.run_pane = Some(*pane);
                if pending.update_latest {
                    region.run_terminal = pending.request.process_id;
                }
            }
            match pending.request.process_id {
                Some(process_id) => AgentCommandResult::Text(process_id.to_string()),
                None => {
                    AgentCommandResult::Error("agent terminal placement missing process".into())
                }
            }
        }
        Err(error) => AgentCommandResult::Error(error.clone()),
        _ => AgentCommandResult::Error("agent terminal placement source changed".into()),
    };
    let is_orphan_stack = nodes
        .get(pending.stack)
        .map_or(true, |(_, parent, _, children)| {
            parent.is_none() && children.is_none_or(|children| children.is_empty())
        });
    if matches!(result, AgentCommandResult::Error(_)) && is_orphan_stack {
        commands.entity(pending.stack).try_despawn();
    }
    responses.write(AgentCommandResponse::from((pending.reply, result.clone())));
    for (entity, reply) in &replies {
        if reply.placement == event.operation {
            responses.write(AgentCommandResponse::from((reply.reply, result.clone())));
            commands.entity(entity).despawn();
        }
    }
    commands.entity(event.operation).despawn();
}

fn validate_owner(
    event: On<PlacementStarting>,
    pending: Query<&PendingAgentPlacement>,
    sources: Query<(&ProcessId, &ChildOf)>,
    mut commands: Commands,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    let owner_valid = sources.get(pending.owner).is_ok_and(|(pid, parent)| {
        *pid == pending.anchor && parent.parent() == pending.source_stack
    });
    if !owner_valid {
        commands
            .entity(event.operation)
            .insert(OperationState::Canceled);
    }
}
