use std::path::PathBuf;

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::agent::{
    AgentCommandResponse, AgentReply, AgentRequestApplySet, AgentRequestBlocked, AgentRequestReady,
};
use vmux_layout::placement::PlacementCommitSet;
use vmux_setting::AppSettings;
use vmux_space::WorkspaceCwd;

use super::allocation::{PendingAgentPlacement, PendingAgentPlacementMut};
use super::targeting::{
    AgentRunContext, AgentTerminalRegion, AgentTerminalSelector, NextPaneSpawnSequence,
};
use super::{AgentRun, AgentRunShell, AgentRunWithPlacementOverride, PlacementMode};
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
        if let Ok(Some(payload)) = self.0.0.decode::<AgentRun>() {
            return Some((payload, false));
        }
        let payload = self
            .0
            .0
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
            && let Some(reason) = blocked.iter().find(|reason| reason.anchor == run.anchor)
        {
            world
                .entity_mut(operation)
                .insert(BlockedRun(reason.reason.clone()));
        }
        world.trigger(PrepareRun { operation });
        world.flush();
    }
}

fn prepare_run(
    event: On<PrepareRun>,
    requests: Query<(&ReceivedRun, Option<&BlockedRun>)>,
    context: AgentRunContext,
    settings: Res<AppSettings>,
    mut regions: Query<&mut AgentTerminalRegion>,
    mut pending: Query<(
        Entity,
        &mut PendingAgentPlacement,
        &vmux_ecs::OperationState,
    )>,
    mut sequences: NextPaneSpawnSequence,
    mut commands: Commands,
    mut terminal_reinput: MessageWriter<TerminalReinputRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let operation = event.operation;
    let Ok((received, blocked)) = requests.get(operation) else {
        return;
    };
    let request = &received.0;
    let Some((run, placement_override)) = ReceivedRunDecoder(received).decode_run() else {
        commands.entity(operation).despawn();
        return;
    };
    let reply = AgentReply::new(request.request_id);
    let result = 'run: {
        if let Some(reason) = blocked {
            break 'run AgentCommandResult::Error(reason.0.clone());
        }
        if let Err(error) = run.validate_placement(placement_override, &settings) {
            break 'run AgentCommandResult::Error(error.into());
        }
        let focus = request.origin.allows_focus(run.focus);
        if let Some(process_id) = run.terminal {
            if matches!(request.origin, vmux_ecs::agent::CommandOrigin::Agent { .. }) {
                let Some((_, anchor_pane)) = context.resolve_pane(run.anchor) else {
                    break 'run AgentCommandResult::Error("self process not found".into());
                };
                let same_tab = context
                    .terminals
                    .pane(process_id, &context.panes)
                    .is_some_and(|target_pane| {
                        context.panes.tab(target_pane) == context.panes.tab(anchor_pane)
                    });
                if !same_tab {
                    break 'run AgentCommandResult::Error(format!(
                        "run.terminal page not found: {process_id}"
                    ));
                }
            }
            let launch = match context.terminals.launch(process_id) {
                Ok(launch) => launch,
                Err(error) => break 'run AgentCommandResult::Error(error),
            };
            terminal_reinput.write(AgentRunShell::reinput(
                process_id,
                &launch,
                &run.command,
                run.done_marker.as_deref(),
                false,
            ));
            break 'run AgentCommandResult::Text(process_id.to_string());
        }
        let Some((owner, pane)) = context.resolve_pane(run.anchor) else {
            break 'run AgentCommandResult::Error("self process not found".into());
        };
        let cwd = match WorkspaceCwd::resolve(
            context.tab_cwd(pane).as_deref(),
            context.agent_cwd(owner).as_deref(),
        ) {
            Ok(cwd) => cwd,
            Err(error) => break 'run AgentCommandResult::Error(error),
        };
        let Ok(mut region) = regions.get_mut(owner) else {
            break 'run AgentCommandResult::Error(
                "agent terminal placement owner is unavailable".into(),
            );
        };
        if run.beside.is_none() && run.mode == PlacementMode::Auto {
            for (placement, mut pending, state) in &mut pending {
                if !PendingAgentPlacementMut(&mut pending).append(owner, &run, &cwd, state) {
                    continue;
                }
                commands
                    .entity(operation)
                    .insert(PendingRunReply { placement, reply });
                return;
            }
        }
        let candidates = context.terminals.candidates(pane, &context.panes, &cwd);
        if run.beside.is_none()
            && run.mode == PlacementMode::Auto
            && let Some(candidate) =
                AgentTerminalSelector(&region).choose_reusable_terminal(pane, &candidates)
        {
            let launch = match context.terminals.launch(candidate.pid) {
                Ok(launch) => launch,
                Err(error) => break 'run AgentCommandResult::Error(error),
            };
            terminal_reinput.write(AgentRunShell::reinput(
                candidate.pid,
                &launch,
                &run.command,
                run.done_marker.as_deref(),
                true,
            ));
            region.run_terminal = Some(candidate.pid);
            region.run_pane = Some(candidate.pane);
            commands.entity(candidate.pane).insert(sequences.take());
            if focus {
                for entity in context.panes.activation_entities(candidate) {
                    commands.entity(entity).insert(LastActivatedAt::now());
                }
            }
            break 'run AgentCommandResult::Text(candidate.pid.to_string());
        }
        commands.entity(operation).insert(PreparedRun {
            run,
            reply,
            owner,
            pane,
            cwd,
            focus,
        });
        commands.trigger(AllocateRun { operation });
        return;
    };
    responses.write(reply.response(result));
    commands.entity(operation).despawn();
}
