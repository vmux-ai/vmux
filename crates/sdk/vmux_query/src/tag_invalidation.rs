use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::QuerySet;

#[derive(Clone, Copy, Debug, Default)]
pub struct TagInvalidationPlugin;

impl Plugin for TagInvalidationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InvalidateTagRequest>()
            .add_message::<CacheTagInvalidated>()
            .add_systems(Update, invalidate.in_set(QuerySet::Invalidate));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheTagRegistry {
    pub generations: BTreeMap<String, u64>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InvalidateTagRequest {
    pub registry: Entity,
    pub tag: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CacheTagInvalidated {
    pub registry: Entity,
    pub tag: String,
    pub generation: u64,
}

fn invalidate(
    mut requests: MessageReader<InvalidateTagRequest>,
    mut registries: Query<&mut CacheTagRegistry>,
    mut invalidated: MessageWriter<CacheTagInvalidated>,
) {
    for request in requests.read() {
        let Ok(mut registry) = registries.get_mut(request.registry) else {
            continue;
        };
        let entry = registry.generations.entry(request.tag.clone()).or_insert(0);
        *entry = entry.saturating_add(1);
        let generation = *entry;
        invalidated.write(CacheTagInvalidated {
            registry: request.registry,
            tag: request.tag.clone(),
            generation,
        });
    }
}
