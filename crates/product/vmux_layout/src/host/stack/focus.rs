use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
pub use vmux_contract::layout::stack::{ActiveTabParam, LayoutFocus};
use vmux_manifest::command::CommandMessagePlugin;

use crate::active_pane::{ActiveStack, LocalActiveStackBundle, ProfileId};
use crate::host::command::LayoutRequestSet;
use crate::host::swap::SwapSiblings;
use crate::host::target::SiblingDirection;
use crate::pane::PendingCursorWarp;

use super::request::{FocusCommandRequest, FocusRequest, MoveCommandRequest, MoveRequest};
use super::{ComputeFocusSet, FocusPhase, LiveStack, ShiftPhase};

pub(super) struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                FocusCommandRequest::COMMAND_MESSAGE,
                MoveCommandRequest::COMMAND_MESSAGE,
            ],
        })
        .add_message::<FocusCommandRequest>()
        .add_message::<MoveCommandRequest>()
        .add_message::<FocusRequest>()
        .add_message::<MoveRequest>()
        .add_message::<crate::presentation::FocusChanged>()
        .add_systems(Update, (forward_command, focus).chain().in_set(FocusPhase))
        .add_systems(
            Update,
            (forward_move_command, shift).chain().in_set(ShiftPhase),
        )
        .add_systems(
            Update,
            compute
                .in_set(ComputeFocusSet)
                .after(LayoutRequestSet::Handle)
                .after(crate::window::TabLayoutSpawnSet)
                .after(crate::active::ActiveSystemSet::Descendants)
                .after(crate::space::CurrentSpaceSet)
                .before(vmux_ecs::PageOpenSet::ResolveTarget),
        );
    }
}

fn forward_command(
    mut commands: PopulatedMessageReader<FocusCommandRequest>,
    mut requests: MessageWriter<FocusRequest>,
) {
    for request in commands.read() {
        requests.write(FocusRequest(request.0));
    }
}

fn forward_move_command(
    mut commands: PopulatedMessageReader<MoveCommandRequest>,
    mut requests: MessageWriter<MoveRequest>,
) {
    for request in commands.read() {
        requests.write(MoveRequest(request.0));
    }
}

fn compute(
    mut profiles: Query<(&ProfileId, &mut ActiveStack)>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    mut changes: MessageWriter<crate::presentation::FocusChanged>,
    mut commands: Commands,
) {
    let tab = active_tab_param.get();
    let (_, pane, stack) = focus.resolve(tab);
    let next = ActiveStack { tab, pane, stack };
    for (profile, mut active) in &mut profiles {
        if profile.agent.is_none() {
            if *active != next {
                changes.write(crate::presentation::FocusChanged {
                    previous: *active,
                    current: next,
                });
                *active = next;
            }
            return;
        }
    }
    changes.write(crate::presentation::FocusChanged {
        previous: ActiveStack::default(),
        current: next,
    });
    commands.spawn(LocalActiveStackBundle::from(next));
}

fn focus(
    mut reader: PopulatedMessageReader<FocusRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, LiveStack>,
    mut commands: Commands,
) {
    let requests: Vec<_> = reader.read().copied().collect();
    let (active_tab, active_pane, active_stack) = focus.resolve(active_tab_param.get());
    let Some(active_tab) = active_tab else {
        return;
    };
    let mut stacks = Vec::new();
    for pane in focus.leaves(active_tab) {
        if let Ok(children) = focus.pane_children.get(pane) {
            for child in children.iter() {
                if stack_q.contains(child) {
                    stacks.push((pane, child));
                }
            }
        }
    }
    if stacks.len() < 2 {
        return;
    }
    let Some(mut current) = stacks
        .iter()
        .position(|&(_, stack)| Some(stack) == active_stack)
    else {
        return;
    };
    for request in requests {
        current = if request.0 == SiblingDirection::Next {
            (current + 1) % stacks.len()
        } else {
            (current + stacks.len() - 1) % stacks.len()
        };
    }
    let (target_pane, target_stack) = stacks[current];
    commands.trigger(vmux_ecs::ActivateRequest {
        entity: target_stack,
    });
    if active_pane != Some(target_pane) {
        commands.entity(target_pane).insert(PendingCursorWarp);
    }
}

fn shift(
    mut reader: PopulatedMessageReader<MoveRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, LiveStack>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let (_, active_pane, active_stack) = focus.resolve(active_tab_param.get());
        let Some(pane) = active_pane else {
            continue;
        };
        let Some(stack) = active_stack else {
            continue;
        };
        let Ok(children) = focus.pane_children.get(pane) else {
            continue;
        };
        let kind_positions: Vec<usize> = children
            .iter()
            .enumerate()
            .filter(|(_, entity)| stack_q.contains(*entity))
            .map(|(index, _)| index)
            .collect();
        let Some(active_index) = kind_positions
            .iter()
            .position(|&position| children[position] == stack)
        else {
            continue;
        };
        let pair = if request.0 == SiblingDirection::Previous {
            active_index
                .checked_sub(1)
                .map(|previous| (active_index, previous))
        } else {
            (active_index + 1 < kind_positions.len()).then(|| (active_index, active_index + 1))
        };
        if let Some((a, b)) = pair {
            commands.queue(SwapSiblings {
                parent: pane,
                kind_positions,
                a,
                b,
            });
        }
    }
}
