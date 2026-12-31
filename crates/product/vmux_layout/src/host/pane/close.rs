use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{OperationBundle, OperationState, PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::*;
use vmux_window::dialog::{
    DialogButtons, MessageDialogOutcome, MessageDialogSpec, NativeDialogPlugin, NativeDialogSet,
};

use crate::{
    CloseRequiresConfirmation,
    stack::{ActiveTabParam, CloseStackReason, CloseStackRequest, LayoutFocus, Stack, StackBundle},
};

use super::{CloseRequest, Pane, PaneHierarchy, PaneSize, PaneSplit};
use crate::host::command::LayoutRequestSet;
#[cfg(test)]
use confirm_force_closes as process_force_closes;

pub(super) struct ClosePlugin;

impl Plugin for ClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NativeDialogPlugin)
            .add_message::<CloseRequest>()
            .add_message::<PaneCloseRequest>()
            .add_message::<CloseDialogResult>()
            .add_observer(collapse_sibling)
            .add_systems(
                Update,
                (request, close, ApplyDeferred, start_dialogs)
                    .chain()
                    .in_set(LayoutRequestSet::Handle)
                    .before(crate::stack::CloseStackSet),
            )
            .add_systems(
                Update,
                (
                    poll_dialogs.after(NativeDialogSet::Collect),
                    confirm_force_closes,
                    apply_dialog_results,
                )
                    .chain()
                    .in_set(LayoutRequestSet::Dispatch),
            );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct PendingPaneClose;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct ForcePaneClose;

#[derive(Message)]
struct PaneCloseRequest(Entity);

#[derive(Message)]
struct CloseDialogResult {
    target: Entity,
    confirmed: bool,
}

#[derive(Component)]
struct CloseDialogOperation {
    target: Entity,
}

#[derive(Event)]
struct CollapseSingleSibling {
    active: Entity,
    parent: Entity,
    sibling: Entity,
}

fn request(
    mut reader: PopulatedMessageReader<CloseRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    nodes: Query<(
        Option<&Children>,
        Has<Pane>,
        Has<CloseRequiresConfirmation>,
        Has<PendingPaneClose>,
    )>,
    dialogs: Query<&CloseDialogOperation>,
    mut requests: MessageWriter<PaneCloseRequest>,
    mut commands: Commands,
) {
    let mut requested = HashSet::new();
    for _ in reader.read() {
        let (_, Some(active), _) = focus.resolve(active_tab.get()) else {
            continue;
        };
        if !requested.insert(active) {
            continue;
        }
        let (needs_confirmation, is_pending) = match nodes.get(active) {
            Ok((Some(stacks), true, _, is_pending)) => {
                let mut stack_walk: Vec<Entity> = stacks.iter().collect();
                let mut required = false;
                while let Some(entity) = stack_walk.pop() {
                    if let Ok((descendants, _, close_required, _)) = nodes.get(entity) {
                        if close_required {
                            required = true;
                            break;
                        }
                        if let Some(descendants) = descendants {
                            stack_walk.extend(descendants.iter());
                        }
                    }
                }
                (required, is_pending)
            }
            Ok((_, _, _, is_pending)) => (false, is_pending),
            Err(_) => (false, false),
        };
        if needs_confirmation {
            let dialog_open = dialogs.iter().any(|dialog| dialog.target == active);
            if !is_pending && !dialog_open {
                commands.entity(active).insert(PendingPaneClose);
            }
            continue;
        }

        requests.write(PaneCloseRequest(active));
    }
}

fn close(
    mut requests: PopulatedMessageReader<PaneCloseRequest>,
    panes: PaneHierarchy,
    focus: LayoutFocus,
    entities: Query<(
        Option<&ChildOf>,
        Has<PaneSplit>,
        Option<&LastActivatedAt>,
        Has<Stack>,
    )>,
    focused_space: crate::space::FocusedSpace,
    mut stack_close_requests: MessageWriter<CloseStackRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let mut closed = HashSet::new();
    let mut collapsed_splits = HashSet::new();
    let first_stack = |pane: Entity| {
        panes.children(pane)?.iter().find(|&entity| {
            entities
                .get(entity)
                .is_ok_and(|(_, _, _, is_stack)| is_stack)
        })
    };
    for request in requests.read() {
        let active = request.0;
        if closed.contains(&active) {
            continue;
        }
        let Ok((Some(child_of), _, _, _)) = entities.get(active) else {
            continue;
        };
        let parent = child_of.get();
        if collapsed_splits.contains(&parent) || closed.contains(&parent) {
            continue;
        }
        let parent_is_split = entities
            .get(parent)
            .is_ok_and(|(_, is_split, _, _)| is_split);
        if !parent_is_split {
            closed.insert(active);
            if let Some(current) = focus.stack(active).or_else(|| first_stack(active)) {
                stack_close_requests.write(CloseStackRequest {
                    stack: current,
                    reason: CloseStackReason::ResetPane,
                });
                continue;
            }
            let stack = commands
                .spawn((
                    StackBundle::default(),
                    LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                    ChildOf(active),
                ))
                .id();
            commands
                .entity(active)
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
            page_open_requests.write(PageOpenRequest {
                target: PageOpenTarget::Stack(stack),
                url: focused_space.resolved_startup_url(),
                request_id: None,
            });
            continue;
        }
        let Some(children) = panes.children(parent) else {
            continue;
        };
        let siblings: Vec<Entity> = children
            .iter()
            .filter(|&entity| {
                entity != active
                    && !closed.contains(&entity)
                    && (panes.is_leaf(entity)
                        || entities
                            .get(entity)
                            .is_ok_and(|(_, is_split, _, _)| is_split))
            })
            .collect();
        if siblings.len() >= 2 {
            closed.insert(active);
            commands.entity(active).despawn();
            let newest = siblings
                .iter()
                .copied()
                .max_by_key(|&entity| {
                    entities
                        .get(entity)
                        .ok()
                        .and_then(|(_, _, time, _)| time.map(|t| t.0))
                        .unwrap_or(0)
                })
                .unwrap_or(siblings[0]);
            let leaf = panes.first_leaf(newest);
            let target = focus
                .stack(leaf)
                .or_else(|| first_stack(leaf))
                .unwrap_or(leaf);
            commands.trigger(vmux_ecs::ActivateRequest { entity: target });
            continue;
        }
        let Some(sibling) = siblings.into_iter().next() else {
            continue;
        };
        closed.insert(active);
        closed.insert(sibling);
        collapsed_splits.insert(parent);
        commands.trigger(CollapseSingleSibling {
            active,
            parent,
            sibling,
        });
    }
}

fn collapse_sibling(
    trigger: On<CollapseSingleSibling>,
    panes: PaneHierarchy,
    focus: LayoutFocus,
    entities: Query<(Option<&PaneSplit>, Option<&PaneSize>, Has<Stack>)>,
    mut nodes: Query<&mut Node, With<Pane>>,
    mut commands: Commands,
) {
    let &CollapseSingleSibling {
        active,
        parent,
        sibling,
    } = trigger.event();
    let first_stack = |pane: Entity| {
        panes
            .children(pane)?
            .iter()
            .find(|&entity| entities.get(entity).is_ok_and(|(_, _, is_stack)| is_stack))
    };
    let sibling_children: Vec<Entity> = panes
        .children(sibling)
        .map(|children| children.iter().collect())
        .unwrap_or_default();
    for &child in &sibling_children {
        commands.entity(child).insert(ChildOf(parent));
    }
    let sibling_split = entities.get(sibling).ok().and_then(|(split, _, _)| split);
    let (new_active_pane, preferred_stack) = if let Some(split) = sibling_split {
        let direction = split.direction;
        let new_active_pane = panes.first_leaf(sibling);
        commands.entity(sibling).remove::<ChildOf>();
        commands.entity(sibling).despawn();
        commands.entity(parent).insert(PaneSplit { direction });
        if let Ok(mut node) = nodes.get_mut(parent) {
            node.flex_direction = Direction::from(direction);
            let _ = crate::pane::PaneSplitGapsApplied::from((
                direction,
                &mut *node,
                crate::event::PANE_GAP_PX,
            ));
        }
        (new_active_pane, None)
    } else {
        let preferred_stack = focus.stack(sibling).or_else(|| first_stack(sibling));
        let flex_grow = entities
            .get(parent)
            .ok()
            .and_then(|(_, size, _)| size.map(|s| s.flex_grow))
            .unwrap_or(1.0);
        commands.entity(parent).remove::<PaneSplit>();
        commands.entity(parent).insert(Node {
            flex_grow,
            flex_basis: Val::Px(0.0),
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Stretch,
            ..Default::default()
        });
        commands.entity(sibling).despawn();
        (parent, preferred_stack)
    };
    commands.entity(active).despawn();
    let active_stack = preferred_stack
        .or_else(|| focus.stack(new_active_pane))
        .or_else(|| first_stack(new_active_pane))
        .or_else(|| {
            sibling_children
                .iter()
                .copied()
                .find(|&entity| entities.get(entity).is_ok_and(|(_, _, is_stack)| is_stack))
        });
    commands.trigger(vmux_ecs::ActivateRequest {
        entity: active_stack.unwrap_or(new_active_pane),
    });
}

fn poll_dialogs(
    dialogs: Populated<(
        Entity,
        &CloseDialogOperation,
        Option<&MessageDialogOutcome>,
        &OperationState,
    )>,
    mut results: MessageWriter<CloseDialogResult>,
    mut commands: Commands,
) {
    for (entity, dialog, result, state) in &dialogs {
        if let Some(result) = result {
            results.write(CloseDialogResult {
                target: dialog.target,
                confirmed: result.0,
            });
            commands.entity(entity).despawn();
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn confirm_force_closes(
    pending: Populated<Entity, (With<ForcePaneClose>, With<Pane>)>,
    mut results: MessageWriter<CloseDialogResult>,
    mut commands: Commands,
) {
    for pane in &pending {
        commands.entity(pane).remove::<ForcePaneClose>();
        results.write(CloseDialogResult {
            target: pane,
            confirmed: true,
        });
    }
}

fn apply_dialog_results(
    mut results: PopulatedMessageReader<CloseDialogResult>,
    panes: Query<(), With<Pane>>,
    mut close_requests: MessageWriter<PaneCloseRequest>,
) {
    for result in results.read() {
        if !result.confirmed || !panes.contains(result.target) {
            continue;
        }
        close_requests.write(PaneCloseRequest(result.target));
    }
}

fn start_dialogs(
    dialogs: Query<(), With<CloseDialogOperation>>,
    pending_panes: Populated<Entity, (With<PendingPaneClose>, With<Pane>)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    if !dialogs.is_empty() {
        return;
    }
    let Some(target) = pending_panes.iter().next() else {
        return;
    };
    commands.entity(target).remove::<PendingPaneClose>();
    commands.spawn((
        OperationBundle::named("layout.close_pane_confirm"),
        CloseDialogOperation { target },
        MessageDialogSpec {
            title: "Close terminal?".into(),
            description: "A process is still running in this terminal. Close anyway?".into(),
            buttons: DialogButtons::YesNo,
            ..Default::default()
        },
    ));
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests;
