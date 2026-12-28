use crate::state::Provider;
use bevy_ecs::prelude::Component;

use vmux_feature::manifest::FeatureId;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ProviderId(pub Provider);

#[derive(Component, Clone, Copy)]
pub struct ProviderBinding {
    pub(crate) feature: FeatureId,
    pub(crate) index: usize,
}

impl ProviderBinding {
    pub fn new<M: 'static>(index: usize) -> Self {
        Self {
            feature: FeatureId::of::<M>(),
            index,
        }
    }
}
