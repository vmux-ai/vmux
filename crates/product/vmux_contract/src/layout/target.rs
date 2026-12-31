use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::ProcessId;
use vmux_api::layout::{NodeId, NodeKind};
use vmux_api::protocol::ResolvedTarget;
use vmux_api::target::TargetSpec;
use vmux_ecs::Active;

use super::pane::{LeafPane, Pane, PaneSplit};
use super::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use super::stack::{FocusedStack, Stack};
use super::tab::Tab;
use super::window::{FocusedWindow, WindowHierarchy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutTargetError {
    SpaceNotFound(String),
    SpaceNotActive(String),
    NoOpenTabs,
    WindowIndexOutOfRange(String),
    WindowNotFound(String),
    TabHasNoPanes,
    PaneIndexOutOfRange(String),
    PaneNotFound(String),
}

impl fmt::Display for LayoutTargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpaceNotFound(key) => write!(f, "target space not found: {key}"),
            Self::SpaceNotActive(key) => {
                write!(f, "target space '{key}' is not active; switch to it first")
            }
            Self::NoOpenTabs => f.write_str("layout has no open tabs"),
            Self::WindowIndexOutOfRange(key) => {
                write!(f, "target window index out of range: {key}")
            }
            Self::WindowNotFound(key) => write!(f, "target window not found: {key}"),
            Self::TabHasNoPanes => f.write_str("target tab has no panes"),
            Self::PaneIndexOutOfRange(key) => write!(f, "target pane index out of range: {key}"),
            Self::PaneNotFound(key) => write!(f, "target pane not found: {key}"),
        }
    }
}

impl Error for LayoutTargetError {}

impl From<LayoutTargetError> for String {
    fn from(error: LayoutTargetError) -> Self {
        error.to_string()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedLayoutTarget {
    pub space: Option<Entity>,
    pub space_id: Option<String>,
    pub tab: Option<Entity>,
    pub tab_index: Option<u8>,
    pub pane: Option<Entity>,
    pub stack: Option<Entity>,
    pub process_id: Option<ProcessId>,
}

impl From<&ResolvedLayoutTarget> for ResolvedTarget {
    fn from(value: &ResolvedLayoutTarget) -> Self {
        Self {
            space_id: value.space_id.clone(),
            tab_id: value
                .tab
                .map(|entity| NodeId(NodeKind::Tab, entity.to_bits()).to_string()),
            tab_index: value.tab_index,
            pane_id: value
                .pane
                .map(|entity| NodeId(NodeKind::Pane, entity.to_bits()).to_string()),
            stack_id: value
                .stack
                .map(|entity| NodeId(NodeKind::Stack, entity.to_bits()).to_string()),
            process_id: value.process_id,
        }
    }
}

#[derive(SystemParam)]
pub struct SpaceTargets<'w, 's> {
    spaces:
        Query<'w, 's, (Entity, &'static SpaceId, Option<&'static Name>, Has<Active>), With<Space>>,
    focused_space: FocusedSpace<'w, 's>,
    focused_window: FocusedWindow<'w, 's>,
    window_hierarchy: WindowHierarchy<'w, 's>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
}

impl SpaceTargets<'_, '_> {
    fn resolve(
        &self,
        session_key: Option<&str>,
        require_active: bool,
        anchor_stack: Option<Entity>,
    ) -> Result<Option<(Entity, String)>, LayoutTargetError> {
        let Some(key) = session_key else {
            let entity = anchor_stack
                .and_then(|stack| self.space_hierarchy.get(stack))
                .or_else(|| self.focused_space.entity());
            return Ok(entity.and_then(|entity| {
                self.spaces
                    .get(entity)
                    .ok()
                    .map(|(_, id, _, _)| (entity, id.0.clone()))
            }));
        };
        let focused_win = self.focused_window.entity();
        let all: Vec<_> = self
            .spaces
            .iter()
            .map(|(entity, id, name, active)| {
                let in_win =
                    focused_win.is_some_and(|fw| self.window_hierarchy.get(entity) == Some(fw));
                (
                    entity,
                    id.0.as_str(),
                    name.map(Name::as_str),
                    active,
                    in_win,
                )
            })
            .collect();
        let find_in = |only_focused: bool| {
            let iter = || all.iter().filter(move |row| !only_focused || row.4);
            iter()
                .find(|row| row.1 == key)
                .or_else(|| iter().find(|row| row.1.eq_ignore_ascii_case(key)))
                .or_else(|| iter().find(|row| row.2 == Some(key)))
                .or_else(|| {
                    iter().find(|row| row.2.is_some_and(|name| name.eq_ignore_ascii_case(key)))
                })
                .copied()
        };
        let found = if focused_win.is_some() {
            find_in(true).or_else(|| find_in(false))
        } else {
            find_in(false)
        };
        let Some((entity, id, _, active, in_win)) = found else {
            return Err(LayoutTargetError::SpaceNotFound(key.to_string()));
        };
        let is_active = if focused_win.is_some() {
            in_win && active
        } else {
            active
        };
        if require_active && !is_active {
            return Err(LayoutTargetError::SpaceNotActive(key.to_string()));
        }
        Ok(Some((entity, id.to_string())))
    }

    fn space_of(&self, entity: Entity) -> Option<(Entity, String)> {
        let space = self.space_hierarchy.get(entity)?;
        let (_, id, _, _) = self.spaces.get(space).ok()?;
        Some((space, id.0.clone()))
    }
}

#[derive(SystemParam)]
pub struct TabTargets<'w, 's> {
    tabs: Query<'w, 's, (Entity, &'static Tab, Has<Active>)>,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
}

impl TabTargets<'_, '_> {
    fn ordered(&self, space: Option<Entity>) -> Vec<(Entity, &str, bool)> {
        let mut ordered: Vec<(Entity, &str, bool)> = self
            .tabs
            .iter()
            .filter(|(entity, _, _)| {
                space.is_none_or(|space| self.space_hierarchy.get(*entity) == Some(space))
            })
            .map(|(entity, tab, active)| (entity, tab.name.as_str(), active))
            .collect();
        ordered.sort_by_key(|(entity, _, _)| self.ordinal(*entity));
        ordered
    }

    fn ordinal(&self, entity: Entity) -> (Option<Entity>, usize, Entity) {
        let parent = self.parents.get(entity).ok().map(ChildOf::parent);
        let order = parent
            .and_then(|parent| self.children.get(parent).ok())
            .and_then(|children| children.iter().position(|child| child == entity))
            .unwrap_or(usize::MAX);
        (parent, order, entity)
    }

    fn select(
        &self,
        tabs: &[(Entity, &str, bool)],
        key: Option<&str>,
        focused_tab: Option<Entity>,
    ) -> Result<(usize, Entity), LayoutTargetError> {
        let Some(key) = key else {
            return Ok(tabs
                .iter()
                .enumerate()
                .find(|(_, (entity, _, _))| Some(*entity) == focused_tab)
                .or_else(|| tabs.iter().enumerate().find(|(_, (_, _, active))| *active))
                .map(|(idx, (entity, _, _))| (idx, *entity))
                .unwrap_or((0, tabs[0].0)));
        };
        if let Some((idx, (entity, _, _))) = tabs
            .iter()
            .enumerate()
            .find(|(_, (entity, _, _))| NodeId(NodeKind::Tab, entity.to_bits()).to_string() == key)
        {
            return Ok((idx, *entity));
        }
        if let Ok(index) = key.parse::<usize>() {
            return tabs
                .get(index)
                .map(|(entity, _, _)| (index, *entity))
                .ok_or_else(|| LayoutTargetError::WindowIndexOutOfRange(key.to_string()));
        }
        tabs.iter()
            .enumerate()
            .find(|(_, (_, name, _))| name.eq_ignore_ascii_case(key))
            .map(|(idx, (entity, _, _))| (idx, *entity))
            .ok_or_else(|| LayoutTargetError::WindowNotFound(key.to_string()))
    }

    fn resolve_standalone(
        &self,
        ordered: &[(Entity, &str, bool)],
        key: &str,
        search_all_spaces: bool,
        panes: &PaneTargets,
        stacks: &StackTargets,
        spaces: &SpaceTargets,
        space_pair: &mut Option<(Entity, String)>,
    ) -> Result<(usize, Entity), LayoutTargetError> {
        if let Some(found) = ordered
            .iter()
            .enumerate()
            .find(|(_, (entity, _, _))| panes.tab_contains_object(*entity, key, stacks))
        {
            return Ok((found.0, found.1.0));
        }
        if !search_all_spaces {
            return Err(LayoutTargetError::PaneNotFound(key.to_string()));
        }
        let all_tabs = self.ordered(None);
        let Some((tab, _, _)) = all_tabs
            .into_iter()
            .find(|(entity, _, _)| panes.tab_contains_object(*entity, key, stacks))
        else {
            return Err(LayoutTargetError::PaneNotFound(key.to_string()));
        };
        *space_pair = spaces.space_of(tab);
        let space_tabs = self.ordered(space_pair.as_ref().map(|(entity, _)| *entity));
        let idx = space_tabs
            .iter()
            .position(|(entity, _, _)| *entity == tab)
            .unwrap_or(0);
        Ok((idx, tab))
    }
}

#[derive(SystemParam)]
pub struct StackTargets<'w, 's> {
    stacks: Query<'w, 's, (), With<Stack>>,
    process_ids: Query<'w, 's, (&'static ProcessId, &'static ChildOf)>,
    children: Query<'w, 's, &'static Children>,
}

impl StackTargets<'_, '_> {
    fn pane_stacks(&self, pane: Entity) -> Vec<Entity> {
        self.children
            .get(pane)
            .map(|children| {
                children
                    .iter()
                    .filter(|child| self.stacks.contains(*child))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn process_id(&self, stack: Entity) -> Option<ProcessId> {
        self.process_ids
            .iter()
            .find_map(|(pid, parent)| (parent.parent() == stack).then_some(*pid))
    }

    fn anchor_stack(&self, anchor: ProcessId) -> Option<Entity> {
        self.process_ids
            .iter()
            .find_map(|(pid, parent)| (*pid == anchor).then_some(parent.parent()))
    }

    fn matching_stack(&self, pane: Entity, key: &str, pid: Option<ProcessId>) -> Option<Entity> {
        self.pane_stacks(pane).into_iter().find(|&stack| {
            NodeId(NodeKind::Stack, stack.to_bits()).to_string() == key
                || (pid.is_some() && self.process_id(stack) == pid)
        })
    }

    fn pick(
        &self,
        pane: Entity,
        explicit_stack: Option<Entity>,
        focused_stack: Option<Entity>,
    ) -> (Option<Entity>, Option<ProcessId>) {
        if let Some(stack) = explicit_stack {
            return (Some(stack), self.process_id(stack));
        }
        let stacks = self.pane_stacks(pane);
        let focused = stacks
            .iter()
            .copied()
            .find(|stack| Some(*stack) == focused_stack);
        let process_id = focused
            .and_then(|stack| self.process_id(stack))
            .or_else(|| stacks.iter().copied().find_map(|s| self.process_id(s)));
        let stack = focused
            .or_else(|| {
                stacks
                    .iter()
                    .copied()
                    .find(|s| self.process_id(*s).is_some())
            })
            .or_else(|| stacks.first().copied());
        (stack, process_id)
    }
}

#[derive(SystemParam)]
pub struct PaneTargets<'w, 's> {
    splits: Query<'w, 's, (Entity, Option<&'static Children>), (With<Pane>, With<PaneSplit>)>,
    leaves: Query<'w, 's, (), LeafPane>,
    children: Query<'w, 's, &'static Children>,
}

impl PaneTargets<'_, '_> {
    fn collect_leaves(&self, root: Entity, out: &mut Vec<Entity>) {
        if let Ok((_, children)) = self.splits.get(root) {
            if let Some(children) = children {
                for child in children.iter() {
                    self.collect_leaves(child, out);
                }
            }
        } else if self.leaves.contains(root) {
            out.push(root);
        }
    }

    fn tab_leaves(&self, tab: Entity) -> Vec<Entity> {
        let mut leaves = Vec::new();
        if let Ok(children) = self.children.get(tab)
            && let Some(root) = children.iter().next()
        {
            self.collect_leaves(root, &mut leaves);
        }
        leaves
    }

    fn tab_contains_object(&self, tab: Entity, key: &str, stacks: &StackTargets) -> bool {
        let target_pid = key.parse::<ProcessId>().ok();
        self.tab_leaves(tab).into_iter().any(|leaf| {
            NodeId(NodeKind::Pane, leaf.to_bits()).to_string() == key
                || stacks.matching_stack(leaf, key, target_pid).is_some()
        })
    }

    fn select_pane(
        &self,
        leaves: &[Entity],
        key: Option<&str>,
        focused_pane: Option<Entity>,
        stacks: &StackTargets,
    ) -> Result<(Entity, Option<Entity>), LayoutTargetError> {
        let Some(key) = key else {
            let pane = leaves
                .iter()
                .copied()
                .find(|pane| Some(*pane) == focused_pane)
                .unwrap_or(leaves[0]);
            return Ok((pane, None));
        };
        let target_pid = key.parse::<ProcessId>().ok();
        for &leaf in leaves {
            if NodeId(NodeKind::Pane, leaf.to_bits()).to_string() == key {
                return Ok((leaf, None));
            }
            if let Some(stack) = stacks.matching_stack(leaf, key, target_pid) {
                return Ok((leaf, Some(stack)));
            }
        }
        if let Ok(index) = key.parse::<usize>() {
            return leaves
                .get(index)
                .copied()
                .map(|pane| (pane, None))
                .ok_or_else(|| LayoutTargetError::PaneIndexOutOfRange(key.to_string()));
        }
        Err(LayoutTargetError::PaneNotFound(key.to_string()))
    }
}

#[derive(SystemParam)]
pub struct LayoutTargets<'w, 's> {
    spaces: SpaceTargets<'w, 's>,
    tabs: TabTargets<'w, 's>,
    panes: PaneTargets<'w, 's>,
    stacks: StackTargets<'w, 's>,
    focused: FocusedStack<'w, 's>,
}

impl LayoutTargets<'_, '_> {
    pub fn resolve(
        &self,
        spec: &TargetSpec,
        anchor: Option<ProcessId>,
    ) -> Result<ResolvedLayoutTarget, LayoutTargetError> {
        self.resolve_scoped(spec, anchor, false)
    }

    pub fn resolve_in_active_space(
        &self,
        spec: &TargetSpec,
        anchor: Option<ProcessId>,
    ) -> Result<ResolvedLayoutTarget, LayoutTargetError> {
        self.resolve_scoped(spec, anchor, true)
    }

    fn resolve_scoped(
        &self,
        spec: &TargetSpec,
        anchor: Option<ProcessId>,
        require_active_space: bool,
    ) -> Result<ResolvedLayoutTarget, LayoutTargetError> {
        let anchor_stack = anchor.and_then(|pid| self.stacks.anchor_stack(pid));
        let mut space_pair =
            self.spaces
                .resolve(spec.session.as_deref(), require_active_space, anchor_stack)?;
        let ordered = self
            .tabs
            .ordered(space_pair.as_ref().map(|(entity, _)| *entity));
        if ordered.is_empty() {
            if spec.window.is_some() || spec.pane.is_some() {
                return Err(LayoutTargetError::NoOpenTabs);
            }
            return Ok(ResolvedLayoutTarget {
                space: space_pair.as_ref().map(|(entity, _)| *entity),
                space_id: space_pair.map(|(_, id)| id),
                ..Default::default()
            });
        }
        let (tab_idx, tab_entity) = if bool::from(spec) {
            let key = spec.pane.as_deref().unwrap_or_default();
            self.tabs.resolve_standalone(
                &ordered,
                key,
                spec.session.is_none() && !require_active_space,
                &self.panes,
                &self.stacks,
                &self.spaces,
                &mut space_pair,
            )?
        } else {
            self.tabs
                .select(&ordered, spec.window.as_deref(), self.focused.tab)?
        };
        let mut resolved = ResolvedLayoutTarget {
            space: space_pair.as_ref().map(|(entity, _)| *entity),
            space_id: space_pair.map(|(_, id)| id),
            tab: Some(tab_entity),
            tab_index: u8::try_from(tab_idx + 1).ok(),
            ..Default::default()
        };
        let leaves = self.panes.tab_leaves(tab_entity);
        if leaves.is_empty() {
            return if spec.pane.is_some() {
                Err(LayoutTargetError::TabHasNoPanes)
            } else {
                Ok(resolved)
            };
        }
        let (pane, explicit_stack) = self.panes.select_pane(
            &leaves,
            spec.pane.as_deref(),
            self.focused.pane,
            &self.stacks,
        )?;
        let (stack, process_id) = self.stacks.pick(pane, explicit_stack, self.focused.stack);
        resolved.pane = Some(pane);
        resolved.stack = stack;
        resolved.process_id = process_id;
        Ok(resolved)
    }
}
