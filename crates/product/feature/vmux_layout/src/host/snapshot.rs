use std::collections::HashMap;

use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{PageManifest, PagePlacement};

use crate::active_pane::ActiveStack;
use crate::pane::{LeafPane, Pane, PaneSize, PaneSplit, PaneSplitDirection, Zoomed};
use crate::protocol::{
    Focus, LayoutNode, LayoutSnapshot, NodeKind, SplitDirection, Stack as StackDto, Tab as TabDto,
};
use crate::stack::Stack;
use crate::tab::Tab as LayoutTab;

#[derive(bevy_ecs::system::SystemParam)]
pub struct LayoutSnapshotQuery<'w, 's> {
    tabs: Query<'w, 's, (Entity, &'static LayoutTab, Option<&'static Children>)>,
    splits: Query<'w, 's, (Entity, &'static PaneSplit, Option<&'static Children>), With<Pane>>,
    leaves: Query<'w, 's, (Entity, Option<&'static Children>), LeafPane>,
    stacks: Query<
        'w,
        's,
        (
            Entity,
            Option<&'static Children>,
            Option<&'static PageMetadata>,
        ),
        With<Stack>,
    >,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    zoomed: Query<'w, 's, &'static Zoomed>,
    manifests: Query<'w, 's, &'static PageManifest>,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
}

impl LayoutSnapshotQuery<'_, '_> {
    pub fn build(&self, focused: &ActiveStack, self_stack: Option<Entity>) -> LayoutSnapshot {
        let mut ordered: Vec<Entity> = self.tabs.iter().map(|(entity, _, _)| entity).collect();
        ordered.sort_by_key(|&entity| {
            let parent = self.parents.get(entity).ok().map(ChildOf::parent);
            let order = parent
                .and_then(|parent| self.children.get(parent).ok())
                .and_then(|children| children.iter().position(|child| child == entity))
                .unwrap_or(usize::MAX);
            (parent, order, entity)
        });
        let mut tabs = Vec::with_capacity(ordered.len());
        for tab_entity in ordered {
            let Ok((_, tab, children)) = self.tabs.get(tab_entity) else {
                continue;
            };
            let zoomed = self.zoomed.get(tab_entity).ok().map(|zoomed| zoomed.leaf);
            let root = match children.and_then(|list| list.iter().next()) {
                Some(root) => self.node(root, zoomed, self_stack),
                None => LayoutNode::Pane {
                    id: None,
                    is_zoomed: false,
                    stacks: Vec::new(),
                },
            };
            tabs.push(TabDto {
                id: Some(NodeKind::Tab.id(tab_entity.to_bits())),
                name: tab.name.clone(),
                is_active: Some(tab_entity) == focused.tab,
                root,
            });
        }
        LayoutSnapshot {
            space_id: None,
            tabs,
            focused: Focus {
                tab: focused.tab.map(|e| NodeKind::Tab.id(e.to_bits())),
                pane: focused.pane.map(|e| NodeKind::Pane.id(e.to_bits())),
                stack: focused.stack.map(|e| NodeKind::Stack.id(e.to_bits())),
            },
        }
    }

    pub(super) fn fill_process_ids(&self, node: &mut LayoutNode, pids: &HashMap<u64, String>) {
        match node {
            LayoutNode::Split { children, .. } => {
                for child in children {
                    self.fill_process_ids(child, pids);
                }
            }
            LayoutNode::Pane { stacks, .. } => {
                for stack in stacks {
                    if let Some(id) = &stack.id
                        && let Ok((NodeKind::Stack, bits)) = NodeKind::parse_id(id)
                        && let Some(pid) = pids.get(&bits)
                    {
                        stack.process_id = Some(pid.clone());
                    }
                }
            }
        }
    }

    fn node(
        &self,
        entity: Entity,
        zoomed: Option<Entity>,
        self_stack: Option<Entity>,
    ) -> LayoutNode {
        if let Ok((split_entity, split, children)) = self.splits.get(entity) {
            let kids: Vec<_> = children.into_iter().flatten().copied().collect();
            let flex_weights = kids
                .iter()
                .map(|c| self.pane_sizes.get(*c).map_or(1.0, |s| s.flex_grow))
                .collect();
            let direction = match split.direction {
                PaneSplitDirection::Row => SplitDirection::Row,
                PaneSplitDirection::Column => SplitDirection::Column,
            };
            let children = kids
                .into_iter()
                .map(|child| self.node(child, zoomed, self_stack))
                .collect();
            return LayoutNode::Split {
                id: Some(NodeKind::Split.id(split_entity.to_bits())),
                direction,
                flex_weights,
                children,
            };
        }
        let Ok((leaf, leaf_children)) = self.leaves.get(entity) else {
            return LayoutNode::Pane {
                id: None,
                is_zoomed: false,
                stacks: Vec::new(),
            };
        };
        let mut stacks = Vec::new();
        for child in leaf_children.into_iter().flatten().copied() {
            let Ok((stack_entity, _, page)) = self.stacks.get(child) else {
                continue;
            };
            let url = page.map_or_else(String::new, |p| p.url.clone());
            let kind = PagePlacement::from((self.manifests.iter(), url.as_str())).group;
            stacks.push(StackDto {
                id: Some(NodeKind::Stack.id(stack_entity.to_bits())),
                title: page.map_or_else(String::new, |p| p.title.clone()),
                kind: kind.to_string(),
                url,
                is_loading: false,
                icon: page.map(|p| p.icon.clone()).unwrap_or_default(),
                is_self: Some(stack_entity) == self_stack,
                process_id: None,
            });
        }
        LayoutNode::Pane {
            id: Some(NodeKind::Pane.id(leaf.to_bits())),
            is_zoomed: zoomed == Some(leaf),
            stacks,
        }
    }
}

#[cfg(test)]
mod tests;
