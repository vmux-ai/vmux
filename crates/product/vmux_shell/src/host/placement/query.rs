use std::collections::BTreeSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_window::Window;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::HostWindow;
use vmux_contract::{PageNavigation, PageOpenTask};
use vmux_ecs::page::{PageManifest, PagePlacement, PageSplitAxis};
use vmux_ecs::{EntityTarget, EntityTargetOps, OperationState, PageMetadata};
use vmux_flex::ComputedNode;

use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection, SpawnSeq};
use crate::space::Space;
use crate::stack::Stack;
use crate::tab::Tab;

use super::fit::FinishOpen;
use super::{CreatedStack, OpenIntent, Pending, Routed, StackIntent, StackPlaced, Unplaced};

pub(super) struct PlacementResolvePlugin;

impl Plugin for PlacementResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(validate)
            .add_observer(resolve_reuse)
            .add_observer(resolve_leaves)
            .add_observer(resolve_direction)
            .add_observer(resolve_destination);
    }
}

#[derive(Component, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Scope {
    pub(super) tab: Option<Entity>,
    pub(super) space: Option<Entity>,
    pub(super) window: Option<Entity>,
}

#[derive(Component, Clone, Copy)]
pub(super) struct Validated {
    pub(super) anchor: Entity,
    pub(super) scope: Scope,
}

#[derive(Component, Clone, Copy)]
pub(super) struct ReusedStack(pub(super) Entity);

#[derive(Component)]
struct CandidateLeaf {
    pane: Entity,
    groups: BTreeSet<&'static str>,
    auxiliary: bool,
    sequence: u64,
}

#[derive(Component, Clone, Copy)]
pub(super) struct ResolvedAnchor(pub(super) Entity);

#[derive(Clone, Copy)]
pub(super) struct PendingFit {
    pub(super) explicit: Option<PaneSplitDirection>,
    pub(super) horizontal_only: bool,
}

#[derive(Component, Clone, Copy)]
pub(super) struct PlannedTarget {
    pub(super) anchor: Entity,
    pub(super) pane: Entity,
    pub(super) split: Option<PendingFit>,
}

#[derive(Component, Clone, Copy)]
pub(super) struct ResolvedSplit(pub(super) PaneSplitDirection);

#[derive(EntityEvent)]
pub(super) struct ValidatePlacement {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(EntityEvent)]
pub(super) struct ResolveReuse {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(EntityEvent)]
pub(super) struct ResolveLeaves {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(EntityEvent)]
pub(super) struct ResolveDirection {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(EntityEvent)]
pub(super) struct ResolveDestination {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(QueryData)]
pub(super) struct TopologyNode {
    pub(super) pane: Has<Pane>,
    pub(super) split: Option<&'static PaneSplit>,
    pub(super) children: Option<&'static Children>,
    pub(super) parent: Option<&'static ChildOf>,
    pub(super) tab: Has<Tab>,
    pub(super) space: Has<Space>,
    pub(super) host: Option<&'static HostWindow>,
    pub(super) window: Has<Window>,
    pub(super) node: Option<&'static ComputedNode>,
    pub(super) weight: Option<&'static PaneSize>,
    pub(super) stack: Has<Stack>,
    pub(super) unplaced: Has<Unplaced>,
    pub(super) metadata: Option<&'static PageMetadata>,
    pub(super) navigation: Option<&'static PageNavigation>,
    pub(super) sequence: Option<&'static SpawnSeq>,
}

fn validate(
    event: On<ValidatePlacement>,
    operations: Query<(
        &EntityTarget<Pane>,
        &Scope,
        &OperationState,
        Option<&OpenIntent>,
        Option<&EntityTarget<Stack>>,
    )>,
    nodes: Query<TopologyNode>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((origin, expected, state, open_intent, stack_target)) = operations.get(operation) else {
        return;
    };
    let anchor = EntityTargetOps(*origin).entity();
    let scope = if nodes.get(anchor).is_ok_and(|n| n.pane) {
        let mut scope = Scope::default();
        let mut current = anchor;
        let mut found = None;
        for _ in 0..128 {
            let Ok(node) = nodes.get(current) else {
                break;
            };
            if node.tab {
                scope.tab = Some(current);
            }
            if node.space {
                scope.space = Some(current);
            }
            if let Some(host) = node.host {
                scope.window = Some(host.0);
            }
            let Some(parent) = node.parent else {
                found = Some(scope);
                break;
            };
            current = parent.parent();
        }
        found
    } else {
        None
    };
    let base_valid = matches!(state, OperationState::Pending | OperationState::Running)
        && scope == Some(*expected)
        && expected
            .window
            .is_none_or(|w| nodes.get(w).is_ok_and(|n| n.window));
    if let Some(intent) = open_intent {
        if !base_valid {
            commands.queue(FinishOpen {
                operation,
                request_id: intent.request_id,
                error: Some("placement source changed before commit"),
                focus: None,
            });
            return;
        }
    } else if let Some(target) = stack_target {
        let stack = EntityTargetOps(*target).entity();
        let stack_node = nodes.get(stack).ok();
        let unadmitted = stack_node
            .as_ref()
            .is_some_and(|n| n.stack && n.unplaced && n.parent.is_none());
        if !base_valid || !unadmitted {
            if stack_node
                .as_ref()
                .is_some_and(|n| n.stack && n.parent.is_some())
            {
                commands.entity(stack).remove::<Unplaced>();
            }
            commands.entity(operation).remove::<Pending>();
            commands.trigger(StackPlaced {
                operation,
                stack,
                result: Err("placement source changed before commit".into()),
            });
            return;
        }
    } else {
        return;
    }
    commands.entity(operation).insert(Validated {
        anchor,
        scope: *expected,
    });
}

fn resolve_reuse(
    event: On<ResolveReuse>,
    operations: Query<(&Validated, &OpenIntent)>,
    nodes: Query<TopologyNode>,
    manifests: Query<&PageManifest>,
    tasks: Query<&PageOpenTask>,
    routed: Query<(&EntityTarget<Stack>, &OpenIntent, Has<CreatedStack>), With<Routed>>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, intent)) = operations.get(operation) else {
        return;
    };
    let Some(root) = validated.scope.space.or(validated.scope.tab) else {
        return;
    };
    let include_pending = intent.direction.is_none();
    let mut pending = vec![root];
    let mut visited = BTreeSet::new();
    while let Some(entity) = pending.pop() {
        if !visited.insert(entity) {
            continue;
        }
        let Ok(node) = nodes.get(entity) else {
            continue;
        };
        let fresh = routed
            .iter()
            .any(|(t, _, c)| c && EntityTargetOps(*t).entity() == entity);
        if node.stack && !node.unplaced && (include_pending || !fresh) {
            let current = routed
                .iter()
                .find_map(|(t, i, _)| {
                    (EntityTargetOps(*t).entity() == entity).then_some(i.url.as_str())
                })
                .or_else(|| {
                    tasks
                        .iter()
                        .find_map(|t| (t.stack == entity).then_some(t.url.as_str()))
                })
                .or_else(|| node.metadata.map(|p| p.url.as_str()));
            if current.is_some_and(|c| PagePlacement::reuses_urls(manifests.iter(), &intent.url, c))
            {
                commands.entity(operation).insert(ReusedStack(entity));
                return;
            }
        }
        if let Some(children) = node.children {
            pending.extend(children.iter().rev());
        }
    }
}

fn resolve_leaves(
    event: On<ResolveLeaves>,
    operations: Query<
        (&Validated, Option<&OpenIntent>, Option<&StackIntent>),
        Without<ReusedStack>,
    >,
    nodes: Query<TopologyNode>,
    manifests: Query<&PageManifest>,
    tasks: Query<&PageOpenTask>,
    routed: Query<(&EntityTarget<Stack>, &OpenIntent), With<Routed>>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, open_intent, stack_intent)) = operations.get(operation) else {
        return;
    };
    let (direction, automatic, primary_anchor) = match (open_intent, stack_intent) {
        (Some(open), _) => (open.direction, true, false),
        (None, Some(stack)) => (stack.direction, stack.automatic, stack.primary_anchor),
        (None, None) => return,
    };
    let mut best_primary: Option<(u64, Entity)> = None;
    let mut first_leaf: Option<Entity> = None;
    if primary_anchor || (direction.is_none() && automatic) {
        let root = validated.scope.tab.unwrap_or(validated.anchor);
        let mut pending = vec![root];
        let mut visited = BTreeSet::new();
        while let Some(entity) = pending.pop() {
            if !visited.insert(entity) {
                continue;
            }
            let Ok(node) = nodes.get(entity) else {
                continue;
            };
            if node.pane && node.split.is_none() {
                let (mut groups, mut auxiliary) = (BTreeSet::new(), false);
                for &child in node.children.into_iter().flatten() {
                    if let Ok(sn) = nodes.get(child)
                        && sn.stack
                        && !sn.unplaced
                    {
                        let stack_url = routed
                            .iter()
                            .find_map(|(t, i)| {
                                (EntityTargetOps(*t).entity() == child).then_some(i.url.as_str())
                            })
                            .or_else(|| {
                                tasks
                                    .iter()
                                    .find_map(|t| (t.stack == child).then_some(t.url.as_str()))
                            })
                            .or_else(|| sn.metadata.map(|p| p.url.as_str()));
                        if let Some(u) = stack_url {
                            let pl = PagePlacement::from((manifests.iter(), u));
                            groups.insert(pl.group);
                            auxiliary |= pl.auxiliary;
                        }
                    }
                }
                let sequence = node.sequence.map_or(0, |s| s.0);
                first_leaf.get_or_insert(entity);
                if !auxiliary && best_primary.is_none_or(|(best_seq, _)| sequence >= best_seq) {
                    best_primary = Some((sequence, entity));
                }
                commands.spawn((
                    CandidateLeaf {
                        pane: entity,
                        groups,
                        auxiliary,
                        sequence,
                    },
                    ChildOf(operation),
                ));
            }
            if let Some(children) = node.children {
                pending.extend(children.iter().rev());
            }
        }
    }
    let anchor = if primary_anchor {
        best_primary
            .map(|(_, pane)| pane)
            .or(first_leaf)
            .unwrap_or(validated.anchor)
    } else {
        validated.anchor
    };
    commands.entity(operation).insert(ResolvedAnchor(anchor));
}

fn resolve_direction(
    event: On<ResolveDirection>,
    operations: Query<
        (&ResolvedAnchor, Option<&OpenIntent>, Option<&StackIntent>),
        Without<ReusedStack>,
    >,
    nodes: Query<TopologyNode>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((resolved, open_intent, stack_intent)) = operations.get(operation) else {
        return;
    };
    let (direction, automatic, is_open) = match (open_intent, stack_intent) {
        (Some(open), _) => (open.direction, true, true),
        (None, Some(stack)) => (stack.direction, stack.automatic, false),
        (None, None) => return,
    };
    let anchor = resolved.0;
    if let Some(dir) = direction {
        if !is_open {
            commands.entity(operation).insert((
                PlannedTarget {
                    anchor,
                    pane: anchor,
                    split: None,
                },
                ResolvedSplit(PaneSplitDirection::from(dir)),
            ));
            return;
        }
        let sibling = nodes.get(anchor).ok().and_then(|n| n.parent).and_then(|p| {
            let parent = nodes.get(p.parent()).ok()?;
            if parent.split?.direction != PaneSplitDirection::from(dir) {
                return None;
            }
            let children = parent.children?;
            let index = children.iter().position(|e| e == anchor)?;
            let next = match dir {
                PaneDirection::Left | PaneDirection::Top => index.checked_sub(1)?,
                PaneDirection::Right | PaneDirection::Bottom => index + 1,
            };
            children.get(next).copied()
        });
        let (pane, split) = match sibling {
            Some(s) => (s, None),
            None => (
                anchor,
                Some(PendingFit {
                    explicit: Some(dir.into()),
                    horizontal_only: true,
                }),
            ),
        };
        commands.entity(operation).insert(PlannedTarget {
            anchor,
            pane,
            split,
        });
    } else if !automatic {
        commands.entity(operation).insert(PlannedTarget {
            anchor,
            pane: anchor,
            split: None,
        });
    }
}

fn resolve_destination(
    event: On<ResolveDestination>,
    operations: Query<
        (&ResolvedAnchor, Option<&OpenIntent>, Option<&StackIntent>),
        (Without<ReusedStack>, Without<PlannedTarget>),
    >,
    candidates: Query<(Entity, &CandidateLeaf, &ChildOf)>,
    manifests: Query<&PageManifest>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((resolved, open_intent, stack_intent)) = operations.get(operation) else {
        return;
    };
    let url = match (open_intent, stack_intent) {
        (Some(open), _) => open.url.as_str(),
        (None, Some(stack)) => stack.url.as_str(),
        (None, None) => return,
    };
    let leaves: Vec<&CandidateLeaf> = candidates
        .iter()
        .filter(|(_, _, parent)| parent.parent() == operation)
        .map(|(entity, leaf, _)| {
            commands.entity(entity).despawn();
            leaf
        })
        .collect();
    let anchor = resolved.0;
    let placement = PagePlacement::from((manifests.iter(), url));
    let (pane, split) = if let Some(empty) = leaves.iter().find(|l| l.groups.is_empty()) {
        (empty.pane, None)
    } else if let Some(leaf) = leaves
        .iter()
        .filter(|l| l.groups.len() == 1 && l.groups.contains(placement.group))
        .max_by_key(|l| l.sequence)
    {
        (leaf.pane, None)
    } else if !placement.auxiliary
        && let Some(pref) = placement.split
        && leaves
            .iter()
            .all(|l| l.groups.iter().all(|k| pref.allowed_groups.contains(k)))
        && let Some(leaf) = leaves
            .iter()
            .filter(|l| l.groups.len() == 1 && l.groups.contains(pref.anchor_group))
            .max_by_key(|l| l.sequence)
    {
        let dir = match pref.axis {
            PageSplitAxis::Row => PaneSplitDirection::Row,
            PageSplitAxis::Column => PaneSplitDirection::Column,
        };
        (
            leaf.pane,
            Some(PendingFit {
                explicit: Some(dir),
                horizontal_only: false,
            }),
        )
    } else {
        let primary = leaves
            .iter()
            .filter(|l| !l.auxiliary)
            .max_by_key(|l| l.sequence)
            .or_else(|| leaves.first());
        let auto = Some(PendingFit {
            explicit: None,
            horizontal_only: false,
        });
        match primary {
            Some(leaf) if placement.auxiliary && leaf.auxiliary => (anchor, None),
            Some(leaf) => (leaf.pane, auto),
            None => (anchor, auto),
        }
    };
    commands.entity(operation).insert(PlannedTarget {
        anchor,
        pane,
        split,
    });
}
