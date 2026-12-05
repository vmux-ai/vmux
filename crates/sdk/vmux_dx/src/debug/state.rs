use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Sent;

#[derive(Component)]
pub(super) struct Released;

#[derive(Component)]
pub(super) struct OutputsDropped;

#[derive(Component)]
pub(super) struct CleanupWitness;

#[derive(Component)]
pub(super) struct Reaping(pub(super) vmux_job::blocking::BlockingTask<()>);

#[derive(Component, Clone)]
pub(super) struct After(pub(super) Entity);

#[derive(Component)]
pub(super) struct Optional;

#[derive(Component)]
pub(super) struct CapacitySlot;

#[derive(Component)]
pub(super) struct KeychainSlot;

#[derive(Component)]
pub(super) struct IdentitiesSlot;

#[derive(Component)]
pub(super) struct TemporarySlot;

#[derive(Component)]
pub(super) struct PasswordSlot;

#[derive(Component)]
pub(super) struct PartitionSlot;

#[derive(Component)]
pub(super) struct ManifestSlot;

#[derive(Component)]
pub(super) struct BranchSlot;

#[derive(Component)]
pub(super) struct CommitSlot;

#[derive(Component)]
pub(super) struct ProcessSlot;

#[derive(Component)]
pub(super) struct StdlibSlot;

#[derive(Component)]
pub(super) struct RpathsSlot;

#[derive(Component)]
pub(super) struct LibrariesSlot;

#[derive(Component)]
pub(super) struct StampSlot;

#[derive(Component)]
pub(super) struct BinarySlot;

#[derive(Component)]
pub(super) struct PathSlot;

#[derive(Component)]
pub(super) struct DirectorySlot;

#[derive(Component)]
pub(super) struct EntriesSlot;

#[derive(Component)]
pub(super) struct SignatureSlot;

#[derive(Component)]
pub(super) struct FormatSlot;

#[derive(Component)]
pub(super) struct EntitlementsSlot;

#[derive(Component)]
#[relationship(relationship_target = InputReads)]
pub(super) struct ForInput(pub(super) Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = ForInput)]
pub(super) struct InputReads(Vec<Entity>);

#[derive(Component)]
#[relationship(relationship_target = LibraryReads)]
pub(super) struct ForLibrary(pub(super) Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = ForLibrary)]
pub(super) struct LibraryReads(Vec<Entity>);

#[derive(Component)]
pub(super) struct Input(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Expected(pub(super) String);

#[derive(Component)]
pub(super) struct Consumed(pub(super) String);

#[derive(Component)]
pub(super) struct Identity(pub(super) String);

#[derive(Component)]
pub(super) struct Keychain(pub(super) OsString);

#[derive(Component)]
pub(super) struct Sources;

#[derive(Component)]
pub(super) struct CopyFrom(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Copied;

#[derive(Component)]
pub(super) struct Linking(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Rpath(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Binding {
    pub(super) original: String,
    pub(super) replacement: String,
}

#[derive(Component)]
pub(super) struct Target(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct File(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Draft;

#[derive(Component)]
pub(super) struct Destination(pub(super) Entity);

#[derive(Component)]
pub(super) struct Version(pub(super) String);
