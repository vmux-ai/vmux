use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{SystemParam, SystemState};
use vmux_api::protocol::{AgentCommandResult, AgentPayload, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_contract::agent::{
    AgentCommandResponse, AgentReply, AgentRequestApplySet, AgentRequestBlocked, AgentRequestReady,
};
use vmux_contract::layout::target::LayoutTargets;
use vmux_ecs::{LastActivatedAt, LayoutSet, OperationState};

use super::allocation::PendingAgentPlacement;
use super::targeting::{
    AgentRunContext, AgentTerminalRegion, RunTerminalCandidate, TouchPaneSpawnSeq,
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
                vmux_ecs::OperationBundle::try_new("terminal.agent.placement")
                    .expect("fixed agent placement operation"),
                vmux_ecs::OperationRetained,
                ReceivedRun(request),
            ))
            .id();
        if let Some((run, _)) =
            Option::<(AgentRun, bool)>::from(world.get::<ReceivedRun>(operation).unwrap())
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
    regions: Query<'w, 's, &'static mut AgentTerminalRegion>,
    targets: LayoutTargets<'w, 's>,
    pending: Query<
        'w,
        's,
        (
            Entity,
            &'static mut PendingAgentPlacement,
            &'static OperationState,
        ),
    >,
    commands: Commands<'w, 's>,
    terminal_reinput: MessageWriter<'w, TerminalReinputRequest>,
}

impl RunDispatcher<'_, '_> {
    fn resolve_explicit(&self, run: &AgentRun) -> Result<Option<ProcessId>, String> {
        let target = run
            .target
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        match (run.terminal, target) {
            (Some(_), Some(_)) => Err("run accepts either terminal or target, not both".into()),
            (Some(pid), None) => Ok(Some(pid)),
            (None, None) => Ok(None),
            (None, Some(raw)) => {
                let spec = TargetSpec::parse(raw).map_err(|error| error.to_string())?;
                self.targets
                    .resolve(&spec, run.anchor)?
                    .process_id
                    .map(Some)
                    .ok_or_else(|| format!("target '{raw}' has no terminal process"))
            }
        }
    }

    fn try_append(&mut self, owner: Entity, run: &AgentRun, cwd: &Path) -> Option<Entity> {
        if run.beside.is_some() || run.mode != PlacementMode::Auto {
            return None;
        }
        let desired_cwd = cwd.canonicalize().ok()?;
        for (placement, mut pending, state) in &mut self.pending {
            let active = matches!(state, OperationState::Pending | OperationState::Running);
            let matched = pending.owner == owner
                && run.anchor == Some(pending.anchor)
                && pending.update_latest;
            let req = &mut pending.request;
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
            let data =
                AgentRunShell(shell).format_input(&run.command, run.done_marker.as_deref(), false);
            req.pending_input.get_or_insert_default().extend(data);
            return Some(placement);
        }
        None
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
        let ctx = &self.context;
        let candidates = ctx.terminals.candidates(pane, &ctx.panes, cwd);
        let Some(candidate) =
            RunTerminalCandidate::choose_reusable_terminal(&region, pane, &candidates)
        else {
            return Ok(None);
        };
        let launch = match ctx.terminals.launch(candidate.pid) {
            Ok(launch) => launch,
            Err(error) => return Ok(Some(AgentCommandResult::Error(error))),
        };
        let reinput = AgentRunShell::reinput(
            candidate.pid,
            &launch,
            &run.command,
            run.done_marker.as_deref(),
            true,
        );
        self.terminal_reinput.write(reinput);
        (region.run_terminal, region.run_pane) = (Some(candidate.pid), Some(candidate.pane));
        self.commands.queue(TouchPaneSpawnSeq(candidate.pane));
        if focus {
            for entity in ctx.panes.activation_entities(candidate) {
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
    let Some((run, placement_override)) = Option::<(AgentRun, bool)>::from(received) else {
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
        let explicit_terminal = match dispatcher.resolve_explicit(&run) {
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
        if let Some(placement) = dispatcher.try_append(owner, &run, &cwd) {
            dispatcher
                .commands
                .entity(operation)
                .insert(PendingRunReply { placement, reply });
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
