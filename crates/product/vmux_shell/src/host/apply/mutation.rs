use std::collections::HashMap;

use bevy_ecs::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::time::Deadline;
use vmux_ecs::{CreatedAt, LastActivatedAt, PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::*;

use crate::TerminalLayoutSpawnRequest;
use crate::host::zoom::{PaneZoomAnimation, PaneZoomTransition};
use crate::pane::{
    Pane, PaneBundle, PaneSize, PaneSplit, PaneSplitBundle, PaneSplitDirection, Zoomed,
};
use crate::protocol::{self as proto, LayoutNode, NodeKind};
use crate::stack::{Stack, StackBundle};
use crate::tab::{Tab, TabBundle};

use super::intent::NodeIdParser;

pub(super) struct ApplyLayoutTabs {
    pub(super) tabs: Vec<proto::Tab>,
    pub(super) scope: Option<Entity>,
    pub(super) window: Option<Entity>,
    pub(super) roots: HashMap<Entity, Entity>,
}

impl Command for ApplyLayoutTabs {
    type Out = Result<(Option<Entity>, Vec<Entity>), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut active = None;
        let mut tabs = Vec::new();
        for tab in &self.tabs {
            let target = match tab.id.as_deref() {
                Some(id) => <(NodeKind, Entity)>::try_from(NodeIdParser(id))?.1,
                None => world
                    .spawn((
                        TabBundle::default(),
                        CreatedAt(vmux_ecs::UnixMillis::now().0),
                        LastActivatedAt(0),
                    ))
                    .id(),
            };
            let startup_dir = world
                .get::<Tab>(target)
                .and_then(|existing| existing.startup_dir.clone());
            world.entity_mut(target).insert(Tab {
                name: tab.name.clone(),
                startup_dir,
            });
            if let Some(scope) = self.scope {
                world.entity_mut(target).insert(ChildOf(scope));
            }
            let (root, zoomed, hidden) = (ApplyLayoutNode {
                node: tab.root.clone(),
                parent: target,
                reuse: self.roots.get(&target).copied(),
                root: true,
                window: self.window,
            })
            .apply(world)?;
            ReplaceLayoutChildren {
                parent: target,
                desired: vec![root],
            }
            .apply(world);
            world
                .entity_mut(target)
                .remove::<(PaneZoomTransition, Deadline<PaneZoomAnimation>, Zoomed)>();
            if let Some(leaf) = zoomed {
                world.entity_mut(target).insert(Zoomed { leaf, hidden });
            }
            tabs.push(target);
            if tab.is_active {
                active = Some(target);
            }
        }
        if let Some(scope) = self.scope {
            ReplaceLayoutChildren {
                parent: scope,
                desired: tabs.clone(),
            }
            .apply(world);
        }
        Ok((active, tabs))
    }
}

struct ApplyLayoutNode {
    node: LayoutNode,
    parent: Entity,
    reuse: Option<Entity>,
    root: bool,
    window: Option<Entity>,
}

impl Command for ApplyLayoutNode {
    type Out = Result<(Entity, Option<Entity>, Vec<Entity>), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        match self.node {
            LayoutNode::Split {
                id,
                direction,
                flex_weights,
                children,
            } => (ApplyLayoutSplit {
                id,
                direction,
                flex_weights,
                children,
                parent: self.parent,
                reuse: self.reuse,
                root: self.root,
                window: self.window,
            })
            .apply(world),
            LayoutNode::Pane {
                id,
                stacks,
                is_zoomed,
            } => (ApplyLayoutPane {
                id,
                stacks,
                is_zoomed,
                parent: self.parent,
                root: self.root,
                window: self.window,
            })
            .apply(world),
        }
    }
}

struct ApplyLayoutSplit {
    id: Option<String>,
    direction: proto::SplitDirection,
    flex_weights: Vec<f32>,
    children: Vec<LayoutNode>,
    parent: Entity,
    reuse: Option<Entity>,
    root: bool,
    window: Option<Entity>,
}

impl Command for ApplyLayoutSplit {
    type Out = Result<(Entity, Option<Entity>, Vec<Entity>), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let direction = match self.direction {
            proto::SplitDirection::Row => PaneSplitDirection::Row,
            proto::SplitDirection::Column => PaneSplitDirection::Column,
        };
        let target = match self.id.as_deref() {
            Some(id) => Some(<(NodeKind, Entity)>::try_from(NodeIdParser(id))?.1),
            None => self.reuse,
        };
        let entity = match target {
            Some(entity) => entity,
            None => world
                .spawn((PaneSplitBundle::from(direction), LastActivatedAt(0)))
                .id(),
        };
        world
            .entity_mut(entity)
            .insert((PaneSplit { direction }, ChildOf(self.parent)));
        if let Some(mut node) = world.get_mut::<Node>(entity) {
            let _ = crate::pane::PaneSplitApplied::from((
                direction,
                &mut *node,
                crate::event::PANE_GAP_PX,
            ));
        }
        if !self.root {
            world
                .entity_mut(entity)
                .remove::<(HostWindow, crate::window::WindowHost)>();
        } else if let Some(window) = self.window {
            world
                .entity_mut(entity)
                .insert((HostWindow(window), crate::window::WindowHost(window)));
        }
        let mut ordered = Vec::new();
        let mut zoomed = None;
        let mut branch = None;
        let mut hidden = Vec::new();
        for (index, child) in self.children.into_iter().enumerate() {
            let (target, child_zoomed, child_hidden) = (ApplyLayoutNode {
                node: child,
                parent: entity,
                reuse: None,
                root: false,
                window: self.window,
            })
            .apply(world)?;
            if let Some(&weight) = self.flex_weights.get(index) {
                world
                    .entity_mut(target)
                    .insert(PaneSize { flex_grow: weight });
                if let Some(mut node) = world.get_mut::<Node>(target) {
                    node.flex_grow = weight;
                }
            }
            if child_zoomed.is_some() {
                zoomed = child_zoomed;
                branch = Some(target);
                hidden.extend(child_hidden);
            }
            ordered.push(target);
        }
        if let Some(branch) = branch {
            hidden.extend(ordered.iter().copied().filter(|&sibling| sibling != branch));
        }
        ReplaceLayoutChildren {
            parent: entity,
            desired: ordered,
        }
        .apply(world);
        Ok((entity, zoomed, hidden))
    }
}

struct ApplyLayoutPane {
    id: Option<String>,
    stacks: Vec<proto::Stack>,
    is_zoomed: bool,
    parent: Entity,
    root: bool,
    window: Option<Entity>,
}

impl Command for ApplyLayoutPane {
    type Out = Result<(Entity, Option<Entity>, Vec<Entity>), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let entity = match self.id.as_deref() {
            Some(id) => <(NodeKind, Entity)>::try_from(NodeIdParser(id))?.1,
            None => world
                .spawn((PaneBundle::default(), LastActivatedAt(0)))
                .id(),
        };
        world.entity_mut(entity).insert(ChildOf(self.parent));
        if !self.root {
            world
                .entity_mut(entity)
                .remove::<(HostWindow, crate::window::WindowHost)>();
        } else if let Some(window) = self.window {
            world
                .entity_mut(entity)
                .insert((HostWindow(window), crate::window::WindowHost(window)));
        }
        let mut ordered = Vec::with_capacity(self.stacks.len());
        for stack in self.stacks {
            ordered.push(
                (ApplyLayoutStack {
                    stack,
                    parent: entity,
                })
                .apply(world)?,
            );
        }
        ReplaceLayoutChildren {
            parent: entity,
            desired: ordered,
        }
        .apply(world);
        Ok((entity, self.is_zoomed.then_some(entity), Vec::new()))
    }
}

struct ApplyLayoutStack {
    stack: proto::Stack,
    parent: Entity,
}

impl Command for ApplyLayoutStack {
    type Out = Result<Entity, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        if let Some(id) = self.stack.id.as_deref() {
            let entity = <(NodeKind, Entity)>::try_from(NodeIdParser(id))?.1;
            world
                .entity_mut(entity)
                .insert(ChildOf(self.parent))
                .remove::<crate::presentation::Transition>();
            if !self.stack.title.is_empty()
                && let Some(mut metadata) = world.get_mut::<PageMetadata>(entity)
            {
                metadata.title = self.stack.title;
            }
            return Ok(entity);
        }
        let entity = world
            .spawn((
                StackBundle::default(),
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                LastActivatedAt(0),
                ChildOf(self.parent),
            ))
            .id();
        if self.stack.kind == "terminal" {
            world.write_message(TerminalLayoutSpawnRequest { stack: entity });
        } else {
            world.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(entity),
                url: self.stack.url,
                request_id: None,
            });
        }
        Ok(entity)
    }
}

struct ReplaceLayoutChildren {
    parent: Entity,
    desired: Vec<Entity>,
}

impl Command for ReplaceLayoutChildren {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut children = self.desired;
        if let Some(current) = world.get::<Children>(self.parent) {
            let extra = current
                .iter()
                .filter(|&child| {
                    world.get::<Tab>(child).is_none()
                        && world.get::<Pane>(child).is_none()
                        && world.get::<Stack>(child).is_none()
                })
                .collect::<Vec<_>>();
            children.extend(extra);
        }
        world.entity_mut(self.parent).replace_children(&children);
    }
}

pub(super) struct ApplyLayoutFocus(pub(super) proto::Focus);

impl Command for ApplyLayoutFocus {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(id) = self
            .0
            .stack
            .as_deref()
            .or(self.0.pane.as_deref())
            .or(self.0.tab.as_deref())
            && let Ok((_, entity)) = <(NodeKind, Entity)>::try_from(NodeIdParser(id))
        {
            world.trigger(vmux_ecs::ActivateRequest { entity });
        }
    }
}
