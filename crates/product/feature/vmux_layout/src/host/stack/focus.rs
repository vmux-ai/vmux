use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageMetadata};

use crate::active_pane::{ActiveStack, ProfileId};
use crate::host::command::LayoutRequestSet;
use crate::host::swap::SiblingOrder;
use crate::host::target::SiblingDirection;
use crate::pane::{Pane, PaneSplit, PendingCursorWarp};
use crate::presentation::Retiring;
use crate::tab::Tab;

use super::request::{FocusRequest, MoveRequest};
use super::{ComputeFocusSet, FocusPhase, ShiftPhase, Stack};

pub(super) struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_command::CommandMessagePlugin {
            registrations: &[FocusRequest::COMMAND_MESSAGE, MoveRequest::COMMAND_MESSAGE],
        })
        .add_message::<FocusRequest>()
        .add_message::<MoveRequest>()
        .add_message::<crate::presentation::FocusChanged>()
        .add_systems(Update, focus.in_set(FocusPhase))
        .add_systems(Update, shift.in_set(ShiftPhase))
        .add_systems(
            Update,
            compute
                .in_set(ComputeFocusSet)
                .after(LayoutRequestSet::Handle)
                .after(crate::window::TabLayoutSpawnSet)
                .after(crate::active::ActiveSystemSet::Descendants)
                .after(crate::space::CurrentSpaceSet)
                .before(vmux_ecs::PageOpenSet::ResolveTarget),
        );
    }
}

#[derive(SystemParam)]
pub struct ActiveTabParam<'w, 's> {
    tabs: Query<'w, 's, (Entity, &'static LastActivatedAt), (With<Tab>, Without<Retiring>)>,
    active_tabs: Query<'w, 's, Entity, (With<Tab>, With<Active>, Without<Retiring>)>,
    focused_space: crate::space::FocusedSpace<'w, 's>,
    spaces: Query<'w, 's, (), With<crate::space::Space>>,
    child_of: Query<'w, 's, &'static ChildOf>,
}

impl ActiveTabParam<'_, '_> {
    pub fn get(&self) -> Option<Entity> {
        let Some(active_space) = self.focused_space.entity() else {
            if !self.spaces.is_empty() {
                return None;
            }
            return self.active_tabs.iter().next().or_else(|| {
                vmux_ecs::LastActivatedAtOps::latest(
                    self.tabs
                        .iter()
                        .map(|(entity, activated_at)| (entity, *activated_at)),
                )
            });
        };
        if let Some(active) = self.active_tabs.iter().find(|&tab| {
            self.child_of
                .get(tab)
                .is_ok_and(|parent| parent.parent() == active_space)
        }) {
            return Some(active);
        }
        vmux_ecs::LastActivatedAtOps::latest(
            self.tabs
                .iter()
                .filter(|(tab, _)| {
                    self.child_of
                        .get(*tab)
                        .is_ok_and(|parent| parent.parent() == active_space)
                })
                .map(|(entity, activated_at)| (entity, *activated_at)),
        )
    }
}

#[derive(SystemParam)]
pub struct LayoutFocus<'w, 's> {
    pub(super) all_children: Query<'w, 's, &'static Children>,
    leaf_panes: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>)>,
    active_panes: Query<'w, 's, (), (With<Pane>, With<Active>)>,
    split_panes: Query<'w, 's, (), With<PaneSplit>>,
    pane_activity: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
    pub(super) pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    active_stacks: Query<'w, 's, (), (With<Stack>, With<Active>, Without<Retiring>)>,
    stack_activity:
        Query<'w, 's, (Entity, &'static LastActivatedAt), (With<Stack>, Without<Retiring>)>,
    stack_metadata: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, (), (With<Tab>, Without<Retiring>)>,
}

impl LayoutFocus<'_, '_> {
    pub(super) fn is_only_startup_stack(&self, stack: Entity, startup_url: &str) -> bool {
        if self.stack_activity.iter().count() != 1 {
            return false;
        }
        self.stack_metadata.get(stack).is_ok_and(|metadata| {
            metadata.url.trim_end_matches('/') == startup_url.trim_end_matches('/')
        })
    }

    fn collect_leaf_panes(&self, root: Entity, result: &mut Vec<Entity>) {
        if self.leaf_panes.contains(root) {
            result.push(root);
        }
        if let Ok(children) = self.all_children.get(root) {
            for child in children.iter() {
                self.collect_leaf_panes(child, result);
            }
        }
    }

    pub fn is_leaf(&self, entity: Entity) -> bool {
        self.leaf_panes.contains(entity)
    }

    pub fn leaf_count(&self) -> usize {
        self.leaf_panes.iter().count()
    }

    pub fn leaves(&self, root: Entity) -> Vec<Entity> {
        let mut panes = Vec::new();
        self.collect_leaf_panes(root, &mut panes);
        panes
    }

    pub fn pane(&self, tab: Entity) -> Option<Entity> {
        let panes = self.leaves(tab);
        if let Some(active) = panes
            .iter()
            .copied()
            .find(|pane| self.pane_is_active(*pane, tab))
        {
            return Some(active);
        }
        vmux_ecs::LastActivatedAtOps::latest(
            panes
                .iter()
                .filter_map(|&entity| self.pane_activity.get(entity).ok())
                .map(|(entity, activated_at)| (entity, *activated_at)),
        )
    }

    pub fn stack(&self, pane: Entity) -> Option<Entity> {
        self.pane_children.get(pane).ok().and_then(|children| {
            if let Some(active) = children
                .iter()
                .find(|entity| self.active_stacks.contains(*entity))
            {
                return Some(active);
            }
            vmux_ecs::LastActivatedAtOps::latest(
                children
                    .iter()
                    .filter_map(|entity| self.stack_activity.get(entity).ok())
                    .map(|(entity, activated_at)| (entity, *activated_at)),
            )
        })
    }

    fn pane_is_active(&self, pane: Entity, tab: Entity) -> bool {
        let mut current = pane;
        for _ in 0..32 {
            let Ok(parent) = self.parents.get(current) else {
                return false;
            };
            if parent.parent() == tab {
                return true;
            }
            if self.split_panes.contains(parent.parent()) && !self.active_panes.contains(current) {
                return false;
            }
            current = parent.parent();
        }
        false
    }

    pub fn resolve(
        &self,
        active_tab: Option<Entity>,
    ) -> (Option<Entity>, Option<Entity>, Option<Entity>) {
        let pane = active_tab.and_then(|tab| self.pane(tab));
        let stack = pane.and_then(|pane| self.stack(pane));
        (active_tab, pane, stack)
    }

    pub fn tab_of(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        for _ in 0..32 {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.parent();
        }
        None
    }

    pub(super) fn focus_stack(&self, stack: Entity, commands: &mut Commands) {
        commands.trigger(vmux_ecs::ActivateRequest { entity: stack });
    }
}

fn compute(
    mut profiles: Query<(&ProfileId, &mut ActiveStack)>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    mut changes: MessageWriter<crate::presentation::FocusChanged>,
    mut commands: Commands,
) {
    let tab = active_tab_param.get();
    let (_, pane, stack) = focus.resolve(tab);
    let next = ActiveStack { tab, pane, stack };
    for (profile, mut active) in &mut profiles {
        if profile.agent.is_none() {
            if *active != next {
                changes.write(crate::presentation::FocusChanged {
                    previous: *active,
                    current: next,
                });
                *active = next;
            }
            return;
        }
    }
    changes.write(crate::presentation::FocusChanged {
        previous: ActiveStack::default(),
        current: next,
    });
    commands.spawn(next.local_bundle());
}

fn focus(
    mut reader: MessageReader<FocusRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, (With<Stack>, Without<Retiring>)>,
    mut commands: Commands,
) {
    let requests: Vec<_> = reader.read().copied().collect();
    if requests.is_empty() {
        return;
    }
    let (active_tab, active_pane, active_stack) = focus.resolve(active_tab_param.get());
    let Some(active_tab) = active_tab else {
        return;
    };
    let mut stacks = Vec::new();
    for pane in focus.leaves(active_tab) {
        if let Ok(children) = focus.pane_children.get(pane) {
            for child in children.iter() {
                if stack_q.contains(child) {
                    stacks.push((pane, child));
                }
            }
        }
    }
    if stacks.len() < 2 {
        return;
    }
    let Some(mut current) = stacks
        .iter()
        .position(|&(_, stack)| Some(stack) == active_stack)
    else {
        return;
    };
    for request in requests {
        current = if request.0 == SiblingDirection::Next {
            (current + 1) % stacks.len()
        } else {
            (current + stacks.len() - 1) % stacks.len()
        };
    }
    let (target_pane, target_stack) = stacks[current];
    commands.trigger(vmux_ecs::ActivateRequest {
        entity: target_stack,
    });
    if active_pane != Some(target_pane) {
        commands.entity(target_pane).insert(PendingCursorWarp);
    }
}

fn shift(
    mut reader: MessageReader<MoveRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_q: Query<Entity, (With<Stack>, Without<Retiring>)>,
    mut order: SiblingOrder,
) {
    for request in reader.read() {
        let (_, active_pane, active_stack) = focus.resolve(active_tab_param.get());
        let Some(pane) = active_pane else {
            continue;
        };
        let Some(stack) = active_stack else {
            continue;
        };
        let Ok(children) = focus.pane_children.get(pane) else {
            continue;
        };
        let kind_positions: Vec<usize> = children
            .iter()
            .enumerate()
            .filter(|(_, entity)| stack_q.contains(*entity))
            .map(|(index, _)| index)
            .collect();
        let Some(active_index) = SiblingOrder::index(stack, children, &kind_positions) else {
            continue;
        };
        let pair = if request.0 == SiblingDirection::Previous {
            SiblingOrder::previous(active_index)
        } else {
            SiblingOrder::next(active_index, kind_positions.len())
        };
        if let Some((left, right)) = pair {
            order.swap(pane, &kind_positions, left, right);
        }
    }
}
