use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::NodeKind;
use vmux_contract::terminal::{ProcessExited, Terminal};
use vmux_ecs::layout::pane::LeafPane;
use vmux_ecs::layout::stack::{LayoutFocus, LiveStack};
use vmux_ecs::layout::surface::{Browser, StackSurface, SurfaceBlocked};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserTargetKind {
    Pane,
    Stack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BrowserTarget {
    kind: BrowserTargetKind,
    entity: Entity,
}

impl BrowserTarget {
    pub(crate) fn pane(entity: Entity) -> Self {
        Self {
            kind: BrowserTargetKind::Pane,
            entity,
        }
    }

    pub(crate) fn stack(entity: Entity) -> Self {
        Self {
            kind: BrowserTargetKind::Stack,
            entity,
        }
    }

    pub(crate) fn kind(self) -> BrowserTargetKind {
        self.kind
    }

    pub(crate) fn entity(self) -> Entity {
        self.entity
    }
}

#[derive(SystemParam)]
pub(crate) struct BrowserTargets<'w, 's> {
    panes: Query<'w, 's, Entity, LeafPane>,
    stacks: Query<'w, 's, Entity, LiveStack>,
    focus: LayoutFocus<'w, 's>,
    surfaces: StackSurface<'w, 's>,
    blocked: Query<'w, 's, (), Or<(With<SurfaceBlocked>, With<vmux_ecs::PageTransition>)>>,
    stack_activity: Query<'w, 's, (Entity, &'static vmux_ecs::LastActivatedAt), LiveStack>,
    browsers: Query<'w, 's, (Entity, &'static ChildOf), With<Browser>>,
    terminals: Query<'w, 's, (Entity, &'static ChildOf), (With<Terminal>, Without<ProcessExited>)>,
}

impl BrowserTargets<'_, '_> {
    pub(crate) fn contains_pane(&self, pane: Entity) -> bool {
        self.panes.contains(pane)
    }

    pub(crate) fn is_settled_webview(&self, webview: Entity) -> bool {
        let Ok((_, parent)) = self.browsers.get(webview) else {
            return false;
        };
        !self.blocked.contains(webview) && self.surfaces.is_settled(parent.parent(), webview)
    }

    fn pane(&self, value: &str) -> Option<Entity> {
        let bits = match NodeKind::parse_id(value) {
            Ok((NodeKind::Pane, bits)) => bits,
            Ok(_) => return None,
            Err(_) => value.parse::<u64>().ok()?,
        };
        let entity = Entity::try_from_bits(bits)?;
        self.panes.contains(entity).then_some(entity)
    }

    pub(crate) fn target(&self, value: &str) -> Option<BrowserTarget> {
        if let Ok((kind, bits)) = NodeKind::parse_id(value) {
            let entity = Entity::try_from_bits(bits)?;
            return match kind {
                NodeKind::Pane if self.panes.contains(entity) => Some(BrowserTarget::pane(entity)),
                NodeKind::Stack if self.stacks.contains(entity) => {
                    Some(BrowserTarget::stack(entity))
                }
                _ => None,
            };
        }
        self.pane(value).map(BrowserTarget::pane)
    }

    pub(crate) fn active_stack(&self, pane: Entity) -> Option<Entity> {
        self.focus.stack(pane)
    }

    pub(crate) fn webview(&self, target: BrowserTarget) -> Option<Entity> {
        let stack = match target.kind() {
            BrowserTargetKind::Pane => self.active_stack(target.entity()),
            BrowserTargetKind::Stack => Some(target.entity()),
        };
        self.active_webview(stack)
    }

    fn active_webview(&self, stack: Option<Entity>) -> Option<Entity> {
        let stack = stack?;
        let entity = self.surfaces.current(stack)?;
        (!self.terminals.contains(entity)).then_some(entity)
    }

    pub(crate) fn most_recent_webview(&self) -> Option<Entity> {
        self.stack_activity
            .iter()
            .filter_map(|(stack, timestamp)| {
                let entity = self.surfaces.current(stack)?;
                if self.terminals.contains(entity) {
                    return None;
                }
                Some((entity, timestamp.0))
            })
            .max_by_key(|&(_, timestamp)| timestamp)
            .map(|(entity, _)| entity)
    }
}
