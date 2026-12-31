use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_ecs::page::CloseItemRequest;
use vmux_ecs::{Active, LastActivatedAt};
use vmux_manifest::command::CommandMessagePlugin;

use crate::hosted_page::StackSurface;
use crate::pane::{PaneHierarchy, PaneSplit};
use crate::presentation::{Retiring, TimeoutDisposition, Transition};
use crate::space::FocusedSpace;
use crate::tab::{CloseTabRequest, Tab};

use self::collapse::{CloseAmongSiblings, CollapsePaneSibling};
use self::last::{ActivateSuccessor, ReplaceLeafStack};
use super::focus::{ActiveTabParam, LayoutFocus};
use super::request::{CloseCommandRequest, CloseRequest, CloseStackReason, CloseStackRequest};
use super::{ClosePhase, CloseStackSet, Stack};

mod collapse;
mod last;

pub(super) struct ClosePlugin;

impl Plugin for ClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[CloseCommandRequest::COMMAND_MESSAGE],
        })
        .add_message::<CloseCommandRequest>()
        .add_message::<CloseRequest>()
        .add_message::<CloseStackRequest>()
        .add_message::<OrderedCloseStack>()
        .add_message::<CloseLastStackRequest>()
        .add_message::<ClosePaneStackRequest>()
        .configure_sets(
            Update,
            (CloseStep::Queue, CloseStep::Apply, CloseStep::Finalize)
                .chain()
                .after(ClosePhase)
                .in_set(CloseStackSet),
        )
        .add_systems(Update, (forward_command, close).chain().in_set(ClosePhase))
        .add_systems(
            Update,
            (queue_closes, ApplyDeferred)
                .chain()
                .in_set(CloseStep::Queue),
        )
        .add_systems(
            Update,
            (apply_closes, ApplyDeferred)
                .chain()
                .in_set(CloseStep::Apply),
        )
        .add_systems(
            Update,
            (retire_tab, collapse_or_replace)
                .chain()
                .in_set(CloseStep::Finalize),
        );
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum CloseStep {
    Queue,
    Apply,
    Finalize,
}

#[derive(Message, Clone)]
struct OrderedCloseStack {
    stack: Entity,
    reason: CloseStackReason,
    requested: Arc<HashSet<Entity>>,
}

#[derive(Message, Clone, Copy)]
struct CloseLastStackRequest {
    pane: Entity,
    stack: Entity,
    tab: Entity,
    close_tab: bool,
}

#[derive(Message, Clone, Copy)]
struct ClosePaneStackRequest {
    pane: Entity,
    stack: Entity,
    tab: Entity,
    close_tab: bool,
}

#[derive(QueryData)]
struct CloseNode {
    children: Option<&'static Children>,
    parent: Option<&'static ChildOf>,
    split: Option<&'static PaneSplit>,
    activated_at: Option<&'static LastActivatedAt>,
    is_tab: Has<Tab>,
    retiring: Has<Retiring>,
}

fn forward_command(
    mut commands: PopulatedMessageReader<CloseCommandRequest>,
    mut requests: MessageWriter<CloseRequest>,
) {
    for _ in commands.read() {
        requests.write(CloseRequest);
    }
}

fn close(
    mut reader: PopulatedMessageReader<CloseRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: FocusedSpace,
    mut requests: MessageWriter<CloseStackRequest>,
    surfaces: StackSurface,
    mut commands: Commands,
) {
    for _ in reader.read() {
        let (_, _, active_stack) = focus.resolve(active_tab_param.get());
        let Some(active_stack) = active_stack else {
            continue;
        };
        let startup =
            focus.is_only_startup_stack(active_stack, &focused_space.resolved_startup_url());
        if let Some(page) = surfaces.current(active_stack) {
            commands.queue(move |world: &mut World| {
                let request = CloseItemRequest::new(page);
                world.trigger(request.clone());
                if !request.handled.load(Ordering::Acquire) && !startup {
                    world.write_message(CloseStackRequest {
                        stack: active_stack,
                        reason: CloseStackReason::ByUser,
                    });
                }
            });
        } else if !startup {
            requests.write(CloseStackRequest {
                stack: active_stack,
                reason: CloseStackReason::ByUser,
            });
        }
    }
}

fn queue_closes(
    mut reader: PopulatedMessageReader<CloseStackRequest>,
    panes: PaneHierarchy,
    stacks: Query<(Entity, Option<&LastActivatedAt>, Has<Retiring>), With<Stack>>,
    parents: Query<&ChildOf>,
    transitions: Query<(Entity, &Transition, Has<Active>)>,
    mut ordered: MessageWriter<OrderedCloseStack>,
    mut commands: Commands,
) {
    let mut requested = HashSet::new();
    let mut requests: Vec<_> = reader
        .read()
        .filter_map(|request| requested.insert(request.stack).then_some(*request))
        .collect();
    requests.sort_by_key(|request| {
        parents.get(request.stack).ok().is_some_and(|parent| {
            panes.children(parent.parent()).and_then(|children| {
                (children.iter().filter_map(|entity| {
                    let (entity, ts, retiring) = stacks.get(entity).ok()?;
                    (!retiring).then_some((entity, *ts?))
                }))
                .max_by_key(|(_, activated_at)| activated_at.0)
                .map(|(entity, _)| entity)
            }) == Some(request.stack)
        })
    });
    let requested = Arc::new(requested);
    for request in requests {
        if stacks.get(request.stack).is_ok_and(|(_, _, r)| r) {
            continue;
        }
        let retaining = transitions
            .iter()
            .find_map(|(incoming, transition, active)| {
                if !active || incoming == request.stack {
                    return None;
                }
                let mut current = incoming;
                let mut visited = Vec::new();
                for _ in 0..32 {
                    if visited.contains(&current) {
                        break;
                    }
                    visited.push(current);
                    let Ok((_, step, _)) = transitions.get(current) else {
                        break;
                    };
                    if step.outgoing == request.stack {
                        return Some((incoming, transition.clone()));
                    }
                    current = step.outgoing;
                }
                None
            });
        if let Some((incoming, transition)) = retaining {
            commands.entity(request.stack).insert(Retiring);
            if !requested.contains(&incoming) {
                commands
                    .entity(incoming)
                    .insert(Transition::from((transition, request.stack)));
            }
            continue;
        }
        ordered.write(OrderedCloseStack {
            stack: request.stack,
            reason: request.reason,
            requested: Arc::clone(&requested),
        });
    }
}

fn apply_closes(
    mut reader: PopulatedMessageReader<OrderedCloseStack>,
    panes: PaneHierarchy,
    stacks: Query<(Entity, Option<&LastActivatedAt>, Has<Retiring>), With<Stack>>,
    nodes: Query<(Option<&ChildOf>, Has<Tab>, Has<Retiring>)>,
    transitions: Query<&Transition>,
    mut last_requests: MessageWriter<CloseLastStackRequest>,
    mut commands: Commands,
) {
    let mut closed = HashSet::new();
    for request in reader.read() {
        let mut cursor = request.stack;
        let mut tab = None;
        while let Ok((parent, is_tab, retiring)) = nodes.get(cursor) {
            if is_tab && !retiring {
                tab = Some(cursor);
                break;
            }
            let Some(parent) = parent else {
                break;
            };
            cursor = parent.parent();
        }
        if let Some(tab) = tab
            && let Ok((Some(pane_parent), _, _)) = nodes.get(request.stack)
            && let pane = pane_parent.get()
            && let Some(children) = panes.children(pane)
        {
            let was_active = (children.iter().filter_map(|entity| {
                let (entity, ts, retiring) = stacks.get(entity).ok()?;
                (!retiring).then_some((entity, *ts?))
            }))
            .max_by_key(|(_, activated_at)| activated_at.0)
            .map(|(entity, _)| entity)
                == Some(request.stack);
            let mut canceled = false;
            if request.reason != CloseStackReason::ResetPane && was_active {
                let mut current = request.stack;
                let mut retained = None;
                let mut visited = Vec::new();
                for _ in 0..32 {
                    if visited.contains(&current) {
                        break;
                    }
                    visited.push(current);
                    let Ok(transition) = transitions.get(current) else {
                        break;
                    };
                    retained = Some(transition.outgoing);
                    current = transition.outgoing;
                }
                let cancelable = transitions.get(request.stack).is_ok_and(|t| {
                    t.retire.is_empty()
                        && t.reset_tab.is_none()
                        && t.timeout == TimeoutDisposition::Rollback
                });
                if let Some(visible) = retained
                    && visible != request.stack
                    && !request.requested.contains(&visible)
                    && !closed.contains(&visible)
                    && !stacks.get(visible).is_ok_and(|(_, _, r)| r)
                    && cancelable
                {
                    commands
                        .entity(visible)
                        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
                    commands.entity(request.stack).try_despawn();
                    canceled = true;
                }
            }
            if !canceled {
                let stacks_in_pane: Vec<Entity> = children
                    .iter()
                    .filter(|&e| stacks.get(e).is_ok_and(|(_, _, r)| !r) && !closed.contains(&e))
                    .collect();
                if request.reason == CloseStackReason::ResetPane {
                    last_requests.write(CloseLastStackRequest {
                        pane,
                        stack: request.stack,
                        tab,
                        close_tab: false,
                    });
                } else if stacks_in_pane.len() <= 1 {
                    if request.reason != CloseStackReason::Tidying {
                        last_requests.write(CloseLastStackRequest {
                            pane,
                            stack: request.stack,
                            tab,
                            close_tab: true,
                        });
                    }
                } else if !was_active {
                    commands.entity(request.stack).try_despawn();
                } else {
                    commands.queue(ActivateSuccessor {
                        stack: request.stack,
                        stacks_in_pane,
                    });
                }
            }
        }
        closed.insert(request.stack);
    }
}

fn retire_tab(
    mut reader: PopulatedMessageReader<CloseLastStackRequest>,
    stacks: Query<Has<Retiring>, With<Stack>>,
    nodes: Query<CloseNode>,
    mut forward: MessageWriter<ClosePaneStackRequest>,
    mut commands: Commands,
) {
    let mut closed = HashSet::new();
    for target in reader.read().copied() {
        let mut closes_tab = false;
        if target.close_tab {
            let mut has_other_stack = false;
            let mut pending = vec![target.tab];
            while let Some(entity) = pending.pop() {
                if stacks.get(entity).is_ok_and(|r| !r)
                    && entity != target.stack
                    && !closed.contains(&entity)
                {
                    has_other_stack = true;
                    break;
                }
                if let Ok(node) = nodes.get(entity)
                    && let Some(children) = node.children
                {
                    pending.extend(children.iter());
                }
            }
            if !has_other_stack
                && let Ok(tab_node) = nodes.get(target.tab)
                && let Some(parent) = tab_node.parent
                && let Ok(parent_node) = nodes.get(parent.parent())
                && let Some(siblings) = parent_node.children
                && siblings
                    .iter()
                    .filter(|e| nodes.get(*e).is_ok_and(|n| n.is_tab && !n.retiring))
                    .count()
                    > 1
            {
                commands.write_message(CloseTabRequest { tab: target.tab });
                closes_tab = true;
            }
        }
        if !closes_tab {
            forward.write(ClosePaneStackRequest {
                pane: target.pane,
                stack: target.stack,
                tab: target.tab,
                close_tab: target.close_tab,
            });
        }
        closed.insert(target.stack);
    }
}

fn collapse_or_replace(
    mut reader: PopulatedMessageReader<ClosePaneStackRequest>,
    panes: PaneHierarchy,
    stacks: Query<(Entity, Option<&LastActivatedAt>, Has<Retiring>), With<Stack>>,
    nodes: Query<CloseNode>,
    mut commands: Commands,
) {
    let mut closed = HashSet::new();
    let mut closed_panes = HashSet::new();
    let mut collapsed_splits = HashSet::new();
    for target in reader.read().copied() {
        let split_parent = nodes
            .get(target.pane)
            .ok()
            .and_then(|n| n.parent)
            .map(Relationship::get)
            .filter(|p| nodes.get(*p).is_ok_and(|n| n.split.is_some()));
        let leaf = match split_parent {
            Some(p) if collapsed_splits.contains(&p) || closed_panes.contains(&target.pane) => {
                Some(p)
            }
            None => Some(target.pane),
            Some(_) => None,
        };
        if let Some(leaf) = leaf {
            let retire_siblings = if !target.close_tab {
                panes
                    .children(target.pane)
                    .into_iter()
                    .flat_map(|c| c.iter())
                    .filter(|&s| s != target.stack && stacks.contains(s))
                    .collect()
            } else {
                Vec::new()
            };
            commands.queue(ReplaceLeafStack {
                leaf,
                stack: target.stack,
                tab: target.tab,
                retire_siblings,
            });
            closed.insert(target.stack);
            continue;
        }
        let Some(parent) = split_parent else {
            closed.insert(target.stack);
            continue;
        };
        commands.entity(target.stack).try_despawn();
        let Some(siblings) = panes.children(parent) else {
            closed.insert(target.stack);
            continue;
        };
        let pane_siblings: Vec<Entity> = siblings
            .iter()
            .filter(|&e| {
                e != target.pane
                    && !closed_panes.contains(&e)
                    && (panes.is_leaf(e) || nodes.get(e).is_ok_and(|n| n.split.is_some()))
            })
            .collect();
        if pane_siblings.len() >= 2 {
            closed_panes.insert(target.pane);
            let newest = pane_siblings
                .iter()
                .copied()
                .max_by_key(|&e| {
                    nodes
                        .get(e)
                        .ok()
                        .and_then(|n| n.activated_at)
                        .map_or(0, |t| t.0)
                })
                .unwrap_or(pane_siblings[0]);
            commands.queue(CloseAmongSiblings {
                pane: target.pane,
                next_leaf: panes.first_leaf(newest),
                closed: closed.clone(),
            });
        } else if let Some(sibling) = pane_siblings.into_iter().next() {
            closed_panes.insert(target.pane);
            closed_panes.insert(sibling);
            collapsed_splits.insert(parent);
            let split_direction = nodes
                .get(sibling)
                .ok()
                .and_then(|n| n.split)
                .map(|s| s.direction);
            let new_active = split_direction.map_or(parent, |_| panes.first_leaf(sibling));
            commands.queue(CollapsePaneSibling {
                pane: target.pane,
                parent,
                sibling,
                split_direction,
                new_active,
                closed: closed.clone(),
            });
        }
        closed.insert(target.stack);
    }
}
