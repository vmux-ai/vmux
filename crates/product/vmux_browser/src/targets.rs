use bevy_ecs::prelude::*;
use vmux_api::protocol::{NodeId, NodeKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserTargetKind {
    Pane,
    Stack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BrowserTarget {
    pub(crate) kind: BrowserTargetKind,
    pub(crate) entity: Entity,
}

impl TryFrom<&str> for BrowserTarget {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if let Ok(NodeId(kind, bits)) = NodeId::try_from(value) {
            let entity = Entity::try_from_bits(bits).ok_or(())?;
            return match kind {
                NodeKind::Pane => Ok(Self {
                    kind: BrowserTargetKind::Pane,
                    entity,
                }),
                NodeKind::Stack => Ok(Self {
                    kind: BrowserTargetKind::Stack,
                    entity,
                }),
                _ => Err(()),
            };
        }
        let bits = value.parse::<u64>().map_err(|_| ())?;
        let entity = Entity::try_from_bits(bits).ok_or(())?;
        Ok(Self {
            kind: BrowserTargetKind::Pane,
            entity,
        })
    }
}
