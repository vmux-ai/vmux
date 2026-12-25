use crate::policy::Policy;

#[derive(bevy_ecs::prelude::Component, Clone)]
pub struct Storage {
    pub policy: Policy,
}

impl Storage {
    pub fn new(policy: Policy) -> Self {
        Self { policy }
    }
}
