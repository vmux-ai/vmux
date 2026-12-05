use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

pub trait FileStoreCodec: Send + Sync + 'static {
    type Snapshot: Clone + Send + Sync + 'static;

    fn read(path: &Path) -> Result<Self::Snapshot, String>;

    fn write(path: &Path, snapshot: &Self::Snapshot) -> Result<(), String>;
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileStoreSet {
    Collect,
    Admit,
    Dispatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreTicket {
    pub owner: Entity,
    pub path: PathBuf,
    pub generation: u64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct StoreScope(pub StoreTicket);

#[derive(Resource, Default)]
pub struct StoreTicketClock(u64);

impl StoreTicketClock {
    pub fn issue(&mut self, owner: Entity, path: PathBuf) -> StoreTicket {
        self.0 = self.0.checked_add(1).expect("store generation exhausted");
        StoreTicket {
            owner,
            path,
            generation: self.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileStoreError {
    DuplicateOwner,
    StaleTicket,
    Io(String),
}

impl fmt::Display for FileStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateOwner => formatter.write_str("file store path has multiple owners"),
            Self::StaleTicket => formatter.write_str("file store ticket is stale"),
            Self::Io(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for FileStoreError {}

#[derive(Message)]
pub struct FileLoadRequest<S: FileStoreCodec> {
    pub ticket: StoreTicket,
    marker: PhantomData<fn() -> S>,
}

impl<S: FileStoreCodec> Clone for FileLoadRequest<S> {
    fn clone(&self) -> Self {
        Self::new(self.ticket.clone())
    }
}

impl<S: FileStoreCodec> FileLoadRequest<S> {
    pub fn new(ticket: StoreTicket) -> Self {
        Self {
            ticket,
            marker: PhantomData,
        }
    }
}

#[derive(Message)]
pub struct FileLoadResult<S: FileStoreCodec> {
    pub ticket: StoreTicket,
    pub result: Result<S::Snapshot, FileStoreError>,
}

#[derive(Message)]
pub struct FileSaveRequest<S: FileStoreCodec> {
    pub ticket: StoreTicket,
    pub revision: u64,
    pub snapshot: S::Snapshot,
}

impl<S: FileStoreCodec> Clone for FileSaveRequest<S> {
    fn clone(&self) -> Self {
        Self {
            ticket: self.ticket.clone(),
            revision: self.revision,
            snapshot: self.snapshot.clone(),
        }
    }
}

#[derive(Message)]
pub struct FileSaveResult<S: FileStoreCodec> {
    pub ticket: StoreTicket,
    pub revision: u64,
    pub result: Result<(), FileStoreError>,
    marker: PhantomData<fn() -> S>,
}

impl<S: FileStoreCodec> FileSaveResult<S> {
    pub(super) fn new(
        ticket: StoreTicket,
        revision: u64,
        result: Result<(), FileStoreError>,
    ) -> Self {
        Self {
            ticket,
            revision,
            result,
            marker: PhantomData,
        }
    }
}

#[derive(Resource)]
pub(super) struct QueueOrder<S: FileStoreCodec> {
    next: u64,
    marker: PhantomData<fn() -> S>,
}

impl<S: FileStoreCodec> Default for QueueOrder<S> {
    fn default() -> Self {
        Self {
            next: 0,
            marker: PhantomData,
        }
    }
}

impl<S: FileStoreCodec> QueueOrder<S> {
    pub(super) fn next(&mut self) -> u64 {
        self.next = self.next.saturating_add(1);
        self.next
    }
}

#[derive(Component)]
pub(super) struct LoadedSnapshot<S: FileStoreCodec>(pub(super) S::Snapshot);

#[derive(Component)]
pub(super) struct SavedSnapshot<S: FileStoreCodec>(pub(super) PhantomData<fn() -> S>);

#[derive(Component, Clone)]
pub(super) struct CanonicalStorePath(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct InFlightStoreIo;

#[derive(Resource, Default)]
pub(super) struct ActiveStorePaths(pub(super) HashSet<PathBuf>);

pub(super) struct ActiveStorePathsPlugin;

impl Plugin for ActiveStorePathsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveStorePaths>()
            .add_observer(release_active_path);
    }
}

fn release_active_path(
    trigger: On<Remove<InFlightStoreIo>>,
    paths: Query<&CanonicalStorePath>,
    mut active: ResMut<ActiveStorePaths>,
) {
    if let Ok(path) = paths.get(trigger.event_target()) {
        active.0.remove(&path.0);
    }
}
