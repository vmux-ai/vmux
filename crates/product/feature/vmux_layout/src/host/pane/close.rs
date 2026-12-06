use bevy::ecs::system::Commands;
use bevy::{ecs::relationship::Relationship, prelude::*};
use vmux_ecs::{OperationBundle, OperationState, PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;
use vmux_window::dialog::{
    DialogButtons, MessageDialogRequest, MessageDialogResult, NativeDialogPlugin, NativeDialogSet,
};

use crate::{
    CloseRequiresConfirmation,
    settings::ConfirmCloseSettings,
    stack::{ActiveTabParam, CloseStackRequest, LayoutFocus, Stack},
};

use super::{CloseRequest, Pane, PaneHierarchy, PaneSize, PaneSplit, PaneStacks};
use crate::host::command::LayoutRequestSet;

pub(super) struct ClosePlugin;

impl Plugin for ClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NativeDialogPlugin)
            .add_message::<CloseRequest>()
            .add_message::<PaneCloseRequest>()
            .add_message::<CloseDialogResult>()
            .add_systems(
                Update,
                (request, close)
                    .chain()
                    .in_set(LayoutRequestSet::Handle)
                    .before(crate::stack::CloseStackSet),
            )
            .add_systems(
                Update,
                (
                    poll_dialogs.after(NativeDialogSet::Collect),
                    process_force_closes,
                    apply_dialog_results,
                    start_dialogs,
                )
                    .chain()
                    .in_set(LayoutRequestSet::Dispatch),
            );
    }
}

#[derive(Component)]
pub struct PendingPaneClose;

#[derive(Component)]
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

fn request(
    mut reader: MessageReader<CloseRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    all_children: Query<&Children>,
    pane_children: Query<&Children, With<Pane>>,
    close_required: Query<(), With<CloseRequiresConfirmation>>,
    pending: Query<(), With<PendingPaneClose>>,
    settings: Res<ConfirmCloseSettings>,
    mut requests: MessageWriter<PaneCloseRequest>,
    mut commands: Commands,
) {
    for _ in reader.read() {
        let (_, Some(active), _) = focus.resolve(active_tab.get()) else {
            continue;
        };
        let needs_confirmation = settings.enabled
            && pane_has_close_confirmation(active, &pane_children, &all_children, &close_required);
        if needs_confirmation {
            if !pending.contains(active) {
                commands.entity(active).insert(PendingPaneClose);
            }
            continue;
        }

        requests.write(PaneCloseRequest(active));
    }
}

fn close(
    mut requests: MessageReader<PaneCloseRequest>,
    panes: PaneHierarchy,
    pane_times: Query<(Entity, &LastActivatedAt), With<Pane>>,
    pane_stacks: PaneStacks,
    focus: LayoutFocus,
    child_of: Query<&ChildOf>,
    splits: Query<&PaneSplit>,
    pane_sizes: Query<&PaneSize>,
    stacks: Query<Entity, With<Stack>>,
    mut nodes: Query<&mut Node, With<Pane>>,
    focused_space: crate::space::FocusedSpace,
    mut stack_close_requests: MessageWriter<CloseStackRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let active = request.0;
        let Ok(parent) = child_of.get(active).map(Relationship::get) else {
            continue;
        };
        if !splits.contains(parent) {
            if let Some(current) = focus.stack(active).or_else(|| pane_stacks.first(active)) {
                stack_close_requests.write(CloseStackRequest::reset_pane(current));
                continue;
            }
            let stack = commands
                .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(active)))
                .id();
            commands.entity(active).insert(LastActivatedAt::now());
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
                entity != active && (panes.is_leaf(entity) || splits.contains(entity))
            })
            .collect();

        if siblings.len() >= 2 {
            commands.entity(active).despawn();
            let newest = siblings
                .iter()
                .copied()
                .max_by_key(|&entity| pane_times.get(entity).map(|(_, time)| time.0).unwrap_or(0))
                .unwrap_or(siblings[0]);
            let leaf = panes.first_leaf(newest);
            commands.entity(leaf).insert(LastActivatedAt::now());
            if let Some(stack) = focus.stack(leaf).or_else(|| pane_stacks.first(leaf)) {
                commands.entity(stack).insert(LastActivatedAt::now());
            }
            continue;
        }

        let Some(sibling) = siblings.into_iter().next() else {
            continue;
        };
        collapse_single_sibling(
            active,
            parent,
            sibling,
            &panes,
            &pane_stacks,
            &focus,
            &splits,
            &pane_sizes,
            &stacks,
            &mut nodes,
            &mut commands,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn collapse_single_sibling(
    active: Entity,
    parent: Entity,
    sibling: Entity,
    panes: &PaneHierarchy,
    pane_stacks: &PaneStacks,
    focus: &LayoutFocus,
    splits: &Query<&PaneSplit>,
    pane_sizes: &Query<&PaneSize>,
    stacks: &Query<Entity, With<Stack>>,
    nodes: &mut Query<&mut Node, With<Pane>>,
    commands: &mut Commands,
) {
    let sibling_children: Vec<Entity> = panes
        .children(sibling)
        .map(|children| children.iter().collect())
        .unwrap_or_default();
    for &child in &sibling_children {
        commands.entity(child).insert(ChildOf(parent));
    }

    let new_active_pane;
    if splits.contains(sibling) {
        let direction = splits
            .get(sibling)
            .map(|split| split.direction)
            .unwrap_or_default();
        new_active_pane = panes.first_leaf(sibling);
        commands.entity(sibling).remove::<ChildOf>();
        commands.entity(sibling).despawn();
        commands.entity(parent).insert(PaneSplit { direction });
        if let Ok(mut node) = nodes.get_mut(parent) {
            node.flex_direction = direction.flex_direction();
            let gaps = direction.gaps(crate::event::PANE_GAP_PX);
            node.column_gap = gaps.column_gap;
            node.row_gap = gaps.row_gap;
        }
    } else {
        new_active_pane = parent;
        let flex_grow = pane_sizes
            .get(parent)
            .map(|size| size.flex_grow)
            .unwrap_or(1.0);
        commands.entity(parent).remove::<PaneSplit>();
        commands.entity(parent).insert(Node {
            flex_grow,
            flex_basis: Val::Px(0.0),
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Stretch,
            ..default()
        });
        commands.entity(sibling).despawn();
    }

    commands.entity(active).despawn();
    commands
        .entity(new_active_pane)
        .insert(LastActivatedAt::now());
    let active_stack = focus
        .stack(new_active_pane)
        .or_else(|| pane_stacks.first(new_active_pane))
        .or_else(|| {
            sibling_children
                .iter()
                .copied()
                .find(|&entity| stacks.contains(entity))
        });
    if let Some(stack) = active_stack {
        commands.entity(stack).insert(LastActivatedAt::now());
    }
}

fn pane_has_close_confirmation(
    pane: Entity,
    pane_children: &Query<&Children, With<Pane>>,
    all_children: &Query<&Children>,
    close_required: &Query<(), With<CloseRequiresConfirmation>>,
) -> bool {
    let Ok(stacks) = pane_children.get(pane) else {
        return false;
    };
    let mut pending: Vec<Entity> = stacks.iter().collect();
    while let Some(entity) = pending.pop() {
        if close_required.contains(entity) {
            return true;
        }
        if let Ok(descendants) = all_children.get(entity) {
            pending.extend(descendants.iter());
        }
    }
    false
}

fn poll_dialogs(
    dialogs: Query<(
        Entity,
        &CloseDialogOperation,
        Option<&MessageDialogResult>,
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

fn process_force_closes(
    pending: Query<Entity, (With<ForcePaneClose>, With<Pane>)>,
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
    mut results: MessageReader<CloseDialogResult>,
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
    pending_panes: Query<Entity, (With<PendingPaneClose>, With<Pane>)>,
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
        MessageDialogRequest::new(
            "Close terminal?",
            "A process is still running in this terminal. Close anyway?",
        )
        .buttons(DialogButtons::YesNo),
    ));
}

#[cfg(test)]
mod tests;
