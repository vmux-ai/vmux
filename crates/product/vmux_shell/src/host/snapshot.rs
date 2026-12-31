use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::protocol::ResolvedTarget;
use vmux_api::target::TargetSpec;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{PageManifest, PagePlacement};

use crate::apply::{ApplyResponseSet, LayoutSnapshotRequest, LayoutSnapshotResponse};
use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection, Zoomed};
use crate::protocol::{
    Focus, LayoutNode, LayoutSnapshot, NodeId, NodeKind, SplitDirection, Stack as StackDto,
    Tab as TabDto,
};
use crate::stack::{FocusedStack, Stack};
use crate::tab::Tab as LayoutTab;
use crate::target::LayoutTargets;

pub(crate) struct SnapshotPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SnapshotRequestSet {
    Prepare,
    Build,
    Finish,
}

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                SnapshotRequestSet::Prepare,
                SnapshotRequestSet::Build,
                SnapshotRequestSet::Finish,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (build_leaf_panes, ApplyDeferred, build, ApplyDeferred)
                .chain()
                .in_set(ApplyResponseSet::Build),
        )
        .add_systems(
            Update,
            (prepare_requests, ApplyDeferred)
                .chain()
                .in_set(SnapshotRequestSet::Prepare),
        )
        .add_systems(
            Update,
            (build_leaf_panes, ApplyDeferred, build, ApplyDeferred)
                .chain()
                .in_set(SnapshotRequestSet::Build),
        )
        .add_systems(Update, finish_requests.in_set(SnapshotRequestSet::Finish));
    }
}

#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
pub(crate) struct LayoutSnapshotTask {
    pub(crate) self_stack: Option<Entity>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct BuiltLeafPanes {
    leaves: HashMap<Entity, LayoutNode>,
    ordered_tabs: Vec<Entity>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct BuiltLayoutSnapshot(pub(crate) LayoutSnapshot);

#[derive(Component)]
struct PendingSnapshotResponse {
    request_id: [u8; 16],
    target_space: Option<Entity>,
    resolved: Option<ResolvedTarget>,
}

#[derive(QueryData)]
struct LayoutSnapshotNode {
    entity: Entity,
    tab: Option<&'static LayoutTab>,
    split: Option<&'static PaneSplit>,
    is_pane: Has<Pane>,
    is_stack: Has<Stack>,
    page: Option<&'static PageMetadata>,
    pane_size: Option<&'static PaneSize>,
    zoomed: Option<&'static Zoomed>,
    parent: Option<&'static ChildOf>,
    children: Option<&'static Children>,
}

fn build_leaf_panes(
    tasks: Populated<(Entity, &LayoutSnapshotTask)>,
    nodes: Query<LayoutSnapshotNode>,
    manifests: Query<&PageManifest>,
    mut commands: Commands,
) {
    let zoomed_leaves: HashSet<Entity> = nodes
        .iter()
        .filter_map(|node| node.zoomed.map(|z| z.leaf))
        .collect();
    let mut ordered_tabs: Vec<Entity> = nodes
        .iter()
        .filter_map(|n| n.tab.is_some().then_some(n.entity))
        .collect();
    ordered_tabs.sort_by_key(|&e| {
        let p = nodes
            .get(e)
            .ok()
            .and_then(|n| n.parent.map(ChildOf::parent));
        let o = p
            .and_then(|p| nodes.get(p).ok()?.children)
            .and_then(|c| c.iter().position(|x| x == e))
            .unwrap_or(usize::MAX);
        (p, o, e)
    });
    for (task_entity, task) in &tasks {
        let mut leaves = HashMap::new();
        for node in &nodes {
            if !node.is_pane || node.split.is_some() {
                continue;
            }
            let mut stacks = Vec::new();
            for child in node.children.into_iter().flatten().copied() {
                let Ok(stack_node) = nodes.get(child) else {
                    continue;
                };
                if !stack_node.is_stack {
                    continue;
                }
                let url = stack_node.page.map_or_else(String::new, |p| p.url.clone());
                let kind = PagePlacement::from((manifests.iter(), url.as_str())).group;
                stacks.push(StackDto {
                    id: Some(NodeId(NodeKind::Stack, child.to_bits()).to_string()),
                    title: stack_node
                        .page
                        .map_or_else(String::new, |p| p.title.clone()),
                    kind: kind.to_string(),
                    url,
                    is_loading: false,
                    icon: stack_node.page.map(|p| p.icon.clone()).unwrap_or_default(),
                    is_self: Some(child) == task.self_stack,
                    process_id: None,
                });
            }
            leaves.insert(
                node.entity,
                LayoutNode::Pane {
                    id: Some(NodeId(NodeKind::Pane, node.entity.to_bits()).to_string()),
                    is_zoomed: zoomed_leaves.contains(&node.entity),
                    stacks,
                },
            );
        }
        commands.entity(task_entity).insert(BuiltLeafPanes {
            leaves,
            ordered_tabs: ordered_tabs.clone(),
        });
    }
}

fn build(
    tasks: Populated<(Entity, &BuiltLeafPanes)>,
    nodes: Query<LayoutSnapshotNode>,
    focused: FocusedStack,
    mut commands: Commands,
) {
    let empty_pane = || LayoutNode::Pane {
        id: None,
        is_zoomed: false,
        stacks: Vec::new(),
    };
    let focused_dto = Focus {
        tab: focused
            .tab
            .map(|e| NodeId(NodeKind::Tab, e.to_bits()).to_string()),
        pane: focused
            .pane
            .map(|e| NodeId(NodeKind::Pane, e.to_bits()).to_string()),
        stack: focused
            .stack
            .map(|e| NodeId(NodeKind::Stack, e.to_bits()).to_string()),
    };
    for (task_entity, leaf_panes) in &tasks {
        let mut tabs = Vec::with_capacity(leaf_panes.ordered_tabs.len());
        for &tab_entity in &leaf_panes.ordered_tabs {
            let Ok(tab_node) = nodes.get(tab_entity) else {
                continue;
            };
            let Some(tab) = tab_node.tab else { continue };
            let root = if let Some(root_e) = tab_node.children.and_then(|l| l.iter().next()) {
                let mut built: HashMap<Entity, LayoutNode> = HashMap::new();
                let mut walk = vec![(root_e, false)];
                while let Some((e, expanded)) = walk.pop() {
                    let Ok(node) = nodes.get(e) else { continue };
                    if node.is_pane
                        && let Some(split) = node.split
                    {
                        let kids: Vec<Entity> =
                            node.children.into_iter().flatten().copied().collect();
                        if !expanded {
                            walk.push((e, true));
                            walk.extend(kids.iter().rev().map(|&c| (c, false)));
                            continue;
                        }
                        let flex_weights = kids
                            .iter()
                            .map(|c| {
                                nodes
                                    .get(*c)
                                    .ok()
                                    .and_then(|n| n.pane_size)
                                    .map_or(1.0, |s| s.flex_grow)
                            })
                            .collect();
                        let direction = if split.direction == PaneSplitDirection::Row {
                            SplitDirection::Row
                        } else {
                            SplitDirection::Column
                        };
                        let children = kids
                            .into_iter()
                            .map(|c| built.remove(&c).unwrap_or_else(empty_pane))
                            .collect();
                        built.insert(
                            e,
                            LayoutNode::Split {
                                id: Some(NodeId(NodeKind::Split, e.to_bits()).to_string()),
                                direction,
                                flex_weights,
                                children,
                            },
                        );
                    } else if let Some(leaf) = leaf_panes.leaves.get(&e) {
                        built.insert(e, leaf.clone());
                    }
                }
                built.remove(&root_e).unwrap_or_else(empty_pane)
            } else {
                empty_pane()
            };
            tabs.push(TabDto {
                id: Some(NodeId(NodeKind::Tab, tab_entity.to_bits()).to_string()),
                name: tab.name.clone(),
                is_active: Some(tab_entity) == focused.tab,
                root,
            });
        }
        commands
            .entity(task_entity)
            .remove::<(LayoutSnapshotTask, BuiltLeafPanes)>()
            .insert(BuiltLayoutSnapshot(LayoutSnapshot {
                space_id: None,
                tabs,
                focused: focused_dto.clone(),
            }));
    }
}

fn prepare_requests(
    mut reader: PopulatedMessageReader<LayoutSnapshotRequest>,
    targets: LayoutTargets,
    process_ids: Query<(&vmux_ecs::ProcessId, &ChildOf)>,
    space_hierarchy: crate::space::SpaceHierarchy,
    spaces: Query<
        (Entity, &crate::space::SpaceId, Has<vmux_ecs::Active>),
        With<crate::space::Space>,
    >,
    mut writer: MessageWriter<LayoutSnapshotResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let self_stack = request.anchor.and_then(|anchor| {
            process_ids
                .iter()
                .find(|(pid, _)| **pid == anchor)
                .map(|(_, co)| co.parent())
        });
        let (target_space, resolved_target) = if let Some(raw_target) = request
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match TargetSpec::try_from(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| targets.resolve(&spec, request.anchor).map_err(String::from))
            {
                Ok(resolved) => (resolved.space, Some(ResolvedTarget::from(&resolved))),
                Err(error) => {
                    writer.write(LayoutSnapshotResponse {
                        request_id: request.request_id,
                        result: Err(error),
                        resolved: None,
                    });
                    continue;
                }
            }
        } else if let Some(requested) = request.space_id.as_deref() {
            let found = spaces
                .iter()
                .find(|(_, id, _)| id.0 == requested)
                .or_else(|| {
                    spaces
                        .iter()
                        .find(|(_, id, _)| id.0.eq_ignore_ascii_case(requested))
                });
            let Some((entity, _, _)) = found else {
                writer.write(LayoutSnapshotResponse {
                    request_id: request.request_id,
                    result: Err(format!("target space not found: {requested}")),
                    resolved: None,
                });
                continue;
            };
            (Some(entity), None)
        } else {
            let space = self_stack
                .and_then(|stack| space_hierarchy.get(stack))
                .or_else(|| {
                    spaces
                        .iter()
                        .find_map(|(entity, _, active)| active.then_some(entity))
                });
            (space, None)
        };
        commands.spawn((
            PendingSnapshotResponse {
                request_id: request.request_id,
                target_space,
                resolved: resolved_target,
            },
            LayoutSnapshotTask { self_stack },
        ));
    }
}

fn finish_requests(
    ready: Populated<(Entity, &PendingSnapshotResponse, &BuiltLayoutSnapshot)>,
    process_ids: Query<(&vmux_ecs::ProcessId, &ChildOf)>,
    space_hierarchy: crate::space::SpaceHierarchy,
    spaces: Query<&crate::space::SpaceId, With<crate::space::Space>>,
    mut writer: MessageWriter<LayoutSnapshotResponse>,
    mut commands: Commands,
) {
    let pid_by_stack: HashMap<u64, String> = process_ids
        .iter()
        .map(|(pid, co)| (co.parent().to_bits(), pid.to_string()))
        .collect();
    for (entity, pending, built) in &ready {
        let mut snapshot = built.0.clone();
        if let Some(target) = pending.target_space {
            snapshot.space_id = spaces.get(target).ok().map(|id| id.0.clone());
            snapshot.tabs.retain(|tab| {
                tab.id
                    .as_deref()
                    .and_then(|id| NodeId::try_from(id).ok())
                    .map(|NodeId(_, bits)| {
                        space_hierarchy.get(Entity::from_bits(bits)) == Some(target)
                    })
                    .unwrap_or(true)
            });
        }
        let mut nodes_to_fill: Vec<&mut LayoutNode> =
            snapshot.tabs.iter_mut().map(|tab| &mut tab.root).collect();
        while let Some(node) = nodes_to_fill.pop() {
            match node {
                LayoutNode::Split { children, .. } => {
                    for child in children {
                        nodes_to_fill.push(child);
                    }
                }
                LayoutNode::Pane { stacks, .. } => {
                    for stack in stacks {
                        if let Some(id) = &stack.id
                            && let Ok(NodeId(NodeKind::Stack, bits)) = NodeId::try_from(id.as_str())
                            && let Some(pid) = pid_by_stack.get(&bits)
                        {
                            stack.process_id = Some(pid.clone());
                        }
                    }
                }
            }
        }
        writer.write(LayoutSnapshotResponse {
            request_id: pending.request_id,
            result: Ok(snapshot),
            resolved: pending.resolved.clone(),
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
