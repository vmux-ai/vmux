use bevy_ecs::prelude::{Component, Entity, Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageOpenId(pub [u8; 16]);

impl Default for PageOpenId {
    fn default() -> Self {
        Self::new()
    }
}

impl PageOpenId {
    pub fn new() -> Self {
        Self(*uuid::Uuid::new_v4().as_bytes())
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PageTransition;

#[derive(Clone, Debug)]
pub enum PageOpenTarget {
    ActiveStack,
    NewStack,
    Stack(Entity),
    ContainingStack(Entity),
    ActiveStackInPane(Entity),
    NewStackInPane(Entity),
    SplitColumn {
        group: PageOpenId,
        index: usize,
        count: usize,
    },
}

#[derive(Message, Clone, Debug)]
pub struct PageOpenRequest {
    pub target: PageOpenTarget,
    pub url: String,
    pub request_id: Option<[u8; 16]>,
}

#[crate::system_set]
pub enum PageOpenSet {
    ResolveTarget,
    HandleKnownPages,
    Fallback,
    Respond,
}
