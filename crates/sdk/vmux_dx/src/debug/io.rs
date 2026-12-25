use std::fs::Metadata;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;

use bevy_app::App;

use super::io_job::DebugIoJobPlugin;
use super::jobs::{
    AcquireTarget, AcquiredLock, CaptureOutput, CloneExecutable, CopyFile, CreateDirectory,
    CreateTemporary, DirectoryEntries, Done, FileBytes, FileDigest, HashFile, HashInput,
    InspectPath, LinkPath, PathMetadata, Pending, PendingValue, ProbeOutput, ProbeProcess, Process,
    ProcessValue, ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, RunProcess,
    SpawnProcess, TemporaryValue, ToolOutput, WriteFile,
};
use crate::execution::Failure;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

pub(super) struct DebugIoPlugin;

impl bevy_app::Plugin for DebugIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            (
                DebugIoJobPlugin::<CaptureOutput, Output, ToolOutput>::default(),
                DebugIoJobPlugin::<ProbeProcess, Result<Output, Failure>, ProbeOutput>::default(),
                DebugIoJobPlugin::<HashInput, Output, ToolOutput>::default(),
                DebugIoJobPlugin::<RemoveDirectory, (), Done>::default(),
                DebugIoJobPlugin::<CloneExecutable, (), Done>::default(),
                DebugIoJobPlugin::<SpawnProcess, Arc<Process>, ProcessValue>::default(),
                DebugIoJobPlugin::<RunProcess, (), Done>::default(),
                DebugIoJobPlugin::<ReadFile, Vec<u8>, FileBytes>::default(),
                DebugIoJobPlugin::<HashFile, String, FileDigest>::default(),
            ),
            (
                DebugIoJobPlugin::<InspectPath, Option<Metadata>, PathMetadata>::default(),
                DebugIoJobPlugin::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>::default(),
                DebugIoJobPlugin::<CreateDirectory, (), Done>::default(),
                DebugIoJobPlugin::<CopyFile, (), Done>::default(),
                DebugIoJobPlugin::<RemoveFile, (), Done>::default(),
                DebugIoJobPlugin::<LinkPath, (), Done>::default(),
                DebugIoJobPlugin::<WriteFile, Arc<Pending>, PendingValue>::default(),
                DebugIoJobPlugin::<RenamePath, (), Done>::default(),
                DebugIoJobPlugin::<CreateTemporary, Arc<Temporary>, TemporaryValue>::default(),
                DebugIoJobPlugin::<AcquireTarget, Arc<TargetLock>, AcquiredLock>::default(),
            ),
        ));
    }
}
