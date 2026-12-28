use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_ecs::prelude::*;

pub(crate) use crate::ci::storage::Payload;
pub(crate) use crate::ci::storage::ci_cache as cache;
pub(crate) use crate::ci::storage::ci_fs as fs;
pub(crate) use crate::ci::storage::ci_process as process;

pub(crate) struct Guard(Arc<AtomicBool>);

impl Guard {
    pub(crate) fn new(pending: Arc<AtomicBool>) -> Self {
        Self(pending)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Component)]
pub(crate) struct PendingGuard(pub(crate) Arc<Guard>);

#[derive(Component)]
pub(crate) struct Flight(pub(crate) Arc<AtomicBool>);

#[derive(Component)]
pub(crate) struct Owner(pub Entity);

#[derive(Component, Clone)]
pub(crate) struct Failed(pub String);
