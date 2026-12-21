use std::path::{Path, PathBuf};

use bevy::ecs::system::{SystemParam, SystemState};
use bevy::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_ecs::agent::{
    AgentCommandResponse, AgentReply, AgentRequestApplySet, AgentRequestBlocked, AgentRequestReady,
};
use vmux_ecs::{LastActivatedAt, OperationState};
use vmux_layout::placement::PlacementCommitSet;
use vmux_layout::target::LayoutTargets;

use super::allocation::PendingAgentPlacement;
use super::targeting::{
    AgentRunContext, AgentTerminalRegion, AgentTerminalSelector, NextPaneSpawnSequence,
};
use super::{
    AgentRun, AgentRunShell, AgentRunWithPlacementOverride, PendingSpawnInput, PlacementMode,
};
use crate::{TerminalReinputRequest, TerminalStackSpawnSet};

pub(super) struct AgentRunDispatchPlugin;

impl Plugin for AgentRunDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(prepare_run).add_systems(
            Update,
            (initialize_regions, ApplyDeferred, run_agent_commands)
                .chain()
                .in_set(AgentRequestApplySet)
                .before(PlacementCommitSet)
                .before(TerminalStackSpawnSet),
        );
    }
}

#[derive(Component)]
struct ReceivedRun(AgentRequestReady);

struct ReceivedRunDecoder<'a>(&'a ReceivedRun);

impl ReceivedRunDecoder<'_> {
    fn decode_run(&self) -> Option<(AgentRun, bool)> {
        if let Ok(Some(payload)) = self.0.0.request.decode::<AgentRun>() {
            return Some((payload, false));
        }
        let payload = self
            .0
            .0
            .request
            .decode::<AgentRunWithPlacementOverride>()
            .ok()
            .flatten()?;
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
        let (mut requests, mut blocked) = inputs.get_mut(world).unwrap();
        (
            requests.read().cloned().collect::<Vec<_>>(),
            blocked.read().cloned().collect::<Vec<_>>(),
        )
    };
    for request in requests {
        let operation = world
            .spawn((
                Name::new("Agent terminal placement"),
                vmux_ecs::Operation::bundle("terminal.agent.placement")
                    .expect("fixed agent placement operation"),
                vmux_ecs::OperationRetained,
                ReceivedRun(request),
            ))
            .id();
        if let Some((run, _)) =
            ReceivedRunDecoder(world.get::<ReceivedRun>(operation).unwrap()).decode_run()
            && let Some(anchor) = run.anchor
            && let Some(reason) = blocked.iter().find(|reason| reason.anchor == anchor)
        {
            world
                .entity_mut(operation)
                .insert(BlockedRun(reason.reason.clone()));
        }
        world.trigger(PrepareRun { operation });
        world.flush();
    }
}

#[derive(SystemParam)]
struct RunDispatcher<'w, 's> {
    context: AgentRunContext<'w, 's>,
    targets: LayoutTargets<'w, 's>,
    regions: Query<'w, 's, &'static mut AgentTerminalRegion>,
    pending: Query<
        'w,
        's,
        (
            Entity,
            &'static mut PendingAgentPlacement,
            &'static OperationState,
        ),
    >,
    sequences: NextPaneSpawnSequence<'w, 's>,
    commands: Commands<'w, 's>,
    terminal_reinput: MessageWriter<'w, TerminalReinputRequest>,
}

impl RunDispatcher<'_, '_> {
    fn resolve_explicit_target(&self, run: &AgentRun) -> Result<Option<ProcessId>, String> {
        let target = run
            .target
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if run.terminal.is_some() && target.is_some() {
            return Err("run accepts either terminal or target, not both".into());
        }
        if let Some(pid) = run.terminal {
            return Ok(Some(pid));
        }
        let Some(raw) = target else {
            return Ok(None);
        };
        let resolved = self.targets.resolve(&TargetSpec::parse(raw)?, run.anchor)?;
        resolved
            .process_id
            .map(Some)
            .ok_or_else(|| format!("target '{raw}' has no terminal process"))
    }

    fn try_append_pending(
        &mut self,
        operation: Entity,
        owner: Entity,
        run: &AgentRun,
        cwd: &Path,
        reply: AgentReply,
    ) -> bool {
        if run.beside.is_some() || run.mode != PlacementMode::Auto {
            return false;
        }
        for (placement, mut pending, state) in &mut self.pending {
            let active = matches!(state, OperationState::Pending | OperationState::Running);
            if pending.owner != owner
                || run.anchor != Some(pending.anchor)
                || !pending.update_latest
                || !active
            {
                continue;
            }
            if PendingSpawnInput(&mut pending.request)
                .append(cwd, &run.command, run.done_marker.as_deref())
                .is_some()
            {
                self.commands
                    .entity(operation)
                    .insert(PendingRunReply { placement, reply });
                return true;
            }
        }
        false
    }

    fn try_reuse_terminal(
        &mut self,
        run: &AgentRun,
        owner: Entity,
        pane: Entity,
        cwd: &Path,
        focus: bool,
    ) -> Result<Option<AgentCommandResult>, String> {
        let Ok(mut region) = self.regions.get_mut(owner) else {
            return Err("agent terminal placement owner is unavailable".into());
        };
        if run.beside.is_some() || run.mode != PlacementMode::Auto {
            return Ok(None);
        }
        let candidates = self
            .context
            .terminals
            .candidates(pane, &self.context.panes, cwd);
        let Some(candidate) =
            AgentTerminalSelector(&region).choose_reusable_terminal(pane, &candidates)
        else {
            return Ok(None);
        };
        let launch = match self.context.terminals.launch(candidate.pid) {
            Ok(launch) => launch,
            Err(error) => return Ok(Some(AgentCommandResult::Error(error))),
        };
        self.terminal_reinput.write(AgentRunShell::reinput(
            candidate.pid,
            &launch,
            &run.command,
            run.done_marker.as_deref(),
            true,
        ));
        region.run_terminal = Some(candidate.pid);
        region.run_pane = Some(candidate.pane);
        self.commands
            .entity(candidate.pane)
            .insert(self.sequences.take());
        if focus {
            for entity in self.context.panes.activation_entities(candidate) {
                self.commands.entity(entity).insert(LastActivatedAt::now());
            }
        }
        Ok(Some(AgentCommandResult::Text(candidate.pid.to_string())))
    }
}

fn prepare_run(
    event: On<PrepareRun>,
    requests: Query<(&ReceivedRun, Option<&BlockedRun>)>,
    mut dispatcher: RunDispatcher,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok((received, blocked)) = requests.get(operation) else {
        return;
    };
    let request = &received.0;
    let Some((run, placement_override)) = ReceivedRunDecoder(received).decode_run() else {
        dispatcher.commands.entity(operation).despawn();
        return;
    };
    let reply = AgentReply::new(request.request_id);
    let result = 'run: {
        if let Some(reason) = blocked {
            break 'run AgentCommandResult::Error(reason.0.clone());
        }
        if let Err(error) = run.validate_placement(
            placement_override,
            dispatcher.context.allow_placement_override(),
        ) {
            break 'run AgentCommandResult::Error(error.into());
        }
        let explicit_terminal = match dispatcher.resolve_explicit_target(&run) {
            Ok(terminal) => terminal,
            Err(error) => break 'run AgentCommandResult::Error(error),
        };
        let focus = request.origin.allows_focus(run.focus);
        if let Some(process_id) = explicit_terminal {
            let launch = match dispatcher.context.resolve_explicit_terminal(
                &request.origin,
                run.anchor,
                process_id,
            ) {
                Ok(launch) => launch,
                Err(error) => break 'run AgentCommandResult::Error(error),
            };
            dispatcher.terminal_reinput.write(AgentRunShell::reinput(
                process_id,
                &launch,
                &run.command,
                run.done_marker.as_deref(),
                false,
            ));
            break 'run AgentCommandResult::Text(process_id.to_string());
        }
        let Some((anchor, owner, pane)) = run.anchor.and_then(|anchor| {
            dispatcher
                .context
                .resolve_pane(anchor)
                .map(|(o, p)| (anchor, o, p))
        }) else {
            break 'run AgentCommandResult::Error("self process not found".into());
        };
        let cwd = match dispatcher.context.resolve_run_cwd(owner, pane) {
            Ok(cwd) => cwd,
            Err(error) => break 'run AgentCommandResult::Error(error),
        };
        if !dispatcher.regions.contains(owner) {
            break 'run AgentCommandResult::Error(
                "agent terminal placement owner is unavailable".into(),
            );
        }
        if dispatcher.try_append_pending(operation, owner, &run, &cwd, reply) {
            return;
        }
        match dispatcher.try_reuse_terminal(&run, owner, pane, &cwd, focus) {
            Ok(Some(reused)) => break 'run reused,
            Err(error) => break 'run AgentCommandResult::Error(error),
            Ok(None) => {}
        }
        dispatcher.commands.entity(operation).insert(PreparedRun {
            run,
            anchor,
            reply,
            owner,
            pane,
            cwd,
            focus,
        });
        dispatcher.commands.trigger(AllocateRun { operation });
        return;
    };
    responses.write(reply.response(result));
    dispatcher.commands.entity(operation).despawn();
}
