use std::collections::HashSet;

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::page::CloseItemRequest;
use vmux_ecs::{LastActivatedAt, LastActivatedAtOps};

use crate::hosted_page::StackSurface;
use crate::pane::{PaneHierarchy, PaneSplit, PaneStacks};
use crate::presentation::{Projection, Retiring, Transition};
use crate::space::FocusedSpace;
use crate::tab::{CloseTabRequest, Tab};

use self::last::{LastStackCloser, LastStackTarget};
use super::focus::{ActiveTabParam, LayoutFocus};
use super::request::{CloseCommandRequest, CloseRequest, CloseStackReason, CloseStackRequest};
use super::{ClosePhase, CloseStackSet, Stack};

mod collapse;
mod last;

pub(super) struct ClosePlugin;

impl Plugin for ClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_feature::command::CommandMessagePlugin {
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
    mut commands: MessageReader<CloseCommandRequest>,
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
    transitions: Query<'w, 's, &'static Transition>,
    presentation: Projection<'w, 's>,
    pane_stacks: PaneStacks<'w, 's>,
    child_of: Query<'w, 's, &'static ChildOf>,
    splits: Query<'w, 's, &'static PaneSplit>,
    close_tab_requests: MessageWriter<'w, CloseTabRequest>,
}

impl StackCloser<'_, '_> {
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
        self.active_stack(pane)
            .or_else(|| self.pane_stacks.first(pane))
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
    presentation: Projection<'w, 's>,
}

impl StackSuccessor<'_, '_> {
    fn try_cancel(
        &self,
        request: CloseStackRequest,
        was_active: bool,
        requested: &HashSet<Entity>,
        batch: &CloseBatch,
        commands: &mut Commands,
    ) -> bool {
        if request.reason == CloseStackReason::ResetPane || !was_active {
            return false;
        }
        let Some(visible) = self.presentation.retained(request.stack) else {
            return false;
        };
        if visible == request.stack
            || requested.contains(&visible)
            || batch.closed.contains(&visible)
            || !self.presentation.cancelable(request.stack)
        {
            return false;
        }
        if let Ok(transition) = self.transitions.get(request.stack) {
            for entity in &transition.retire {
                commands.entity(*entity).try_remove::<Retiring>();
            }
        }
        commands.entity(visible).insert(LastActivatedAt::now());
        commands.entity(request.stack).try_despawn();
        true
    }

    fn activate(&self, stack: Entity, stacks_in_pane: &[Entity], commands: &mut Commands) {
        let successor = LastActivatedAtOps::latest(
            stacks_in_pane
                .iter()
                .filter(|&&entity| entity != stack)
                .filter_map(|&entity| self.stack_ts.get(entity).ok())
                .map(|(entity, activated_at)| (entity, *activated_at)),
        );
        let Some(successor) = successor else {
            return;
        };
        let pending = self.transitions.get(stack).ok();
        let visible = self.presentation.retained(stack).unwrap_or(stack);
        if successor == visible {
            if let Some(pending) = pending {
                for entity in &pending.retire {
                    commands.entity(*entity).try_remove::<Retiring>();
                }
            }
            commands.entity(successor).insert(LastActivatedAt::now());
            commands.entity(stack).try_despawn();
            return;
        }
        commands.entity(stack).insert(Retiring);
        commands.entity(successor).insert((
            LastActivatedAt::now(),
            Transition::retiring(visible, stack, pending),
        ));
    }
}

#[derive(Default)]
struct CloseBatch {
    closed: HashSet<Entity>,
    closed_panes: HashSet<Entity>,
    collapsed_splits: HashSet<Entity>,
}

#[derive(SystemParam)]
struct StackCloseRunner<'w, 's> {
    successor: StackSuccessor<'w, 's>,
    last: LastStackCloser<'w, 's>,
    commands: Commands<'w, 's>,
}

impl StackCloseRunner<'_, '_> {
    fn run(
        &mut self,
        request: CloseStackRequest,
        requested: &HashSet<Entity>,
        batch: &mut CloseBatch,
        closer: &mut StackCloser,
    ) {
        if closer.retiring.contains(request.stack) {
            return;
        }
        if let Some((incoming, transition)) = closer.presentation.retaining(request.stack) {
            self.commands.entity(request.stack).insert(Retiring);
            if !requested.contains(&incoming) {
                self.commands
                    .entity(incoming)
                    .insert(transition.with_retired(request.stack));
            }
            return;
        }
        let Some(tab) = closer.tab(request.stack) else {
            return;
        };
        let Ok(pane) = closer.child_of.get(request.stack).map(Relationship::get) else {
            return;
        };
        let Some(children) = closer.panes.children(pane) else {
            return;
        };
        let was_active = closer.active_stack(pane) == Some(request.stack);
        if self
            .successor
            .try_cancel(request, was_active, requested, batch, &mut self.commands)
        {
            return;
        }
        let stacks_in_pane: Vec<Entity> = children
            .iter()
            .filter(|&entity| {
                closer.stacks.contains(entity)
                    && !closer.retiring.contains(entity)
                    && !batch.closed.contains(&entity)
            })
            .collect();
        if request.reason == CloseStackReason::ResetPane {
            let target = LastStackTarget {
                pane,
                stack: request.stack,
                tab,
                close_tab: false,
            };
            self.last
                .close_last(target, batch, closer, &mut self.commands);
            return;
        }
        if stacks_in_pane.len() <= 1 {
            if request.reason == CloseStackReason::Tidying {
                return;
            }
            let target = LastStackTarget {
                pane,
                stack: request.stack,
                tab,
                close_tab: request.reason != CloseStackReason::ResetPane,
            };
            self.last
                .close_last(target, batch, closer, &mut self.commands);
            return;
        }
        if !was_active {
            self.commands.entity(request.stack).try_despawn();
            return;
        }
        self.successor
            .activate(request.stack, &stacks_in_pane, &mut self.commands);
    }
}

fn close(
    mut reader: MessageReader<CloseRequest>,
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
                if !request.handled.load(std::sync::atomic::Ordering::Acquire) && !startup {
                    world.write_message(CloseStackRequest::by_user(active_stack));
                }
            });
        } else if !startup {
            requests.write(CloseStackRequest::by_user(active_stack));
        }
    }
}

fn drain_pending(
    mut reader: MessageReader<CloseStackRequest>,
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
    let mut batch = CloseBatch::default();
    for request in requests {
        runner.run(request, &requested, &mut batch, &mut closer);
        batch.closed.insert(request.stack);
    }
}
