use crate::state::Provider;
use bevy_ecs::prelude::Component;

use vmux_manifest::manifest::FeatureId;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ProviderId(pub Provider);

#[derive(Component, Clone, Copy)]
pub struct ProviderBinding {
    pub feature: FeatureId,
    pub index: usize,
}
