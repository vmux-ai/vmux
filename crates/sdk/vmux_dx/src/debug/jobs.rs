use std::fs::Metadata;
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;

use bevy_ecs::prelude::{Component, Entity, Resource};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

pub use super::fs_jobs::{
    CloneExecutable, CopyFile, CreateDirectory, CreateTemporary, HashFile, InspectPath, LinkPath,
    Pending, ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, WriteFile,
};
pub use super::process_jobs::{
    AcquireTarget, AcquiredLock, CaptureOutput, HashInput, ProbeProcess, Process, RunProcess,
    SpawnProcess,
};

pub(crate) struct Payload<T>(pub(crate) T);

pub struct Guard {
    pub(super) target: Option<Arc<TargetLock>>,
    pub(super) temporary: Vec<Arc<Temporary>>,
    pub(super) complete: Arc<AtomicBool>,
    wake: Waker,
    pub(super) cleanup: Option<CleanupRoute>,
}

impl Guard {
    pub fn new(
        target: Option<Arc<TargetLock>>,
        temporary: Vec<Arc<Temporary>>,
        complete: Arc<AtomicBool>,
        wake: Waker,
        cleanup: Option<CleanupRoute>,
    ) -> Self {
        Self {
            target,
            temporary,
            complete,
            wake,
            cleanup,
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.temporary.clear();
        self.target.take();
        self.complete.store(true, Ordering::Release);
        self.wake.wake_by_ref();
    }
}

pub(crate) trait PendingFlight {
    fn pending(&self) -> bool;
}

#[derive(Component, Clone)]
pub struct Flight(pub(crate) Arc<AtomicBool>);

impl PendingFlight for Flight {
    fn pending(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
}

#[derive(Component, Clone)]
pub struct CleanupFlight(pub(super) Arc<AtomicBool>);

impl PendingFlight for CleanupFlight {
    fn pending(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
}

#[derive(Resource)]
pub struct CleanupQueue {
    pub(super) sender: ChannelSender<(Entity, CleanupData)>,
    pub(super) receiver: AsyncChannel<(Entity, CleanupData)>,
}

impl Default for CleanupQueue {
    fn default() -> Self {
        let (sender, receiver) = ChannelSender::unbounded();
        Self { sender, receiver }
    }
}

impl Drop for CleanupQueue {
    fn drop(&mut self) {
        while let Some((_entity, data)) = self.receiver.try_recv() {
            drop(data);
        }
    }
}

#[derive(Clone)]
pub struct CleanupRoute {
    pub(super) entity: Entity,
    pub(super) root: Entity,
    pub(super) sender: ChannelSender<(Entity, CleanupData)>,
    pub(super) flight: Arc<AtomicBool>,
    pub(super) wake: Waker,
}

impl CleanupRoute {
    pub(super) fn from_queue(
        queue: &CleanupQueue,
        entity: Entity,
        root: Entity,
        wake: Waker,
    ) -> Self {
        Self {
            entity,
            root,
            sender: queue.sender.clone(),
            flight: Arc::new(AtomicBool::new(true)),
            wake,
        }
    }
}

#[derive(Clone)]
pub(super) struct Retained {
    pub(super) target: Option<Arc<TargetLock>>,
    pub(super) temporary: Vec<Arc<Temporary>>,
    pub(super) io: Arc<AtomicBool>,
    pub(super) route: CleanupRoute,
}

pub struct CleanupData {
    pub(super) child: Option<std::process::Child>,
    pub(super) retained: Retained,
}

impl Drop for CleanupData {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            Host::terminate_signal_group(child.id());
            let _ = child.wait();
        }
        self.retained.temporary.clear();
        self.retained.target.take();
        self.retained.route.flight.store(true, Ordering::Release);
        self.retained.route.wake.wake_by_ref();
    }
}

#[derive(Component)]
pub struct ReapRequest {
    pub(super) data: Arc<Mutex<Option<CleanupData>>>,
    flight: Arc<AtomicBool>,
}

impl ReapRequest {
    pub fn new(data: CleanupData) -> Self {
        Self {
            flight: data.retained.route.flight.clone(),
            data: Arc::new(Mutex::new(Some(data))),
        }
    }
}

impl Drop for ReapRequest {
    fn drop(&mut self) {
        let data = self.data.lock().unwrap().take();
        drop(data);
        while !self.flight.load(Ordering::Acquire) {
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
    }
}

pub trait IoValue: Component + Clone {
    fn validate(&self, _optional: bool) -> Result<(), Failure> {
        Ok(())
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ToolOutput(pub Output);

impl From<Output> for ToolOutput {
    fn from(value: Output) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct FileBytes(pub Vec<u8>);

impl From<Vec<u8>> for FileBytes {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct FileDigest(pub String);

impl From<String> for FileDigest {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct PathMetadata(pub Option<Metadata>);

impl From<Option<Metadata>> for PathMetadata {
    fn from(value: Option<Metadata>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct DirectoryEntries(pub Vec<(PathBuf, Metadata)>);

impl From<Vec<(PathBuf, Metadata)>> for DirectoryEntries {
    fn from(value: Vec<(PathBuf, Metadata)>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct TemporaryValue(pub Arc<Temporary>);

impl From<Arc<Temporary>> for TemporaryValue {
    fn from(value: Arc<Temporary>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ProcessValue {
    pub(super) _lease: Arc<Process>,
}

impl From<Arc<Process>> for ProcessValue {
    fn from(value: Arc<Process>) -> Self {
        Self { _lease: value }
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct PendingValue {
    pub(super) _lease: Arc<Pending>,
}

impl From<Arc<Pending>> for PendingValue {
    fn from(value: Arc<Pending>) -> Self {
        Self { _lease: value }
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct Done;

impl From<()> for Done {
    fn from((): ()) -> Self {
        Self
    }
}

impl IoValue for ToolOutput {
    fn validate(&self, optional: bool) -> Result<(), Failure> {
        if !self.0.status.success() && !optional {
            let mut failure = Failure::status(self.0.status);
            let diagnostic = String::from_utf8_lossy(&self.0.stderr);
            if !diagnostic.trim().is_empty() {
                failure = failure.context(diagnostic.trim());
            }
            return Err(failure);
        }
        std::str::from_utf8(&self.0.stdout).map_err(|error| Failure::message(error.to_string()))?;
        Ok(())
    }
}

impl IoValue for FileBytes {
    fn validate(&self, _optional: bool) -> Result<(), Failure> {
        std::str::from_utf8(&self.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(())
    }
}

impl IoValue for FileDigest {}

impl IoValue for PathMetadata {}

impl IoValue for DirectoryEntries {}

impl IoValue for TemporaryValue {}

impl IoValue for ProcessValue {}

impl IoValue for PendingValue {}

impl IoValue for Done {}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ProbeOutput(pub Result<Output, Failure>);

impl From<Result<Output, Failure>> for ProbeOutput {
    fn from(value: Result<Output, Failure>) -> Self {
        Self(value)
    }
}

impl IoValue for ProbeOutput {}

#[cfg(test)]
mod tests;
