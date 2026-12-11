use std::collections::HashSet;

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::{PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::*;
use vmux_history::LastActivatedAt;

use crate::pane::{Pane, PaneHierarchy, PaneSize, PaneSplit, PaneStacks};
use crate::presentation::{Projection, Retiring, Transition};
use crate::tab::{CloseTabRequest, Tab};

use super::focus::{ActiveTabParam, LayoutFocus};
use super::request::{CloseRequest, CloseStackReason, CloseStackRequest};
use super::{ClosePhase, CloseStackSet, Stack};

pub(super) struct ClosePlugin;

impl Plugin for ClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CloseRequest>()
            .add_message::<CloseStackRequest>()
            .add_systems(Update, close.in_set(ClosePhase))
            .add_systems(
                Update,
                drain_pending.after(ClosePhase).in_set(CloseStackSet),
            );
    }
}

#[derive(SystemParam)]
struct StackCloser<'w, 's> {
    all_children: Query<'w, 's, &'static Children>,
    panes: PaneHierarchy<'w, 's>,
    pane_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
    stack_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Stack>>,
    stacks: Query<'w, 's, Entity, With<Stack>>,
    tabs: Query<'w, 's, &'static Tab, Without<Retiring>>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    transitions: Query<'w, 's, &'static Transition>,
    presentation: Projection<'w, 's>,
    pane_stacks: PaneStacks<'w, 's>,
    child_of: Query<'w, 's, &'static ChildOf>,
    splits: Query<'w, 's, &'static PaneSplit>,
    startup_urls: Query<'w, 's, &'static vmux_ecs::EffectiveStartupUrl, With<crate::space::Space>>,
    startup_page: vmux_ecs::page::StartupPageUrl<'w, 's>,
    close_tab_requests: MessageWriter<'w, CloseTabRequest>,
    page_open_requests: MessageWriter<'w, PageOpenRequest>,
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
            vmux_ecs::LastActivatedAtOps::latest(
                children
                    .iter()
                    .filter(|entity| !self.retiring.contains(*entity))
                    .filter_map(|entity| self.stack_ts.get(entity).ok())
                    .map(|(entity, activated_at)| (entity, *activated_at)),
            )
        })
    }

    fn startup_url(&self, entity: Entity) -> String {
        let mut current = entity;
        loop {
            if let Ok(url) = self.startup_urls.get(current) {
                return self.startup_page.resolve(Some(&url.0));
            }
            let Ok(parent) = self.child_of.get(current) else {
                return self.startup_page.resolve(None);
            };
            current = parent.parent();
        }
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
    fn activate(&self, stack: Entity, stacks_in_pane: &[Entity], commands: &mut Commands) {
        let successor = vmux_ecs::LastActivatedAtOps::latest(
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
                for entity in crate::presentation::TransitionOps(pending).retired() {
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

#[derive(SystemParam)]
struct PaneSiblingCollapser<'w, 's> {
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    nodes: Query<'w, 's, &'static mut Node, With<Pane>>,
}

impl PaneSiblingCollapser<'_, '_> {
    fn collapse(
        &mut self,
        pane: Entity,
        parent: Entity,
        sibling: Entity,
        closer: &StackCloser,
        closed: &HashSet<Entity>,
        commands: &mut Commands,
    ) {
        let sibling_children: Vec<Entity> = closer
            .panes
            .children(sibling)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for &child in &sibling_children {
            if !closed.contains(&child) {
                commands.entity(child).try_insert(ChildOf(parent));
            }
        }
        let new_active_pane;
        if closer.splits.contains(sibling) {
            let sibling_direction = closer
                .splits
                .get(sibling)
                .map(|split| split.direction)
                .unwrap_or_default();
            new_active_pane = closer.panes.first_leaf(sibling);
            commands.entity(sibling).remove::<ChildOf>();
            commands.entity(sibling).try_despawn();
            commands.entity(parent).insert(PaneSplit {
                direction: sibling_direction,
            });
            if let Ok(mut node) = self.nodes.get_mut(parent) {
                node.flex_direction = sibling_direction.flex_direction();
                let gaps = sibling_direction.gaps(crate::event::PANE_GAP_PX);
                node.column_gap = gaps.column_gap;
                node.row_gap = gaps.row_gap;
            }
        } else {
            new_active_pane = parent;
            let flex_grow = self
                .pane_sizes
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
            commands.entity(sibling).try_despawn();
        }
        commands.entity(pane).try_despawn();
        let next = closer
            .first_stack_to_activate(new_active_pane)
            .filter(|entity| !closed.contains(entity))
            .or_else(|| {
                sibling_children
                    .iter()
                    .copied()
                    .find(|&entity| closer.stacks.contains(entity) && !closed.contains(&entity))
            });
        commands.trigger(vmux_ecs::ActivateRequest {
            entity: next.unwrap_or(new_active_pane),
        });
    }
}

#[derive(Default)]
struct CloseBatch {
    closed: HashSet<Entity>,
    closed_panes: HashSet<Entity>,
    collapsed_splits: HashSet<Entity>,
}

#[derive(SystemParam)]
struct LastStackCloser<'w, 's> {
    collapser: PaneSiblingCollapser<'w, 's>,
}

impl LastStackCloser<'_, '_> {
    fn close_last(
        &mut self,
        pane: Entity,
        stack: Entity,
        tab: Entity,
        close_tab: bool,
        batch: &mut CloseBatch,
        closer: &mut StackCloser,
        commands: &mut Commands,
    ) {
        if close_tab && closer.closes_tab(tab, stack, &batch.closed) {
            return;
        }
        let split_parent = closer
            .child_of
            .get(pane)
            .map(Relationship::get)
            .ok()
            .filter(|parent| closer.splits.contains(*parent));
        let replacement_leaf = match split_parent {
            Some(parent)
                if batch.collapsed_splits.contains(&parent)
                    || batch.closed_panes.contains(&pane) =>
            {
                Some(parent)
            }
            None => Some(pane),
            Some(_) => None,
        };
        if let Some(leaf) = replacement_leaf {
            let visible = closer.presentation.retained(stack).unwrap_or(stack);
            let pending = closer.transitions.get(stack).ok();
            commands.entity(stack).insert(Retiring);
            commands
                .entity(tab)
                .remove::<crate::page_context::PendingWorkspaceSelection>();
            let mut transition = Transition::retiring(visible, stack, pending);
            if !close_tab && let Some(children) = closer.panes.children(pane) {
                for sibling in children.iter() {
                    if sibling != stack && closer.stacks.contains(sibling) {
                        commands.entity(sibling).insert(Retiring);
                        crate::presentation::TransitionMut(&mut transition).retire(sibling);
                    }
                }
            }
            let replacement = commands
                .spawn((
                    Stack::bundle(),
                    LastActivatedAt::now(),
                    transition,
                    ChildOf(leaf),
                ))
                .id();
            closer.page_open_requests.write(PageOpenRequest {
                target: PageOpenTarget::Stack(replacement),
                url: closer.startup_url(stack),
                request_id: None,
            });
            return;
        }
        let Some(parent) = split_parent else { return };
        commands.entity(stack).try_despawn();
        let Some(siblings) = closer.panes.children(parent) else {
            return;
        };
        let pane_siblings: Vec<Entity> = siblings
            .iter()
            .filter(|&e| {
                e != pane
                    && !batch.closed_panes.contains(&e)
                    && (closer.panes.is_leaf(e) || closer.splits.contains(e))
            })
            .collect();
        if pane_siblings.len() >= 2 {
            batch.closed_panes.insert(pane);
            commands.entity(pane).try_despawn();
            let newest = pane_siblings
                .iter()
                .copied()
                .max_by_key(|&e| closer.pane_ts.get(e).map(|(_, t)| t.0).unwrap_or(0))
                .unwrap_or(pane_siblings[0]);
            let leaf = closer.panes.first_leaf(newest);
            let target = closer
                .first_stack_to_activate(leaf)
                .filter(|e| !batch.closed.contains(e))
                .unwrap_or(leaf);
            commands.trigger(vmux_ecs::ActivateRequest { entity: target });
            return;
        }
        let Some(sibling) = pane_siblings.into_iter().next() else {
            return;
        };
        batch.closed_panes.insert(pane);
        batch.closed_panes.insert(sibling);
        batch.collapsed_splits.insert(parent);
        self.collapser
            .collapse(pane, parent, sibling, closer, &batch.closed, commands);
    }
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
        if let Some((incoming, mut transition)) = closer.presentation.retaining(request.stack) {
            self.commands.entity(request.stack).insert(Retiring);
            if !requested.contains(&incoming) {
                crate::presentation::TransitionMut(&mut transition).retire(request.stack);
                self.commands.entity(incoming).insert(transition);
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
        if request.reason != CloseStackReason::ResetPane
            && was_active
            && let Some(visible) = closer.presentation.retained(request.stack)
            && visible != request.stack
            && !requested.contains(&visible)
            && !batch.closed.contains(&visible)
            && closer
                .transitions
                .get(request.stack)
                .is_ok_and(|transition| crate::presentation::TransitionOps(transition).cancelable())
        {
            if let Ok(transition) = closer.transitions.get(request.stack) {
                for entity in crate::presentation::TransitionOps(transition).retired() {
                    self.commands.entity(*entity).try_remove::<Retiring>();
                }
            }
            self.commands.entity(visible).insert(LastActivatedAt::now());
            self.commands.entity(request.stack).try_despawn();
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
            self.last.close_last(
                pane,
                request.stack,
                tab,
                false,
                batch,
                closer,
                &mut self.commands,
            );
            return;
        }
        if stacks_in_pane.len() <= 1 {
            if request.reason == CloseStackReason::Tidying {
                return;
            }
            self.last.close_last(
                pane,
                request.stack,
                tab,
                request.reason != CloseStackReason::ResetPane,
                batch,
                closer,
                &mut self.commands,
            );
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
    focused_space: crate::space::FocusedSpace,
    mut requests: MessageWriter<CloseStackRequest>,
    surfaces: crate::hosted_page::StackSurface,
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
                let request = vmux_ecs::page::CloseItemRequest::new(page);
                world.trigger(request.clone());
                if !vmux_ecs::page::CloseItemRequestOps(&request).handled() && !startup {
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
