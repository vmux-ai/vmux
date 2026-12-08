use std::path::Path;

use bevy::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_ecs::agent::{AgentCommandResponse, AgentReply};
use vmux_ecs::{LastActivatedAt, PageMetadata, UnixMillis};
use vmux_layout::pane::Pane;
use vmux_layout::placement::{PlaceStackRequest, PlacementStarting, StackPlaced};
use vmux_layout::stack::Stack;
use vmux_setting::AppSettings;

use super::super::plugin::SpawnPlacedTerminal;
use super::dispatch::{AllocateRun, PendingRunReply, PreparedRun};
use super::targeting::{AgentRunContext, AgentTerminalRegion, AgentTerminalSelector};
use super::{AgentRun, AgentRunShell, PendingSpawnInput, PlacementMode};
use crate::TerminalStackSpawnRequest;

pub(super) struct AgentRunAllocationPlugin;

impl Plugin for AgentRunAllocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(allocate_run)
            .add_observer(validate_owner)
            .add_observer(placed);
    }
}

#[derive(Component)]
pub(super) struct PendingAgentPlacement {
    reply: AgentReply,
    owner: Entity,
    anchor: ProcessId,
    source_stack: Entity,
    source_pane: Entity,
    stack: Entity,
    request: TerminalStackSpawnRequest,
    update_latest: bool,
}

pub(super) struct PendingAgentPlacementMut<'a>(pub(super) &'a mut PendingAgentPlacement);

impl PendingAgentPlacementMut<'_> {
    pub(super) fn append(
        &mut self,
        owner: Entity,
        run: &AgentRun,
        cwd: &Path,
        state: &vmux_ecs::OperationState,
    ) -> bool {
        if self.0.owner != owner
            || self.0.anchor != run.anchor
            || !self.0.update_latest
            || !matches!(
                state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
        {
            return false;
        }
        PendingSpawnInput(&mut self.0.request)
            .append(cwd, &run.command, run.done_marker.as_deref())
            .is_some()
    }
}

fn allocate_run(
    event: On<AllocateRun>,
    ready: Query<&PreparedRun>,
    context: AgentRunContext,
    settings: Res<AppSettings>,
    regions: Query<&AgentTerminalRegion>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok(ready) = ready.get(operation) else {
        return;
    };
    let run = &ready.run;
    let owner = ready.owner;
    let pane = ready.pane;
    let cwd = ready.cwd.clone();
    let focus = ready.focus;
    let reply = ready.reply;
    let candidates = context.terminals.candidates(pane, &context.panes, &cwd);
    let result = 'run: {
        let Ok(region) = regions.get(owner) else {
            break 'run AgentCommandResult::Error(
                "agent terminal placement owner is unavailable".into(),
            );
        };
        if context.resolve_pane(run.anchor) != Some((owner, pane)) {
            break 'run AgentCommandResult::Error("agent terminal placement source changed".into());
        }
        let (shell, data) =
            AgentRunShell::for_new_terminal(&settings, &run.command, run.done_marker.as_deref());
        if let Err(error) = AgentRunShell(&shell).validate() {
            break 'run AgentCommandResult::Error(error);
        }
        let explicit = match run.beside {
            Some(pid) => match context
                .terminals
                .pane(pid, &context.panes)
                .filter(|target_pane| context.panes.tab(*target_pane) == context.panes.tab(pane))
            {
                Some(pane) => Some(pane),
                None => {
                    break 'run AgentCommandResult::Error(format!(
                        "run.beside page not found: {pid}"
                    ));
                }
            },
            None => None,
        };
        let bucket = if run.mode == PlacementMode::Split && explicit.is_none() {
            AgentTerminalSelector(region)
                .choose_bucket_pane(pane, &candidates)
                .filter(|target| context.panes.bucket(pane, *target))
                .or_else(|| context.panes.newest_bucket(pane))
        } else {
            None
        };
        let anchor = explicit.or(bucket).unwrap_or(pane);
        let direction = (run.mode == PlacementMode::Split && bucket.is_none())
            .then_some(PaneDirection::from(run.direction));
        let automatic = run.mode != PlacementMode::Split && explicit.is_none();
        let primary_anchor =
            run.mode == PlacementMode::Split && explicit.is_none() && bucket.is_none();
        let source_stack = context.panes.parents.get(owner).unwrap().parent();
        let stack = commands
            .spawn((
                Stack::bundle(),
                LastActivatedAt(if focus { UnixMillis::now().0 } else { 0 }),
            ))
            .insert(PageMetadata {
                url: crate::TerminalPlugin::url().into(),
                ..Default::default()
            })
            .id();
        let process_id = ProcessId::new();
        let request = TerminalStackSpawnRequest {
            pane: anchor,
            cwd: Some(cwd),
            shell: Some(shell),
            agent_run: true,
            pending_input: Some(data),
            process_id: Some(process_id),
            activate: focus,
        };
        commands.entity(operation).insert(PendingAgentPlacement {
            reply,
            owner,
            anchor: run.anchor,
            source_stack,
            source_pane: pane,
            stack,
            request,
            update_latest: run.beside.is_none() && run.mode != PlacementMode::Split,
        });
        commands.trigger(PlaceStackRequest {
            operation,
            stack,
            anchor,
            url: crate::TerminalPlugin::url().into(),
            direction,
            automatic,
            primary_anchor,
            focus,
        });

        return;
    };
    responses.write(reply.response(result));
    commands.entity(operation).despawn();
}

fn placed(
    event: On<StackPlaced>,
    pending: Query<&PendingAgentPlacement>,
    sources: Query<(&ProcessId, &ChildOf)>,
    panes: Query<(), With<Pane>>,
    mut regions: Query<&mut AgentTerminalRegion>,
    replies: Query<(Entity, &PendingRunReply)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    let valid = event.stack == pending.stack
        && panes.contains(pending.source_pane)
        && sources.get(pending.owner).is_ok_and(|(pid, parent)| {
            *pid == pending.anchor && parent.parent() == pending.source_stack
        });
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
    if matches!(result, AgentCommandResult::Error(_))
        && !parents.contains(pending.stack)
        && children
            .get(pending.stack)
            .map_or(true, |children| children.is_empty())
    {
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
    sources: Query<(&ProcessId, &ChildOf)>,
    mut commands: Commands,
) {
    let Ok(pending) = pending.get(event.operation) else {
        return;
    };
    if !sources.get(pending.owner).is_ok_and(|(pid, parent)| {
        *pid == pending.anchor && parent.parent() == pending.source_stack
    }) {
        commands
            .entity(event.operation)
            .insert(vmux_ecs::OperationState::Canceled);
    }
}
