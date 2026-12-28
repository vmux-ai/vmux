use bevy_app::{App, Plugin};
use bevy_ecs::hierarchy::{ChildOf, Children};
use bevy_ecs::prelude::{Add, Commands, Component, Entity, EntityEvent, On, Query, Remove, With};
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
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

#[derive(SystemParam)]
struct RingAccess<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    rings: Query<'w, 's, (Entity, &'static mut FocusRing)>,
    commands: Commands<'w, 's>,
}

impl RingAccess<'_, '_> {
    fn resolve(&self, target: Entity) -> Option<Entity> {
        for ancestor in self.parents.iter_ancestors(target) {
            if self.rings.contains(ancestor) {
                return Some(ancestor);
            }
        }
        let mut iter = self.rings.iter();
        let (first, _) = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        Some(first)
    }

    fn set_for_target(&mut self, target: Entity, cause: FocusCause, visible: bool) {
        let Some(ring_entity) = self.resolve(target) else {
            return;
        };
        self.transition(ring_entity, Some(target), cause, visible);
    }

    fn transition(
        &mut self,
        ring_entity: Entity,
        next: Option<Entity>,
        cause: FocusCause,
        visible: bool,
    ) {
        let Ok((_, mut ring)) = self.rings.get_mut(ring_entity) else {
            return;
        };
        ring.visible = visible;
        if ring.current == next {
            return;
        }
        let previous = std::mem::replace(&mut ring.current, next);
        if let Some(old) = previous {
            self.commands.trigger(FocusLost { entity: old });
        }
        if let Some(entity) = next {
            self.commands.trigger(FocusGained { entity, cause });
        }
    }
}

#[derive(SystemParam)]
struct FocusGraph<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    groups: Query<'w, 's, (Entity, &'static TabGroup, Option<&'static Children>)>,
    nodes: Query<'w, 's, FocusNode>,
}

impl FocusGraph<'_, '_> {
    fn candidates(
        &self,
        ring_entity: Entity,
        current: Option<Entity>,
    ) -> Vec<(usize, i32, usize, Entity)> {
        let active_modal = current.and_then(|focused| {
            self.parents.iter_ancestors(focused).find_map(|ancestor| {
                self.groups
                    .get(ancestor)
                    .ok()
                    .filter(|(_, group, _)| group.modal)
                    .map(|(entity, _, _)| entity)
            })
        });
        let mut out = Vec::new();
        let mut order = 0usize;
        if let Some(modal) = active_modal {
            if let Ok((_, _, Some(children))) = self.groups.get(modal) {
                for &child in children.iter() {
                    self.gather(child, 0, &mut order, &mut out);
                }
            }
        } else {
            let mut non_modal: Vec<(i32, Entity)> = self
                .groups
                .iter()
                .filter(|(_, group, _)| !group.modal)
                .map(|(entity, group, _)| (group.order, entity))
                .collect();
            if non_modal.is_empty() {
                if let Ok(ring_node) = self.nodes.get(ring_entity)
                    && let Some(children) = ring_node.children
                {
                    for &child in children.iter() {
                        self.gather(child, 0, &mut order, &mut out);
                    }
                } else {
                    for item in self.nodes.iter() {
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
                for (rank, (_, group_entity)) in non_modal.into_iter().enumerate() {
                    if let Ok((_, _, Some(children))) = self.groups.get(group_entity) {
                        for &child in children.iter() {
                            self.gather(child, rank, &mut order, &mut out);
                        }
                    }
                }
            }
        }
        out.sort_by_key(|&(rank, tab, seq, entity)| (rank, tab, seq, entity.to_bits()));
        out
    }

    fn gather(
        &self,
        entity: Entity,
        rank: usize,
        order: &mut usize,
        out: &mut Vec<(usize, i32, usize, Entity)>,
    ) {
        if self.groups.contains(entity) {
            return;
        }
        let Ok(item) = self.nodes.get(entity) else {
            return;
        };
        let visible = item.visibility.is_none_or(|v| *v == Visibility::Visible)
            && item.node.is_none_or(|n| n.display != Display::None);
        if !visible {
            return;
        }
        if let Some(tab) = item.tab_index
            && tab.0 >= 0
        {
            out.push((rank, tab.0, *order, item.entity));
            *order += 1;
        }
        if let Some(children) = item.children {
            for &child in children.iter() {
                self.gather(child, rank, order, out);
            }
        }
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

fn on_auto_added(trigger: On<Add<AutoFocus>>, mut access: RingAccess) {
    access.set_for_target(trigger.event_target(), FocusCause::Auto, false);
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
    mut access: RingAccess,
) {
    if !focusable.contains(trigger.target) {
        return;
    }
    let visible = matches!(trigger.cause, FocusCause::Navigated);
    access.set_for_target(trigger.target, trigger.cause, visible);
}

fn on_clear(trigger: On<FocusClear>, mut access: RingAccess) {
    access.transition(trigger.ring, None, FocusCause::Navigated, false);
}

fn on_navigate(trigger: On<FocusNavigate>, graph: FocusGraph, mut access: RingAccess) {
    let Ok((_, ring)) = access.rings.get(trigger.ring) else {
        return;
    };
    let current = ring.current;
    let candidates = graph.candidates(trigger.ring, current);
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
                    graph
                        .nodes
                        .get(entity)
                        .ok()
                        .and_then(|item| item.computed.map(|_| entity))
                })
                .or_else(|| candidates.first().map(|&(_, _, _, entity)| entity)),
            Some(origin) => {
                let Some(origin_center) = graph
                    .nodes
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
                    let Some(computed) = graph.nodes.get(entity).ok().and_then(|i| i.computed)
                    else {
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
                    let replace = match best {
                        None => true,
                        Some((best_score, best_bits, _)) => {
                            score < best_score || (score == best_score && bits < best_bits)
                        }
                    };
                    if replace {
                        best = Some((score, bits, entity));
                    }
                }
                best.map(|(_, _, entity)| entity)
            }
        },
    };
    if let Some(target) = next {
        access.transition(trigger.ring, Some(target), FocusCause::Navigated, true);
    }
}
