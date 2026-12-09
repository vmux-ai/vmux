use bevy::prelude::*;
use vmux_ecs::launcher::{RestoreKeyboardToStack, StackInPaneChosen};
use vmux_ecs::{ActivateRequest, KeyboardOwner};

use crate::Header;
use crate::active_pane::ActiveStack;
use crate::cef::Browser;
use crate::side_sheet::SideSheet;
use crate::stack::{ComputeFocusSet, Stack};
use crate::tab::Tab;

use commit::CommitPlugin;
use motion::MotionPlugin;
pub(crate) use transition::TransitionRollback;

pub use commit::{
    NativePresentationSet, NativeSelectionCommitted, NativeSurfaceReused, PresentationFlushSet,
    PresentationSettleSet,
};
pub use motion::{StackMotionSet, StackRect};
pub use transition::{
    Layer, LayerOps, Projection, Retiring, Transition, TransitionMut, TransitionOps,
};

mod commit;
mod motion;
mod readiness;
#[cfg(test)]
mod tests;
mod transition;

pub struct PresentationPlugin;

impl Plugin for PresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MotionPlugin, CommitPlugin))
            .add_message::<StackInPaneChosen>()
            .add_message::<RestoreKeyboardToStack>()
            .add_message::<FocusChanged>()
            .add_systems(
                Update,
                (focus_chosen_stack_in_pane, restore_keyboard_to_stack).before(ComputeFocusSet),
            )
            .add_systems(Update, retain_previous_focus.after(ComputeFocusSet));
    }
}

#[derive(Message, Clone, Copy)]
pub(crate) struct FocusChanged {
    pub previous: ActiveStack,
    pub current: ActiveStack,
}

fn retain_previous_focus(
    mut changes: MessageReader<FocusChanged>,
    projection: Projection,
    transitions: Query<(), With<Transition>>,
    entities: Query<(), Or<(With<Tab>, With<Stack>)>>,
    parents: Query<&ChildOf>,
    rollbacks: Query<(), With<TransitionRollback>>,
    mut commands: Commands,
) {
    for change in changes.read() {
        let pair = if change.previous.tab != change.current.tab {
            change.previous.tab.zip(change.current.tab)
        } else if change.previous.stack != change.current.stack {
            change.previous.stack.zip(change.current.stack)
        } else {
            None
        };
        let Some((outgoing, incoming)) = pair else {
            continue;
        };
        let same_container = match (parents.get(outgoing), parents.get(incoming)) {
            (Ok(outgoing_parent), Ok(incoming_parent)) => {
                outgoing_parent.parent() == incoming_parent.parent()
            }
            _ => false,
        };
        if !same_container {
            continue;
        }
        if rollbacks.contains(incoming) {
            commands.entity(incoming).try_remove::<TransitionRollback>();
            continue;
        }
        if let Some(cancelable) = projection.cancelable_path(outgoing, incoming) {
            for owner in cancelable {
                commands.entity(owner).try_remove::<Transition>();
            }
            continue;
        }
        if transitions.contains(incoming)
            || !entities.contains(outgoing)
            || !entities.contains(incoming)
        {
            continue;
        }
        let visible = projection.retained(outgoing).unwrap_or(outgoing);
        if visible != incoming {
            commands
                .entity(incoming)
                .try_insert(Transition::retain(visible));
        }
    }
}

fn restore_keyboard_to_stack(
    mut requests: MessageReader<RestoreKeyboardToStack>,
    all_children: Query<&Children>,
    content_pages: Query<Entity, (With<Browser>, Without<Header>, Without<SideSheet>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(children) = all_children.get(request.stack) else {
            continue;
        };
        for child in children.iter() {
            if content_pages.contains(child) {
                commands.entity(child).try_insert(KeyboardOwner);
            }
        }
    }
}

fn focus_chosen_stack_in_pane(
    mut chosen: MessageReader<StackInPaneChosen>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    mut commands: Commands,
) {
    for event in chosen.read() {
        if !stacks.contains(event.stack) {
            continue;
        }
        commands.trigger(ActivateRequest {
            entity: event.stack,
        });
    }
}
