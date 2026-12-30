use crate::policy::Policy;

#[derive(bevy_ecs::prelude::Component, Clone)]
pub struct Storage {
    pub policy: Policy,
}

impl From<Policy> for Storage {
    fn from(policy: Policy) -> Self {
        Self { policy }
    }
}
