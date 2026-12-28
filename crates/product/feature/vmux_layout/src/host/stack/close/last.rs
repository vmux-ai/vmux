use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use vmux_contract::EffectiveStartupUrl;
use vmux_ecs::page::{PageManifest, ResolvedStartupPageUrl, StartupPage};
use vmux_ecs::{LastActivatedAt, PageOpenRequest, PageOpenTarget};

use crate::page_context::PendingWorkspaceSelection;
use crate::presentation::{Retiring, Transition};
use crate::space::Space;
use crate::stack::StackBundle;

use super::StackCloser;

#[derive(Clone, Copy)]
pub(super) struct LastStackTarget {
    pub(super) pane: Entity,
    pub(super) stack: Entity,
    pub(super) tab: Entity,
    pub(super) close_tab: bool,
}

#[derive(SystemParam)]
pub(super) struct LeafStackReplacer<'w, 's> {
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

    pub(super) fn replace(
        &mut self,
        leaf: Entity,
        target: LastStackTarget,
        closer: &StackCloser,
        commands: &mut Commands,
    ) {
        let mut visible = target.stack;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&visible) {
                break;
            }
            visited.push(visible);
            let Ok((_, step, _)) = closer.transitions.get(visible) else {
                break;
            };
            visible = step.outgoing;
        }
        let pending = closer.transitions.get(target.stack).ok().map(|(_, t, _)| t);
        commands.entity(target.stack).insert(Retiring);
        commands
            .entity(target.tab)
            .remove::<PendingWorkspaceSelection>();
        let mut transition = Transition::from((visible, target.stack, pending));
        if !target.close_tab
            && let Some(children) = closer.panes.children(target.pane)
        {
            for sibling in children.iter() {
                if sibling != target.stack && closer.stacks.contains(sibling) {
                    commands.entity(sibling).insert(Retiring);
                    transition = Transition::from((transition, sibling));
                }
            }
        }
        let replacement = commands
            .spawn((
                StackBundle::default(),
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
