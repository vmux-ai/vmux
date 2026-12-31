use std::ops::Deref;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::system::SystemParam;
use bevy_reflect::Reflect;
use vmux_ecs::{ActivateRequest, Active, LastActivatedAt, PageMetadata};
use vmux_flex::prelude::*;

use super::pane::{LeafPane, Pane, PaneSplit, SiblingDirection};
use super::space::{FocusedSpace, Space};
use super::surface::Current;
use super::tab::{Layer, LiveTab, Retiring};

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::stack"]
#[require(LastActivatedAt, Layer, Current)]
pub struct Stack {
    pub scroll_x: f32,
    pub scroll_y: f32,
}

#[derive(QueryFilter)]
pub struct LiveStack {
    _stack: With<Stack>,
    _not_retiring: Without<Retiring>,
}

#[derive(Bundle)]
pub struct StackBundle {
    pub stack: Stack,
    pub current: Current,
    pub metadata: PageMetadata,
    pub node: Node,
}

impl Default for StackBundle {
    fn default() -> Self {
        Self {
            stack: Stack::default(),
            current: Current::default(),
            metadata: PageMetadata::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
        }
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRequest(pub SiblingDirection);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveRequest(pub SiblingDirection);

#[derive(Message, Clone, Copy)]
pub struct CloseStackRequest {
    pub stack: Entity,
    pub reason: CloseStackReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseStackReason {
    ByUser,
    Tidying,
    ResetPane,
}

#[derive(Component, Clone, Default, PartialEq, Eq, Hash, Debug)]
pub struct ProfileId {
    pub agent: Option<String>,
}

impl From<String> for ProfileId {
    fn from(id: String) -> Self {
        Self { agent: Some(id) }
    }
}

impl From<&str> for ProfileId {
    fn from(id: &str) -> Self {
        Self {
            agent: Some(id.to_string()),
        }
    }
}

#[derive(Component, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct ActiveStack {
    pub tab: Option<Entity>,
    pub pane: Option<Entity>,
    pub stack: Option<Entity>,
}

#[derive(Bundle)]
pub struct LocalActiveStackBundle {
    pub name: Name,
    pub profile: ProfileId,
    pub active: ActiveStack,
}

impl From<ActiveStack> for LocalActiveStackBundle {
    fn from(active: ActiveStack) -> Self {
        Self {
            name: Name::new("Local active pane"),
            profile: ProfileId::default(),
            active,
        }
    }
}

const EMPTY_ACTIVE_STACK: ActiveStack = ActiveStack {
    tab: None,
    pane: None,
    stack: None,
};

#[derive(SystemParam)]
pub struct FocusedStack<'w, 's> {
    profiles: Query<'w, 's, (&'static ProfileId, Ref<'static, ActiveStack>)>,
    stacks: Query<'w, 's, (), (With<Stack>, Without<Retiring>)>,
    panes: Query<'w, 's, (), With<Pane>>,
}

impl FocusedStack<'_, '_> {
    pub fn as_ref(&self) -> Option<&ActiveStack> {
        self.profiles
            .iter()
            .find_map(|(profile, active)| profile.agent.is_none().then_some(active.into_inner()))
    }

    pub fn as_deref(&self) -> Option<&ActiveStack> {
        self.as_ref()
    }

    pub fn is_changed(&self) -> bool {
        self.profiles
            .iter()
            .find_map(|(profile, active)| profile.agent.is_none().then_some(active.is_changed()))
            .unwrap_or(false)
    }

    pub fn live_stack(&self) -> Option<Entity> {
        self.as_ref()
            .and_then(|active| active.stack)
            .filter(|stack| self.stacks.contains(*stack))
    }

    pub fn live_pane(&self) -> Option<Entity> {
        self.as_ref()
            .and_then(|active| active.pane)
            .filter(|pane| self.panes.contains(*pane))
    }

    pub fn get(&self, profile: &ProfileId) -> Option<ActiveStack> {
        self.profiles
            .iter()
            .find_map(|(candidate, active)| (candidate == profile).then_some(*active))
    }

    pub fn local(&self) -> ActiveStack {
        self.get(&ProfileId::default()).unwrap_or_default()
    }

    pub fn agent_in_pane(&self, pane: Entity) -> Option<(&str, ActiveStack)> {
        self.profiles.iter().find_map(|(profile, active)| {
            let id = profile.agent.as_deref()?;
            (active.pane == Some(pane)).then_some((id, *active))
        })
    }
}

impl Deref for FocusedStack<'_, '_> {
    type Target = ActiveStack;

    fn deref(&self) -> &Self::Target {
        self.as_ref().unwrap_or(&EMPTY_ACTIVE_STACK)
    }
}

#[derive(Message, Clone)]
pub struct ActivatePane {
    pub profile: ProfileId,
    pub active: ActiveStack,
}

#[derive(SystemParam)]
pub struct ActiveTabParam<'w, 's> {
    tabs: Query<'w, 's, (Entity, &'static LastActivatedAt), LiveTab>,
    active_tabs: Query<'w, 's, Entity, (LiveTab, With<Active>)>,
    focused_space: FocusedSpace<'w, 's>,
    spaces: Query<'w, 's, (), With<Space>>,
    child_of: Query<'w, 's, &'static ChildOf>,
}

impl ActiveTabParam<'_, '_> {
    pub fn get(&self) -> Option<Entity> {
        let Some(active_space) = self.focused_space.entity() else {
            if !self.spaces.is_empty() {
                return None;
            }
            return self.active_tabs.iter().next().or_else(|| {
                (self
                    .tabs
                    .iter()
                    .map(|(entity, activated_at)| (entity, *activated_at)))
                .max_by_key(|(_, activated_at)| activated_at.0)
                .map(|(entity, _)| entity)
            });
        };
        if let Some(active) = self.active_tabs.iter().find(|&tab| {
            self.child_of
                .get(tab)
                .is_ok_and(|parent| parent.parent() == active_space)
        }) {
            return Some(active);
        }
        (self
            .tabs
            .iter()
            .filter(|(tab, _)| {
                self.child_of
                    .get(*tab)
                    .is_ok_and(|parent| parent.parent() == active_space)
            })
            .map(|(entity, activated_at)| (entity, *activated_at)))
        .max_by_key(|(_, activated_at)| activated_at.0)
        .map(|(entity, _)| entity)
    }
}

#[derive(SystemParam)]
pub struct LayoutFocus<'w, 's> {
    pub all_children: Query<'w, 's, &'static Children>,
    leaf_panes: Query<'w, 's, Entity, LeafPane>,
    active_panes: Query<'w, 's, (), (With<Pane>, With<Active>)>,
    split_panes: Query<'w, 's, (), With<PaneSplit>>,
    pane_activity: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
    pub pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    active_stacks: Query<'w, 's, (), (LiveStack, With<Active>)>,
    stack_activity: Query<'w, 's, (Entity, &'static LastActivatedAt), LiveStack>,
    stack_metadata: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, (), LiveTab>,
}

impl LayoutFocus<'_, '_> {
    pub fn is_only_startup_stack(&self, stack: Entity, startup_url: &str) -> bool {
        self.stack_activity.iter().count() == 1
            && self.stack_metadata.get(stack).is_ok_and(|metadata| {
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
        panes
            .iter()
            .copied()
            .find(|pane| self.pane_is_active(*pane, tab))
            .or_else(|| {
                (panes
                    .iter()
                    .filter_map(|&e| self.pane_activity.get(e).ok())
                    .map(|(e, ts)| (e, *ts)))
                .max_by_key(|(_, activated_at)| activated_at.0)
                .map(|(entity, _)| entity)
            })
    }

    pub fn stack(&self, pane: Entity) -> Option<Entity> {
        let children = self.pane_children.get(pane).ok()?;
        children
            .iter()
            .find(|e| self.active_stacks.contains(*e))
            .or_else(|| {
                (children
                    .iter()
                    .filter_map(|e| self.stack_activity.get(e).ok())
                    .map(|(e, ts)| (e, *ts)))
                .max_by_key(|(_, activated_at)| activated_at.0)
                .map(|(entity, _)| entity)
            })
    }

    fn pane_is_active(&self, mut current: Entity, tab: Entity) -> bool {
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
        (active_tab, pane, pane.and_then(|pane| self.stack(pane)))
    }

    pub fn tab_of(&self, mut current: Entity) -> Option<Entity> {
        for _ in 0..32 {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.parent();
        }
        None
    }

    pub fn focus_stack(&self, stack: Entity, commands: &mut Commands) {
        commands.trigger(ActivateRequest { entity: stack });
    }
}
