use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_contract::agent::{AgentCommandResponse, AgentReply};
use vmux_contract::layout::pane::{Pane, PlaceStackRequest, PlacementStarting, StackPlaced};
use vmux_contract::layout::stack::StackBundle;
use vmux_ecs::{LastActivatedAt, OperationState, PageMetadata, UnixMillis};

use super::super::plugin::SpawnPlacedTerminal;
use super::dispatch::{AllocateRun, PendingRunReply, PreparedRun};
use super::targeting::{AgentRunContext, AgentTerminalRegion, RunTerminalCandidate};
use super::{AgentRunShell, PlacementMode};
use crate::TerminalStackSpawnRequest;
use crate::settings::TerminalSettings;

pub(super) struct AgentRunAllocationPlugin;

impl Plugin for AgentRunAllocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(plan_placement)
            .add_observer(commit_placement)
            .add_observer(validate_owner)
            .add_observer(placed);
    }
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

#[derive(SystemParam)]
struct PlacementLookup<'w, 's> {
    sources: Query<'w, 's, (&'static ProcessId, &'static ChildOf)>,
    panes: Query<'w, 's, (), With<Pane>>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl PlacementLookup<'_, '_> {
    fn is_owner_valid(&self, pending: &PendingAgentPlacement) -> bool {
        self.sources.get(pending.owner).is_ok_and(|(pid, parent)| {
            *pid == pending.anchor && parent.parent() == pending.source_stack
        })
    }

    fn is_orphan_stack(&self, stack: Entity) -> bool {
        !self.parents.contains(stack)
            && self
                .children
                .get(stack)
                .map_or(true, |children| children.is_empty())
    }
}

fn plan_placement(
    event: On<AllocateRun>,
    ready: Query<&PreparedRun>,
    context: AgentRunContext,
    settings: Query<&TerminalSettings>,
    regions: Query<&AgentTerminalRegion>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok(ready) = ready.get(operation) else {
        return;
    };
    let Ok(settings) = settings.single() else {
        return;
    };
    let (run, owner, pane, reply) = (&ready.run, ready.owner, ready.pane, ready.reply);
    let cwd = ready.cwd.clone();
    let candidates = context.terminals.candidates(pane, &context.panes, &cwd);
    let result = 'run: {
        let Ok(region) = regions.get(owner) else {
            break 'run AgentCommandResult::Error(
                "agent terminal placement owner is unavailable".into(),
            );
        };
        if context.resolve_pane(ready.anchor) != Some((owner, pane)) {
            break 'run AgentCommandResult::Error("agent terminal placement source changed".into());
        }
        let (shell, data) =
            AgentRunShell::for_new_terminal(settings, &run.command, run.done_marker.as_deref());
        if let Err(error) = AgentRunShell(&shell).validate() {
            break 'run AgentCommandResult::Error(error);
        }
        let explicit = if let Some(pid) = run.beside {
            let Some(target) = context.terminals.same_tab_pane(pid, pane, &context.panes) else {
                break 'run AgentCommandResult::Error(format!("run.beside page not found: {pid}"));
            };
            Some(target)
        } else {
            None
        };
        let is_split = run.mode == PlacementMode::Split;
        let bucket = (is_split && explicit.is_none()).then(|| {
            RunTerminalCandidate::choose_bucket_pane(region, pane, &candidates)
                .filter(|target| context.panes.bucket(pane, *target))
                .or_else(|| context.panes.newest_bucket(pane))
        });
        let bucket = bucket.flatten();
        let target_pane = explicit.or(bucket).unwrap_or(pane);
        let direction =
            (is_split && bucket.is_none()).then_some(PaneDirection::from(run.direction));
        let source_stack = context.panes.parents.get(owner).unwrap().parent();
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
    responses.write(reply.response(result));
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
        process_id: Some(ProcessId::new()),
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
    lookup: PlacementLookup,
    mut regions: Query<&mut AgentTerminalRegion>,
    replies: Query<(Entity, &PendingRunReply)>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    let valid = event.stack == pending.stack
        && lookup.panes.contains(pending.source_pane)
        && lookup.is_owner_valid(pending);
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
            AgentCommandResult::Text(pending.request.process_id.unwrap().to_string())
        }
        Err(error) => AgentCommandResult::Error(error.clone()),
        _ => AgentCommandResult::Error("agent terminal placement source changed".into()),
    };
    if matches!(result, AgentCommandResult::Error(_)) && lookup.is_orphan_stack(pending.stack) {
        commands.entity(pending.stack).try_despawn();
    }
    responses.write(pending.reply.response(result.clone()));
    for (entity, reply) in &replies {
        if reply.placement == event.operation {
            responses.write(reply.reply.response(result.clone()));
            commands.entity(entity).despawn();
        }
    }
    commands.entity(event.operation).despawn();
}

fn validate_owner(
    event: On<PlacementStarting>,
    pending: Query<&PendingAgentPlacement>,
    lookup: PlacementLookup,
    mut commands: Commands,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    if !lookup.is_owner_valid(pending) {
        commands
            .entity(event.operation)
            .insert(OperationState::Canceled);
    }
}
