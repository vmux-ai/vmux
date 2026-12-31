use std::path::Path;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::{Component, Entity};
use vmux_api::command_bar::OpenId;
use vmux_ecs::time::Clock;

#[derive(Clone, Copy, Default)]
pub(super) struct OpenVersion {
    initialized: bool,
    open_id: OpenId,
    last_opened: u64,
    pub(super) generation: RequestGeneration,
}

pub(super) type OpenVersionAcceptFn<'a> = Box<dyn FnOnce(OpenId) -> Option<bool> + 'a>;

impl<'a> From<&'a mut OpenVersion> for OpenVersionAcceptFn<'a> {
    fn from(version: &'a mut OpenVersion) -> Self {
        Box::new(move |open_id| {
            if version.initialized && version.open_id == open_id {
                return Some(false);
            }
            if !bool::from(open_id) {
                version.initialized = true;
                version.open_id = open_id;
                let _ = u64::from(&mut version.generation);
                return Some(true);
            }
            if version.initialized && open_id.0 < version.last_opened {
                return None;
            }
            version.initialized = true;
            version.open_id = open_id;
            version.last_opened = open_id.0;
            let _ = u64::from(&mut version.generation);
            Some(true)
        })
    }
}

impl PartialEq<OpenId> for OpenVersion {
    fn eq(&self, open_id: &OpenId) -> bool {
        self.initialized && self.open_id == *open_id
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RequestGeneration(pub(super) u64);

impl From<&mut RequestGeneration> for u64 {
    fn from(generation: &mut RequestGeneration) -> Self {
        generation.0 = generation.0.wrapping_add(1).max(1);
        generation.0
    }
}

impl PartialEq<u64> for RequestGeneration {
    fn eq(&self, other: &u64) -> bool {
        *other != 0 && self.0 == *other
    }
}

pub(super) struct RequestDelay {
    pub(super) target: Entity,
    pub(super) generation: u64,
    pub(super) query: String,
    pub(super) due: Instant,
}

impl From<(Entity, u64, String, Option<&Clock>, Duration)> for RequestDelay {
    fn from(
        (target, generation, query, clock, delay): (Entity, u64, String, Option<&Clock>, Duration),
    ) -> Self {
        let now = clock.map_or_else(Instant::now, |clock| clock.now());
        Self {
            target,
            generation,
            query,
            due: now + delay,
        }
    }
}

#[derive(Component)]
pub(super) struct MediaRequestDelay(pub(super) RequestDelay);

#[derive(Component)]
pub(super) struct MediaResponsePending {
    pub(super) target: Entity,
    pub(super) generation: u64,
    pub(super) query: String,
}

pub(super) struct FileExtensionLabel<'a>(pub(super) &'a str);

impl From<FileExtensionLabel<'_>> for String {
    fn from(value: FileExtensionLabel<'_>) -> Self {
        Path::new(value.0)
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|ext| !ext.is_empty())
            .map_or_else(|| "FILE".to_string(), str::to_ascii_uppercase)
    }
}
