use std::mem;

use bevy_app::{App, Plugin};
use bevy_ecs::hierarchy::{ChildOf, Children};
use bevy_ecs::prelude::{Add, Commands, Component, Entity, EntityEvent, On, Query, Remove, With};
use bevy_ecs::query::QueryData;
use vmux_flex::{ComputedNode, Display, Node, Visibility};

use crate::tui::terminal_plugin::TuiSession;

pub struct TuiFocusPlugin;

impl Plugin for TuiFocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_session_ring)
            .add_observer(on_auto_added)
            .add_observer(on_remove_tab_index)
            .add_observer(on_request)
            .add_observer(on_clear)
            .add_observer(on_navigate);
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TabIndex(pub i32);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabGroup {
    pub order: i32,
    pub modal: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoFocus;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusRing {
    pub current: Option<Entity>,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusCause {
    #[default]
    Navigated,
    Pressed,
    Auto,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusDirection {
    #[default]
    Next,
    Previous,
    First,
    Last,
    North,
    South,
    East,
    West,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
#[entity_event(auto_propagate)]
pub struct FocusGained {
    #[event_target]
    pub entity: Entity,
    pub cause: FocusCause,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
#[entity_event(auto_propagate)]
pub struct FocusLost {
    #[event_target]
    pub entity: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest {
    #[event_target]
    pub target: Entity,
    pub cause: FocusCause,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusClear {
    #[event_target]
    pub ring: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusNavigate {
    #[event_target]
    pub ring: Entity,
    pub direction: FocusDirection,
}

#[derive(QueryData)]
struct FocusNode {
    entity: Entity,
    tab_index: Option<&'static TabIndex>,
    children: Option<&'static Children>,
    visibility: Option<&'static Visibility>,
    node: Option<&'static Node>,
    computed: Option<&'static ComputedNode>,
}

struct FocusTransition;

impl
    From<(
        &mut Query<'_, '_, (Entity, &mut FocusRing)>,
        &mut Commands<'_, '_>,
        Entity,
        Option<Entity>,
        FocusCause,
        bool,
    )> for FocusTransition
{
    fn from(
        (rings, commands, ring_entity, next, cause, visible): (
            &mut Query<'_, '_, (Entity, &mut FocusRing)>,
            &mut Commands<'_, '_>,
            Entity,
            Option<Entity>,
            FocusCause,
            bool,
        ),
    ) -> Self {
        let Ok((_, mut ring)) = rings.get_mut(ring_entity) else {
            return Self;
        };
        ring.visible = visible;
        if ring.current == next {
            return Self;
        }
        let previous = mem::replace(&mut ring.current, next);
        if let Some(old) = previous {
            commands.trigger(FocusLost { entity: old });
        }
        if let Some(entity) = next {
            commands.trigger(FocusGained { entity, cause });
        }
        Self
    }
}

struct SetTargetFocus;

impl
    From<(
        &Query<'_, '_, &ChildOf>,
        &mut Query<'_, '_, (Entity, &mut FocusRing)>,
        &mut Commands<'_, '_>,
        Entity,
        FocusCause,
        bool,
    )> for SetTargetFocus
{
    fn from(
        (parents, rings, commands, target, cause, visible): (
            &Query<'_, '_, &ChildOf>,
            &mut Query<'_, '_, (Entity, &mut FocusRing)>,
            &mut Commands<'_, '_>,
            Entity,
            FocusCause,
            bool,
        ),
    ) -> Self {
        let mut resolved = None;
        for ancestor in parents.iter_ancestors(target) {
            if rings.contains(ancestor) {
                resolved = Some(ancestor);
                break;
            }
        }
        let ring = resolved.or_else(|| {
            let mut iter = rings.iter();
            let (first, _) = iter.next()?;
            iter.next().is_none().then_some(first)
        });
        if let Some(ring_entity) = ring {
            let _ =
                FocusTransition::from((rings, commands, ring_entity, Some(target), cause, visible));
        }
        Self
    }
}

struct FocusCandidates;

impl
    From<(
        &mut Vec<(usize, i32, usize, Entity)>,
        &Query<'_, '_, &ChildOf>,
        &Query<'_, '_, (Entity, &TabGroup, Option<&Children>)>,
        &Query<'_, '_, FocusNode>,
        Entity,
        Option<Entity>,
    )> for FocusCandidates
{
    fn from(
        (out, parents, groups, nodes, ring_entity, current): (
            &mut Vec<(usize, i32, usize, Entity)>,
            &Query<'_, '_, &ChildOf>,
            &Query<'_, '_, (Entity, &TabGroup, Option<&Children>)>,
            &Query<'_, '_, FocusNode>,
            Entity,
            Option<Entity>,
        ),
    ) -> Self {
        let active_modal = current.and_then(|focused| {
            parents.iter_ancestors(focused).find_map(|ancestor| {
                groups
                    .get(ancestor)
                    .ok()
                    .filter(|(_, group, _)| group.modal)
                    .map(|(entity, _, _)| entity)
            })
        });
        let mut order = 0usize;
        let mut stack = Vec::new();
        if let Some(modal) = active_modal {
            if let Ok((_, _, Some(children))) = groups.get(modal) {
                for &child in children.iter().rev() {
                    stack.push((child, 0usize));
                }
            }
        } else {
            let mut non_modal: Vec<(i32, Entity)> = groups
                .iter()
                .filter(|(_, group, _)| !group.modal)
                .map(|(entity, group, _)| (group.order, entity))
                .collect();
            if non_modal.is_empty() {
                if let Ok(ring_node) = nodes.get(ring_entity)
                    && let Some(children) = ring_node.children
                {
                    for &child in children.iter().rev() {
                        stack.push((child, 0usize));
                    }
                } else {
                    for item in nodes.iter() {
                        let visible = item.visibility.is_none_or(|v| *v == Visibility::Visible)
                            && item.node.is_none_or(|n| n.display != Display::None);
                        if visible
                            && let Some(tab) = item.tab_index
                            && tab.0 >= 0
                        {
                            out.push((0, tab.0, order, item.entity));
                            order += 1;
                        }
                    }
                }
            } else {
                non_modal.sort_by_key(|(group_order, entity)| (*group_order, entity.to_bits()));
                for (rank, (_, group_entity)) in non_modal.into_iter().enumerate().rev() {
                    if let Ok((_, _, Some(children))) = groups.get(group_entity) {
                        for &child in children.iter().rev() {
                            stack.push((child, rank));
                        }
                    }
                }
            }
        }
        while let Some((entity, rank)) = stack.pop() {
            if groups.contains(entity) {
                continue;
            }
            let Ok(item) = nodes.get(entity) else {
                continue;
            };
            let visible = item.visibility.is_none_or(|v| *v == Visibility::Visible)
                && item.node.is_none_or(|n| n.display != Display::None);
            if !visible {
                continue;
            }
            if let Some(tab) = item.tab_index
                && tab.0 >= 0
            {
                out.push((rank, tab.0, order, item.entity));
                order += 1;
            }
            if let Some(children) = item.children {
                for &child in children.iter().rev() {
                    stack.push((child, rank));
                }
            }
        }
        out.sort_by_key(|&(rank, tab, seq, entity)| (rank, tab, seq, entity.to_bits()));
        Self
    }
}

fn attach_session_ring(
    trigger: On<Add<TuiSession>>,
    existing: Query<(), With<FocusRing>>,
    mut commands: Commands,
) {
    let session = trigger.event_target();
    if !existing.contains(session) {
        commands.entity(session).try_insert(FocusRing::default());
    }
}

fn on_auto_added(
    trigger: On<Add<AutoFocus>>,
    parents: Query<&ChildOf>,
    mut rings: Query<(Entity, &mut FocusRing)>,
    mut commands: Commands,
) {
    let _ = SetTargetFocus::from((
        &parents,
        &mut rings,
        &mut commands,
        trigger.event_target(),
        FocusCause::Auto,
        false,
    ));
}

fn on_remove_tab_index(
    trigger: On<Remove<TabIndex>>,
    mut rings: Query<&mut FocusRing>,
    mut commands: Commands,
) {
    let removed = trigger.event_target();
    for mut ring in &mut rings {
        if ring.current == Some(removed) {
            ring.current = None;
            commands.trigger(FocusLost { entity: removed });
        }
    }
}

fn on_request(
    trigger: On<FocusRequest>,
    focusable: Query<(), With<TabIndex>>,
    parents: Query<&ChildOf>,
    mut rings: Query<(Entity, &mut FocusRing)>,
    mut commands: Commands,
) {
    if !focusable.contains(trigger.target) {
        return;
    }
    let _ = SetTargetFocus::from((
        &parents,
        &mut rings,
        &mut commands,
        trigger.target,
        trigger.cause,
        matches!(trigger.cause, FocusCause::Navigated),
    ));
}

fn on_clear(
    trigger: On<FocusClear>,
    mut rings: Query<(Entity, &mut FocusRing)>,
    mut commands: Commands,
) {
    let _ = FocusTransition::from((
        &mut rings,
        &mut commands,
        trigger.ring,
        None,
        FocusCause::Navigated,
        false,
    ));
}

fn on_navigate(
    trigger: On<FocusNavigate>,
    parents: Query<&ChildOf>,
    groups: Query<(Entity, &TabGroup, Option<&Children>)>,
    nodes: Query<FocusNode>,
    mut rings: Query<(Entity, &mut FocusRing)>,
    mut commands: Commands,
) {
    let Ok((_, ring)) = rings.get(trigger.ring) else {
        return;
    };
    let current = ring.current;
    let mut candidates = Vec::new();
    let args = (
        &mut candidates,
        &parents,
        &groups,
        &nodes,
        trigger.ring,
        current,
    );
    let _ = FocusCandidates::from(args);
    if candidates.is_empty() {
        return;
    }
    let next = match trigger.direction {
        FocusDirection::Next
        | FocusDirection::Previous
        | FocusDirection::First
        | FocusDirection::Last => {
            let count = candidates.len();
            let pos = current.and_then(|focused| {
                candidates
                    .iter()
                    .position(|&(_, _, _, entity)| entity == focused)
            });
            let index = match (pos, trigger.direction) {
                (Some(idx), FocusDirection::Next) => (idx + 1) % count,
                (Some(idx), FocusDirection::Previous) => (idx + count - 1) % count,
                (None, FocusDirection::Next) | (_, FocusDirection::First) => 0,
                (None, FocusDirection::Previous) | (_, FocusDirection::Last) => count - 1,
                _ => return,
            };
            candidates.get(index).map(|&(_, _, _, entity)| entity)
        }
        FocusDirection::North
        | FocusDirection::South
        | FocusDirection::East
        | FocusDirection::West => match current {
            None => candidates
                .iter()
                .find_map(|&(_, _, _, entity)| {
                    nodes
                        .get(entity)
                        .ok()
                        .and_then(|item| item.computed.map(|_| entity))
                })
                .or_else(|| candidates.first().map(|&(_, _, _, entity)| entity)),
            Some(origin) => {
                let Some(origin_center) = nodes
                    .get(origin)
                    .ok()
                    .and_then(|item| item.computed)
                    .map(|computed| computed.center)
                else {
                    return;
                };
                let mut best: Option<(f32, u64, Entity)> = None;
                for &(_, _, _, entity) in &candidates {
                    if entity == origin {
                        continue;
                    }
                    let Some(computed) = nodes.get(entity).ok().and_then(|i| i.computed) else {
                        continue;
                    };
                    let delta = computed.center - origin_center;
                    let (primary, perp) = match trigger.direction {
                        FocusDirection::East if delta.x > 0.0 => (delta.x, delta.y.abs()),
                        FocusDirection::West if delta.x < 0.0 => (-delta.x, delta.y.abs()),
                        FocusDirection::South if delta.y > 0.0 => (delta.y, delta.x.abs()),
                        FocusDirection::North if delta.y < 0.0 => (-delta.y, delta.x.abs()),
                        _ => continue,
                    };
                    let score = primary + perp * 2.0;
                    if !score.is_finite() {
                        continue;
                    }
                    let bits = entity.to_bits();
                    if best.is_none_or(|(s, b, _)| score < s || (score == s && bits < b)) {
                        best = Some((score, bits, entity));
                    }
                }
                best.map(|(_, _, entity)| entity)
            }
        },
    };
    if let Some(target) = next {
        let _ = FocusTransition::from((
            &mut rings,
            &mut commands,
            trigger.ring,
            Some(target),
            FocusCause::Navigated,
            true,
        ));
    }
}
