use std::collections::HashSet;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::{Commands, SystemParam};
use vmux_ecs::page::CloseItemRequest;
use vmux_ecs::{Active, LastActivatedAt, LastActivatedAtOps};
use vmux_feature::command::CommandMessagePlugin;

use crate::hosted_page::StackSurface;
use crate::pane::{PaneHierarchy, PaneSplit};
use crate::presentation::{Retiring, TimeoutDisposition, Transition};
use crate::space::FocusedSpace;
use crate::tab::{CloseTabRequest, Tab};

use self::collapse::PaneSiblingCollapser;
use self::last::{LastStackTarget, LeafStackReplacer};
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
        .add_systems(Update, (forward_command, close).chain().in_set(ClosePhase))
        .add_systems(
            Update,
            drain_pending.after(ClosePhase).in_set(CloseStackSet),
        );
    }
}

fn forward_command(
    mut commands: PopulatedMessageReader<CloseCommandRequest>,
    mut requests: MessageWriter<CloseRequest>,
) {
    for _ in commands.read() {
        requests.write(CloseRequest);
    }
}

#[derive(SystemParam)]
struct StackCloser<'w, 's> {
    all_children: Query<'w, 's, &'static Children>,
    panes: PaneHierarchy<'w, 's>,
    stack_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Stack>>,
    stacks: Query<'w, 's, Entity, With<Stack>>,
    tabs: Query<'w, 's, &'static Tab, Without<Retiring>>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    transitions: Query<'w, 's, (Entity, &'static Transition, Has<Active>)>,
    child_of: Query<'w, 's, &'static ChildOf>,
    splits: Query<'w, 's, &'static PaneSplit>,
    close_tab_requests: MessageWriter<'w, CloseTabRequest>,
}

impl StackCloser<'_, '_> {
    fn retaining(&self, candidate: Entity) -> Option<(Entity, Transition)> {
        for (incoming, transition, active) in &self.transitions {
            if !active || incoming == candidate {
                continue;
            }
            let mut current = incoming;
            let mut visited = Vec::new();
            for _ in 0..32 {
                if visited.contains(&current) {
                    break;
                }
                visited.push(current);
                let Ok((_, step, _)) = self.transitions.get(current) else {
                    break;
                };
                if step.outgoing == candidate {
                    return Some((incoming, transition.clone()));
                }
                current = step.outgoing;
            }
        }
        None
    }

    fn tab(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    fn active_stack(&self, pane: Entity) -> Option<Entity> {
        self.panes.children(pane).and_then(|children| {
            LastActivatedAtOps::latest(
                children
                    .iter()
                    .filter(|entity| !self.retiring.contains(*entity))
                    .filter_map(|entity| self.stack_ts.get(entity).ok())
                    .map(|(entity, activated_at)| (entity, *activated_at)),
            )
        })
    }

    fn first_stack_to_activate(&self, pane: Entity) -> Option<Entity> {
        self.active_stack(pane).or_else(|| {
            self.panes
                .children(pane)?
                .iter()
                .find(|&entity| self.stacks.contains(entity))
        })
    }

    fn tree_contains_stack_other_than(
        &self,
        root: Entity,
        ignored_stack: Entity,
        closed: &HashSet<Entity>,
    ) -> bool {
        let mut pending = vec![root];
        while let Some(entity) = pending.pop() {
            if self.stacks.contains(entity)
                && entity != ignored_stack
                && !closed.contains(&entity)
                && !self.retiring.contains(entity)
            {
                return true;
            }
            if let Ok(children) = self.all_children.get(entity) {
                pending.extend(children.iter());
            }
        }
        false
    }

    fn closes_tab(&mut self, tab: Entity, stack: Entity, closed: &HashSet<Entity>) -> bool {
        if self.tree_contains_stack_other_than(tab, stack, closed) {
            return false;
        }
        let Ok(parent) = self.child_of.get(tab) else {
            return false;
        };
        let Ok(siblings) = self.all_children.get(parent.parent()) else {
            return false;
        };
        if siblings
            .iter()
            .filter(|entity| self.tabs.contains(*entity))
            .count()
            <= 1
        {
            return false;
        }
        self.close_tab_requests.write(CloseTabRequest { tab });
        true
    }
}

#[derive(SystemParam)]
struct StackSuccessor<'w, 's> {
    stack_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Stack>>,
    transitions: Query<'w, 's, &'static Transition>,
    commands: Commands<'w, 's>,
}

impl StackSuccessor<'_, '_> {
    fn retained(&self, selected: Entity) -> Option<Entity> {
        let mut current = selected;
        let mut retained = None;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                break;
            }
            visited.push(current);
            let Ok(transition) = self.transitions.get(current) else {
                break;
            };
            retained = Some(transition.outgoing);
            current = transition.outgoing;
        }
        retained
    }

    fn try_cancel(
        &mut self,
        request: CloseStackRequest,
        was_active: bool,
        requested: &HashSet<Entity>,
        closed: &HashSet<Entity>,
    ) -> bool {
        if request.reason == CloseStackReason::ResetPane || !was_active {
            return false;
        }
        let Some(visible) = self.retained(request.stack) else {
            return false;
        };
        let cancelable = self.transitions.get(request.stack).is_ok_and(|t| {
            t.retire.is_empty()
                && t.reset_tab.is_none()
                && t.timeout == TimeoutDisposition::Rollback
        });
        if visible == request.stack
            || requested.contains(&visible)
            || closed.contains(&visible)
            || !cancelable
        {
            return false;
        }
        if let Ok(transition) = self.transitions.get(request.stack) {
            for entity in &transition.retire {
                self.commands.entity(*entity).try_remove::<Retiring>();
            }
        }
        self.commands.entity(visible).insert(LastActivatedAt::now());
        self.commands.entity(request.stack).try_despawn();
        true
    }

    fn activate(&mut self, stack: Entity, stacks_in_pane: &[Entity]) {
        let Some(successor) = LastActivatedAtOps::latest(
            stacks_in_pane
                .iter()
                .filter(|&&entity| entity != stack)
                .filter_map(|&entity| self.stack_ts.get(entity).ok())
                .map(|(entity, activated_at)| (entity, *activated_at)),
        ) else {
            return;
        };
        let pending = self.transitions.get(stack).ok();
        let visible = self.retained(stack).unwrap_or(stack);
        if successor == visible {
            if let Some(pending) = pending {
                for entity in &pending.retire {
                    self.commands.entity(*entity).try_remove::<Retiring>();
                }
            }
            self.commands
                .entity(successor)
                .insert(LastActivatedAt::now());
            self.commands.entity(stack).try_despawn();
            return;
        }
        self.commands.entity(stack).insert(Retiring);
        self.commands.entity(successor).insert((
            LastActivatedAt::now(),
            Transition::from((visible, stack, pending)),
        ));
    }
}

#[derive(SystemParam)]
struct StackCloseRunner<'w, 's> {
    successor: StackSuccessor<'w, 's>,
    collapser: PaneSiblingCollapser<'w, 's>,
    replacer: LeafStackReplacer<'w, 's>,
    commands: Commands<'w, 's>,
}

impl StackCloseRunner<'_, '_> {
    fn close_last(
        &mut self,
        target: LastStackTarget,
        closed: &HashSet<Entity>,
        closed_panes: &mut HashSet<Entity>,
        collapsed_splits: &mut HashSet<Entity>,
        closer: &mut StackCloser,
    ) {
        if target.close_tab && closer.closes_tab(target.tab, target.stack, closed) {
            return;
        }
        let split_parent = closer
            .child_of
            .get(target.pane)
            .map(Relationship::get)
            .ok()
            .filter(|parent| closer.splits.contains(*parent));
        let leaf = match split_parent {
            Some(parent)
                if collapsed_splits.contains(&parent) || closed_panes.contains(&target.pane) =>
            {
                Some(parent)
            }
            None => Some(target.pane),
            Some(_) => None,
        };
        if let Some(leaf) = leaf {
            self.replacer
                .replace(leaf, target, closer, &mut self.commands);
            return;
        }
        let Some(parent) = split_parent else {
            return;
        };
        self.commands.entity(target.stack).try_despawn();
        let Some(siblings) = closer.panes.children(parent) else {
            return;
        };
        let pane_siblings: Vec<Entity> = siblings
            .iter()
            .filter(|&entity| {
                entity != target.pane
                    && !closed_panes.contains(&entity)
                    && (closer.panes.is_leaf(entity) || closer.splits.contains(entity))
            })
            .collect();
        if pane_siblings.len() >= 2 {
            self.collapser.close_among_siblings(
                target.pane,
                &pane_siblings,
                closed,
                closed_panes,
                closer,
                &mut self.commands,
            );
            return;
        }
        let Some(sibling) = pane_siblings.into_iter().next() else {
            return;
        };
        closed_panes.insert(target.pane);
        closed_panes.insert(sibling);
        collapsed_splits.insert(parent);
        self.collapser.collapse(
            target.pane,
            parent,
            sibling,
            closer,
            closed,
            &mut self.commands,
        );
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

fn drain_pending(
    mut reader: PopulatedMessageReader<CloseStackRequest>,
    mut closer: StackCloser,
    mut runner: StackCloseRunner,
) {
    let mut requested = HashSet::new();
    let mut requests = reader
        .read()
        .filter_map(|request| requested.insert(request.stack).then_some(*request))
        .collect::<Vec<_>>();
    requests.sort_by_key(|request| {
        closer
            .child_of
            .get(request.stack)
            .ok()
            .is_some_and(|parent| closer.active_stack(parent.parent()) == Some(request.stack))
    });
    let mut closed = HashSet::new();
    let mut closed_panes = HashSet::new();
    let mut collapsed_splits = HashSet::new();
    for request in requests {
        if !closer.retiring.contains(request.stack) {
            if let Some((incoming, transition)) = closer.retaining(request.stack) {
                runner.commands.entity(request.stack).insert(Retiring);
                if !requested.contains(&incoming) {
                    runner
                        .commands
                        .entity(incoming)
                        .insert(Transition::from((transition, request.stack)));
                }
            } else if let Some(tab) = closer.tab(request.stack)
                && let Ok(pane) = closer.child_of.get(request.stack).map(Relationship::get)
                && let Some(children) = closer.panes.children(pane)
            {
                let was_active = closer.active_stack(pane) == Some(request.stack);
                if !runner
                    .successor
                    .try_cancel(request, was_active, &requested, &closed)
                {
                    let stacks_in_pane: Vec<Entity> = children
                        .iter()
                        .filter(|&entity| {
                            closer.stacks.contains(entity)
                                && !closer.retiring.contains(entity)
                                && !closed.contains(&entity)
                        })
                        .collect();
                    if request.reason == CloseStackReason::ResetPane {
                        let target = LastStackTarget {
                            pane,
                            stack: request.stack,
                            tab,
                            close_tab: false,
                        };
                        runner.close_last(
                            target,
                            &closed,
                            &mut closed_panes,
                            &mut collapsed_splits,
                            &mut closer,
                        );
                    } else if stacks_in_pane.len() <= 1 {
                        if request.reason != CloseStackReason::Tidying {
                            let target = LastStackTarget {
                                pane,
                                stack: request.stack,
                                tab,
                                close_tab: true,
                            };
                            runner.close_last(
                                target,
                                &closed,
                                &mut closed_panes,
                                &mut collapsed_splits,
                                &mut closer,
                            );
                        }
                    } else if !was_active {
                        runner.commands.entity(request.stack).try_despawn();
                    } else {
                        runner.successor.activate(request.stack, &stacks_in_pane);
                    }
                }
            }
        }
        closed.insert(request.stack);
    }
}
