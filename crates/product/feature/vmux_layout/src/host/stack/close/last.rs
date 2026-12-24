use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::page::{PageManifest, ResolvedStartupPageUrl, StartupPage};
use vmux_ecs::{
    ActivateRequest, EffectiveStartupUrl, LastActivatedAt, PageOpenRequest, PageOpenTarget,
};

use crate::page_context::PendingWorkspaceSelection;
use crate::pane::Pane;
use crate::presentation::{Retiring, Transition};
use crate::space::Space;

use super::collapse::PaneSiblingCollapser;
use super::{CloseBatch, Stack, StackCloser};

#[derive(Clone, Copy)]
pub(super) struct LastStackTarget {
    pub(super) pane: Entity,
    pub(super) stack: Entity,
    pub(super) tab: Entity,
    pub(super) close_tab: bool,
}

#[derive(SystemParam)]
struct LeafStackReplacer<'w, 's> {
    startup_urls: Query<'w, 's, &'static EffectiveStartupUrl, With<Space>>,
    startup_pages: Query<'w, 's, &'static PageManifest, With<StartupPage>>,
    page_open_requests: MessageWriter<'w, PageOpenRequest>,
}

impl LeafStackReplacer<'_, '_> {
    fn startup_url(&self, entity: Entity, closer: &StackCloser) -> String {
        let mut current = entity;
        let startup = self.startup_pages.single().ok();
        loop {
            if let Ok(url) = self.startup_urls.get(current) {
                return ResolvedStartupPageUrl::from((startup, Some(url.0.as_str()))).0;
            }
            let Ok(parent) = closer.child_of.get(current) else {
                return ResolvedStartupPageUrl::from((startup, None)).0;
            };
            current = parent.parent();
        }
    }

    fn replace(
        &mut self,
        leaf: Entity,
        target: LastStackTarget,
        closer: &StackCloser,
        commands: &mut Commands,
    ) {
        let visible = closer
            .presentation
            .retained(target.stack)
            .unwrap_or(target.stack);
        let pending = closer.transitions.get(target.stack).ok();
        commands.entity(target.stack).insert(Retiring);
        commands
            .entity(target.tab)
            .remove::<PendingWorkspaceSelection>();
        let mut transition = Transition::retiring(visible, target.stack, pending);
        if !target.close_tab
            && let Some(children) = closer.panes.children(target.pane)
        {
            for sibling in children.iter() {
                if sibling != target.stack && closer.stacks.contains(sibling) {
                    commands.entity(sibling).insert(Retiring);
                    transition = transition.with_retired(sibling);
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
        self.page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(replacement),
            url: self.startup_url(target.stack, closer),
            request_id: None,
        });
    }
}

#[derive(SystemParam)]
pub(super) struct LastStackCloser<'w, 's> {
    collapser: PaneSiblingCollapser<'w, 's>,
    replacer: LeafStackReplacer<'w, 's>,
    pane_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
}

impl LastStackCloser<'_, '_> {
    pub(super) fn close_last(
        &mut self,
        target: LastStackTarget,
        batch: &mut CloseBatch,
        closer: &mut StackCloser,
        commands: &mut Commands,
    ) {
        if target.close_tab && closer.closes_tab(target.tab, target.stack, &batch.closed) {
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
                if batch.collapsed_splits.contains(&parent)
                    || batch.closed_panes.contains(&target.pane) =>
            {
                Some(parent)
            }
            None => Some(target.pane),
            Some(_) => None,
        };
        if let Some(leaf) = leaf {
            self.replacer.replace(leaf, target, closer, commands);
            return;
        }
        let Some(parent) = split_parent else {
            return;
        };
        commands.entity(target.stack).try_despawn();
        let Some(siblings) = closer.panes.children(parent) else {
            return;
        };
        let pane_siblings: Vec<Entity> = siblings
            .iter()
            .filter(|&entity| {
                entity != target.pane
                    && !batch.closed_panes.contains(&entity)
                    && (closer.panes.is_leaf(entity) || closer.splits.contains(entity))
            })
            .collect();
        if pane_siblings.len() >= 2 {
            self.close_among_siblings(target.pane, &pane_siblings, batch, closer, commands);
            return;
        }
        let Some(sibling) = pane_siblings.into_iter().next() else {
            return;
        };
        batch.closed_panes.insert(target.pane);
        batch.closed_panes.insert(sibling);
        batch.collapsed_splits.insert(parent);
        self.collapser.collapse(
            target.pane,
            parent,
            sibling,
            closer,
            &batch.closed,
            commands,
        );
    }

    fn close_among_siblings(
        &self,
        pane: Entity,
        pane_siblings: &[Entity],
        batch: &mut CloseBatch,
        closer: &StackCloser,
        commands: &mut Commands,
    ) {
        batch.closed_panes.insert(pane);
        commands.entity(pane).try_despawn();
        let newest = pane_siblings
            .iter()
            .copied()
            .max_by_key(|&entity| self.pane_ts.get(entity).map(|(_, ts)| ts.0).unwrap_or(0))
            .unwrap_or(pane_siblings[0]);
        let leaf = closer.panes.first_leaf(newest);
        let target = closer
            .first_stack_to_activate(leaf)
            .filter(|entity| !batch.closed.contains(entity))
            .unwrap_or(leaf);
        commands.trigger(ActivateRequest { entity: target });
    }
}
