use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::{Commands, SystemParam};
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

#[derive(SystemParam)]
struct PaneCloseGuard<'w, 's> {
    all_children: Query<'w, 's, &'static Children>,
    pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    close_required: Query<'w, 's, (), With<CloseRequiresConfirmation>>,
}

impl PaneCloseGuard<'_, '_> {
    fn requires_confirmation(&self, pane: Entity) -> bool {
        let Ok(stacks) = self.pane_children.get(pane) else {
            return false;
        };
        let mut pending: Vec<Entity> = stacks.iter().collect();
        while let Some(entity) = pending.pop() {
            if self.close_required.contains(entity) {
                return true;
            }
            if let Ok(descendants) = self.all_children.get(entity) {
                pending.extend(descendants.iter());
            }
        }
        false
    }
}

#[derive(SystemParam)]
struct PaneCollapser<'w, 's> {
    panes: PaneHierarchy<'w, 's>,
    focus: LayoutFocus<'w, 's>,
    splits: Query<'w, 's, &'static PaneSplit>,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    stacks: Query<'w, 's, Entity, With<Stack>>,
    nodes: Query<'w, 's, &'static mut Node, With<Pane>>,
    commands: Commands<'w, 's>,
}

impl PaneCollapser<'_, '_> {
    fn first_stack(&self, pane: Entity) -> Option<Entity> {
        self.panes
            .children(pane)?
            .iter()
            .find(|&entity| self.stacks.contains(entity))
    }

    fn collapse_single_sibling(&mut self, active: Entity, parent: Entity, sibling: Entity) {
        let sibling_children: Vec<Entity> = self
            .panes
            .children(sibling)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for &child in &sibling_children {
            self.commands.entity(child).insert(ChildOf(parent));
        }

        let new_active_pane;
        let preferred_stack;
        if self.splits.contains(sibling) {
            let direction = self
                .splits
                .get(sibling)
                .map(|split| split.direction)
                .unwrap_or_default();
            new_active_pane = self.panes.first_leaf(sibling);
            preferred_stack = None;
            self.commands.entity(sibling).remove::<ChildOf>();
            self.commands.entity(sibling).despawn();
            self.commands.entity(parent).insert(PaneSplit { direction });
            if let Ok(mut node) = self.nodes.get_mut(parent) {
                node.flex_direction = Direction::from(direction);
                let _ = crate::pane::PaneSplitGapsApplied::from((
                    direction,
                    &mut *node,
                    crate::event::PANE_GAP_PX,
                ));
            }
        } else {
            new_active_pane = parent;
            preferred_stack = self
                .focus
                .stack(sibling)
                .or_else(|| self.first_stack(sibling));
            let flex_grow = self
                .pane_sizes
                .get(parent)
                .map(|size| size.flex_grow)
                .unwrap_or(1.0);
            self.commands.entity(parent).remove::<PaneSplit>();
            self.commands.entity(parent).insert(Node {
                flex_grow,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            });
            self.commands.entity(sibling).despawn();
        }

        self.commands.entity(active).despawn();
        let active_stack = preferred_stack
            .or_else(|| self.focus.stack(new_active_pane))
            .or_else(|| self.first_stack(new_active_pane))
            .or_else(|| {
                sibling_children
                    .iter()
                    .copied()
                    .find(|&entity| self.stacks.contains(entity))
            });
        self.commands.trigger(vmux_ecs::ActivateRequest {
            entity: active_stack.unwrap_or(new_active_pane),
        });
    }
}

fn request(
    mut reader: PopulatedMessageReader<CloseRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    guard: PaneCloseGuard,
    pending: Query<(), With<PendingPaneClose>>,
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
        let needs_confirmation = guard.requires_confirmation(active);
        if needs_confirmation {
            let dialog_open = dialogs.iter().any(|dialog| dialog.target == active);
            if !pending.contains(active) && !dialog_open {
                commands.entity(active).insert(PendingPaneClose);
            }
            continue;
        }

        requests.write(PaneCloseRequest(active));
    }
}

fn close(
    mut requests: PopulatedMessageReader<PaneCloseRequest>,
    mut collapser: PaneCollapser,
    pane_times: Query<(Entity, &LastActivatedAt), With<Pane>>,
    child_of: Query<&ChildOf>,
    focused_space: crate::space::FocusedSpace,
    mut stack_close_requests: MessageWriter<CloseStackRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
) {
    let mut closed = HashSet::new();
    let mut collapsed_splits = HashSet::new();
    for request in requests.read() {
        let active = request.0;
        if closed.contains(&active) {
            continue;
        }
        let Ok(parent) = child_of.get(active).map(Relationship::get) else {
            continue;
        };
        if collapsed_splits.contains(&parent) || closed.contains(&parent) {
            continue;
        }
        if !collapser.splits.contains(parent) {
            closed.insert(active);
            if let Some(current) = collapser
                .focus
                .stack(active)
                .or_else(|| collapser.first_stack(active))
            {
                stack_close_requests.write(CloseStackRequest {
                    stack: current,
                    reason: CloseStackReason::ResetPane,
                });
                continue;
            }
            let stack = collapser
                .commands
                .spawn((
                    StackBundle::default(),
                    LastActivatedAt::now(),
                    ChildOf(active),
                ))
                .id();
            collapser
                .commands
                .entity(active)
                .insert(LastActivatedAt::now());
            page_open_requests.write(PageOpenRequest {
                target: PageOpenTarget::Stack(stack),
                url: focused_space.resolved_startup_url(),
                request_id: None,
            });
            continue;
        }

        let Some(children) = collapser.panes.children(parent) else {
            continue;
        };
        let siblings: Vec<Entity> = children
            .iter()
            .filter(|&entity| {
                entity != active
                    && !closed.contains(&entity)
                    && (collapser.panes.is_leaf(entity) || collapser.splits.contains(entity))
            })
            .collect();

        if siblings.len() >= 2 {
            closed.insert(active);
            collapser.commands.entity(active).despawn();
            let newest = siblings
                .iter()
                .copied()
                .max_by_key(|&entity| pane_times.get(entity).map(|(_, time)| time.0).unwrap_or(0))
                .unwrap_or(siblings[0]);
            let leaf = collapser.panes.first_leaf(newest);
            let target = collapser
                .focus
                .stack(leaf)
                .or_else(|| collapser.first_stack(leaf))
                .unwrap_or(leaf);
            collapser
                .commands
                .trigger(vmux_ecs::ActivateRequest { entity: target });
            continue;
        }

        let Some(sibling) = siblings.into_iter().next() else {
            continue;
        };
        closed.insert(active);
        closed.insert(sibling);
        collapsed_splits.insert(parent);
        collapser.collapse_single_sibling(active, parent, sibling);
    }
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
        MessageDialogSpec::new(
            "Close terminal?",
            "A process is still running in this terminal. Close anyway?",
        )
        .buttons(DialogButtons::YesNo),
    ));
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests;
