use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::PageIcon;
use vmux_contract::team::Agent;
use vmux_ecs::{PageIdentity, PageMetadata};
use vmux_git::DiffSource;

use crate::Loading;
use crate::cef::Browser;
use crate::event::{PaneNode, PaneTreeState, StackNode};
use crate::hosted_page::StackSurface;
use crate::pane::SideSheetCardCollapsed;
use crate::side_sheet::SideSheetSectionsExpanded;
use crate::space::{Space, SpaceHierarchy};
use crate::stack::{FocusedStack, LayoutFocus, LiveStack};
use crate::tab::Tab;

use super::PagePresentation;

#[derive(SystemParam)]
pub(super) struct PaneRows<'w, 's> {
    focus: FocusedStack<'w, 's>,
    layout: LayoutFocus<'w, 's>,
    tabs: Query<'w, 's, (), With<Tab>>,
    spaces: SpaceHierarchy<'w, 's>,
    sections_expanded: Query<'w, 's, &'static SideSheetSectionsExpanded, With<Space>>,
    collapsed: Query<'w, 's, (), With<SideSheetCardCollapsed>>,
    stacks: Query<'w, 's, Entity, LiveStack>,
    metadata: Query<'w, 's, &'static PageMetadata, LiveStack>,
    children: Query<'w, 's, &'static Children>,
    surfaces: StackSurface<'w, 's>,
    browsers: Query<
        'w,
        's,
        (
            &'static PageMetadata,
            Has<Loading>,
            Option<&'static PageIdentity>,
            Option<&'static DiffSource>,
            Has<Agent>,
        ),
        With<Browser>,
    >,
}

impl PaneRows<'_, '_> {
    pub(super) fn snapshot(&self) -> Option<PaneTreeState> {
        let tab = self.focus.tab?;
        if !self.tabs.contains(tab) {
            return None;
        }
        let sections = self
            .spaces
            .get(tab)
            .and_then(|space| self.sections_expanded.get(space).ok())
            .copied()
            .unwrap_or_default();
        let mut panes = Vec::new();
        for pane in self.layout.leaves(tab) {
            let mut stacks = Vec::new();
            let active = self.layout.stack(pane);
            if let Ok(children) = self.children.get(pane) {
                for stack in children.iter() {
                    if self.stacks.contains(stack) {
                        stacks.push(self.stack(stack, active == Some(stack)));
                    }
                }
            }
            panes.push(PaneNode {
                id: pane.to_bits(),
                is_active: self.focus.pane == Some(pane),
                collapsed: self.collapsed.contains(pane),
                bookmarks_expanded: sections.bookmarks,
                stacks,
            });
        }
        Some(PaneTreeState { panes })
    }

    fn stack(&self, stack: Entity, active: bool) -> StackNode {
        let pending = self
            .metadata
            .get(stack)
            .ok()
            .filter(|metadata| !metadata.url.is_empty());
        if let Some(browser) = self.surfaces.current(stack)
            && self
                .children
                .get(stack)
                .is_ok_and(|children| children.contains(&browser))
            && let Ok((metadata, loading, identity, diff, agent)) = self.browsers.get(browser)
        {
            let presentation = PagePresentation::try_from((pending, Some(metadata), identity))
                .unwrap_or_else(|()| PagePresentation::from((metadata, identity)));
            let projected = presentation.metadata;
            let same_page = projected.url == metadata.url;
            return StackNode {
                id: stack.to_bits(),
                agent_id: (agent && same_page).then(|| browser.to_bits().to_string()),
                title: presentation.title,
                url: projected.url.clone(),
                icon: projected.icon.clone(),
                is_active: active,
                is_loading: loading || !same_page,
                is_dirty: same_page && diff.is_some_and(|source| source.dirty),
                bg_color: projected.bg_color.clone(),
            };
        }
        match pending {
            Some(metadata) => StackNode {
                id: stack.to_bits(),
                agent_id: None,
                title: metadata.title.clone(),
                url: metadata.url.clone(),
                icon: metadata.icon.clone(),
                is_active: active,
                is_loading: active,
                is_dirty: false,
                bg_color: metadata.bg_color.clone(),
            },
            None => StackNode {
                id: stack.to_bits(),
                agent_id: None,
                title: "New Stack".to_string(),
                url: String::new(),
                icon: PageIcon::None,
                is_active: active,
                is_loading: false,
                is_dirty: false,
                bg_color: None,
            },
        }
    }
}
