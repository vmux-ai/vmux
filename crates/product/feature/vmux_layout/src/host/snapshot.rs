use std::collections::HashMap;

use bevy::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PagePlacementCatalog;

use crate::active_pane::ActiveStack;
use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection, Zoomed};
use crate::protocol::{
    Focus, LayoutNode, LayoutSnapshot, NodeKind, SplitDirection, Stack as StackDto, Tab as TabDto,
};
use crate::stack::Stack;
use crate::tab::Tab as LayoutTab;

#[derive(bevy::ecs::system::SystemParam)]
pub struct LayoutSnapshotQuery<'w, 's> {
    tabs: Query<'w, 's, (Entity, &'static LayoutTab, Option<&'static Children>)>,
    splits: Query<'w, 's, (Entity, &'static PaneSplit, Option<&'static Children>), With<Pane>>,
    leaves: Query<'w, 's, (Entity, Option<&'static Children>), (With<Pane>, Without<PaneSplit>)>,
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
    pages: PagePlacementCatalog<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
}

impl LayoutSnapshotQuery<'_, '_> {
    pub fn build(&self, focused: &ActiveStack, self_stack: Option<Entity>) -> LayoutSnapshot {
        let mut ordered: Vec<Entity> = self.tabs.iter().map(|(entity, _, _)| entity).collect();
        ordered.sort_by_key(|&entity| self.ordinal(entity));
        let mut tabs = Vec::new();
        for tab_entity in ordered {
            let (_, tab, children) = self.tabs.get(tab_entity).unwrap();
            let zoomed_leaf = self.zoomed.get(tab_entity).ok().map(|zoomed| zoomed.leaf);
            let root = children
                .and_then(|children| children.iter().next())
                .map(|root| self.node(root, zoomed_leaf, self_stack))
                .unwrap_or(LayoutNode::Pane {
                    id: None,
                    is_zoomed: false,
                    stacks: Vec::new(),
                });
            tabs.push(TabDto {
                id: Some(NodeKind::Tab.id(tab_entity.to_bits())),
                name: tab.name.clone(),
                is_active: Some(tab_entity) == focused.tab,
                root,
            });
        }
        LayoutSnapshot {
            tabs,
            focused: Focus {
                tab: focused.tab.map(|entity| NodeKind::Tab.id(entity.to_bits())),
                pane: focused
                    .pane
                    .map(|entity| NodeKind::Pane.id(entity.to_bits())),
                stack: focused
                    .stack
                    .map(|entity| NodeKind::Stack.id(entity.to_bits())),
            },
        }
    }

    fn ordinal(&self, entity: Entity) -> (Option<Entity>, usize, Entity) {
        let parent = self.parents.get(entity).ok().map(ChildOf::parent);
        let order = parent
            .and_then(|parent| self.children.get(parent).ok())
            .and_then(|children| children.iter().position(|child| child == entity))
            .unwrap_or(usize::MAX);
        (parent, order, entity)
    }

    pub(super) fn fill_process_ids(
        &self,
        node: &mut LayoutNode,
        pid_by_stack: &HashMap<u64, String>,
    ) {
        match node {
            LayoutNode::Split { children, .. } => {
                for child in children {
                    self.fill_process_ids(child, pid_by_stack);
                }
            }
            LayoutNode::Pane { stacks, .. } => {
                for stack in stacks {
                    if let Some(id) = &stack.id
                        && let Ok((NodeKind::Stack, bits)) = NodeKind::parse_id(id)
                        && let Some(pid) = pid_by_stack.get(&bits)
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
        zoomed_leaf: Option<Entity>,
        self_stack: Option<Entity>,
    ) -> LayoutNode {
        if let Ok((split_entity, split, children)) = self.splits.get(entity) {
            let child_entities = children
                .map(|children| children.iter().collect::<Vec<_>>())
                .unwrap_or_default();
            let flex_weights = child_entities
                .iter()
                .map(|child| {
                    self.pane_sizes
                        .get(*child)
                        .map(|size| size.flex_grow)
                        .unwrap_or(1.0)
                })
                .collect();
            let children = child_entities
                .into_iter()
                .map(|child| self.node(child, zoomed_leaf, self_stack))
                .collect();
            return LayoutNode::Split {
                id: Some(NodeKind::Split.id(split_entity.to_bits())),
                direction: match split.direction {
                    PaneSplitDirection::Row => SplitDirection::Row,
                    PaneSplitDirection::Column => SplitDirection::Column,
                },
                flex_weights,
                children,
            };
        }
        if let Ok((leaf_entity, leaf_children)) = self.leaves.get(entity) {
            let stacks = leaf_children
                .map(|children| {
                    children
                        .iter()
                        .filter_map(|child| self.stacks.get(child).ok())
                        .map(|(stack, _, page)| self.stack(stack, page, self_stack))
                        .collect()
                })
                .unwrap_or_default();
            return LayoutNode::Pane {
                id: Some(NodeKind::Pane.id(leaf_entity.to_bits())),
                is_zoomed: zoomed_leaf == Some(leaf_entity),
                stacks,
            };
        }
        LayoutNode::Pane {
            id: None,
            is_zoomed: false,
            stacks: Vec::new(),
        }
    }

    fn stack(
        &self,
        stack_entity: Entity,
        page: Option<&PageMetadata>,
        self_stack: Option<Entity>,
    ) -> StackDto {
        let url = page.map(|page| page.url.clone()).unwrap_or_default();
        StackDto {
            id: Some(NodeKind::Stack.id(stack_entity.to_bits())),
            title: page.map(|page| page.title.clone()).unwrap_or_default(),
            kind: self.pages.resolve(&url).group.to_string(),
            url,
            is_loading: false,
            icon: page.map(|page| page.icon.clone()).unwrap_or_default(),
            is_self: Some(stack_entity) == self_stack,
            process_id: None,
        }
    }
}

#[cfg(test)]
mod tests;
