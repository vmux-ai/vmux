use std::collections::HashSet;
use std::path::PathBuf;

use bevy_ecs::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreTicket {
    pub owner: Entity,
    pub path: PathBuf,
    pub generation: u64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct StoreScope(pub StoreTicket);

#[derive(Resource, Default)]
pub struct StoreTicketClock(pub u64);

impl From<(&mut StoreTicketClock, Entity, PathBuf)> for StoreTicket {
    fn from((clock, owner, path): (&mut StoreTicketClock, Entity, PathBuf)) -> Self {
        clock.0 = clock.0.checked_add(1).expect("store generation exhausted");
        Self {
            owner,
            path,
            generation: clock.0,
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct CanonicalStorePath(pub(crate) PathBuf);

#[derive(Component)]
pub(crate) struct InFlightStoreIo;

#[derive(Component, Default)]
pub(crate) struct ActiveStorePaths(pub(crate) HashSet<PathBuf>);
