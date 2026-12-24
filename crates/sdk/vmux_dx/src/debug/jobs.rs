use std::fs::Metadata;
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;

use bevy_ecs::prelude::{Component, Entity, Resource};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use crate::execution::Failure;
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

#[derive(Clone, Copy)]
pub(crate) struct FlightPending(pub(crate) bool);

#[derive(Component, Clone)]
pub struct Flight(pub(crate) Arc<AtomicBool>);

impl From<&Flight> for FlightPending {
    fn from(flight: &Flight) -> Self {
        Self(!flight.0.load(Ordering::Acquire))
    }
}

#[derive(Component, Clone)]
pub struct CleanupFlight(pub(super) Arc<AtomicBool>);

impl From<&CleanupFlight> for FlightPending {
    fn from(flight: &CleanupFlight) -> Self {
        Self(!flight.0.load(Ordering::Acquire))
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
            let _ = crate::platform::SignalGroupTerminated::from(child.id());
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
        let data = self
            .data
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        drop(data);
        while !self.flight.load(Ordering::Acquire) {
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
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

impl TryFrom<(Output, bool)> for ToolOutput {
    type Error = Failure;

    fn try_from((output, optional): (Output, bool)) -> Result<Self, Failure> {
        if !output.status.success() && !optional {
            let mut failure = Failure::status(output.status);
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            if !diagnostic.trim().is_empty() {
                failure = failure.context(diagnostic.trim());
            }
            return Err(failure);
        }
        std::str::from_utf8(&output.stdout).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(output))
    }
}

impl TryFrom<(Vec<u8>, bool)> for FileBytes {
    type Error = Failure;

    fn try_from((bytes, _optional): (Vec<u8>, bool)) -> Result<Self, Failure> {
        std::str::from_utf8(&bytes).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(bytes))
    }
}

impl TryFrom<(String, bool)> for FileDigest {
    type Error = Failure;

    fn try_from((value, _optional): (String, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

impl TryFrom<(Option<Metadata>, bool)> for PathMetadata {
    type Error = Failure;

    fn try_from((value, _optional): (Option<Metadata>, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

impl TryFrom<(Vec<(PathBuf, Metadata)>, bool)> for DirectoryEntries {
    type Error = Failure;

    fn try_from((value, _optional): (Vec<(PathBuf, Metadata)>, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

impl TryFrom<(Arc<Temporary>, bool)> for TemporaryValue {
    type Error = Failure;

    fn try_from((value, _optional): (Arc<Temporary>, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

impl TryFrom<(Arc<Process>, bool)> for ProcessValue {
    type Error = Failure;

    fn try_from((value, _optional): (Arc<Process>, bool)) -> Result<Self, Failure> {
        Ok(Self { _lease: value })
    }
}

impl TryFrom<(Arc<Pending>, bool)> for PendingValue {
    type Error = Failure;

    fn try_from((value, _optional): (Arc<Pending>, bool)) -> Result<Self, Failure> {
        Ok(Self { _lease: value })
    }
}

impl TryFrom<((), bool)> for Done {
    type Error = Failure;

    fn try_from(((), _optional): ((), bool)) -> Result<Self, Failure> {
        Ok(Self)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct ProbeOutput(pub Result<Output, Failure>);

impl From<Result<Output, Failure>> for ProbeOutput {
    fn from(value: Result<Output, Failure>) -> Self {
        Self(value)
    }
}

impl TryFrom<(Result<Output, Failure>, bool)> for ProbeOutput {
    type Error = Failure;

    fn try_from((value, _optional): (Result<Output, Failure>, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests;
