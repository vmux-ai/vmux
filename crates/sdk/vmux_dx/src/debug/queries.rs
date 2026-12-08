use super::Captured;
use super::Complete;
use super::Failed;
use super::Io;
use super::Owner;
use super::Request;
use super::Root;
use super::Sequence;
use super::requests::Bundle;
use super::requests::BundlePhase;
use super::requests::Capacity;
use super::requests::CapacityPhase;
use super::requests::Clear;
use super::requests::ClearPhase;
use super::requests::Compile;
use super::requests::CompilePhase;
use super::requests::IdentityPhase;
use super::requests::IdentityRequest;
use super::requests::Invoke;
use super::requests::InvokePhase;
use super::requests::Run;
use super::requests::RunPhase;
use super::requests::Sign;
use super::requests::SignPhase;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::requests::Snapshot;
use super::requests::SnapshotPhase;
use super::requests::Stop;
use super::requests::StopPhase;
use super::state::BinarySlot;
use super::state::BranchSlot;
use super::state::CapacitySlot;
use super::state::CommitSlot;
use super::state::Destination;
use super::state::DirectorySlot;
use super::state::Draft;
use super::state::EntitlementsSlot;
use super::state::EntriesSlot;
use super::state::ForInput;
use super::state::ForLibrary;
use super::state::FormatSlot;
use super::state::IdentitiesSlot;
use super::state::KeychainSlot;
use super::state::LibrariesSlot;
use super::state::ManifestSlot;
use super::state::PartitionSlot;
use super::state::PasswordSlot;
use super::state::PathSlot;
use super::state::ProcessSlot;
use super::state::Released;
use super::state::RpathsSlot;
use super::state::Sent;
use super::state::SignatureSlot;
use super::state::Sources;
use super::state::StampSlot;
use super::state::StdlibSlot;
use super::state::TemporarySlot;
use super::state::Version;
use crate::Settings;
use crate::driver::debug::DirectoryEntries;
use crate::driver::debug::Done;
use crate::driver::debug::FileBytes;
use crate::driver::debug::FileDigest;
use crate::driver::debug::PathMetadata;
use crate::driver::debug::PendingValue;
use crate::driver::debug::ProbeOutput;
use crate::driver::debug::ProcessValue;
use crate::driver::debug::TemporaryValue;
use crate::driver::debug::ToolOutput;
use crate::repository::Checkout;
use crate::signals::SignalDriver;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use std::path::PathBuf;
use vmux_ecs::OperationState;
use vmux_ecs::Order;

#[derive(SystemParam)]
pub(super) struct Layouts<'w, 's> {
    pub(super) destinations: Query<'w, 's, &'static Destination>,
    pub(super) drafts:
        Query<'w, 's, (&'static Layout, &'static Name, &'static Version), With<Draft>>,
}

impl Layouts<'_, '_> {
    pub(super) fn get(&self, owner: Entity) -> Option<(&Layout, &Name, &Version)> {
        let Ok(destination) = self.destinations.get(owner) else {
            return None;
        };
        let Ok(draft) = self.drafts.get(destination.0) else {
            return None;
        };
        Some(draft)
    }
}

#[derive(Component)]
pub(super) struct Layout {
    pub(super) app: PathBuf,
    pub(super) service: PathBuf,
    pub(super) binary: PathBuf,
    pub(super) plist: PathBuf,
}

pub(super) type NativeResults<'w, 's> = Query<
    'w,
    's,
    (
        EntityRef<'static>,
        &'static Order,
        &'static ChildOf,
        &'static OperationState,
    ),
    (
        With<Io>,
        Or<(
            With<crate::cargo::Slot>,
            Or<(
                With<CapacitySlot>,
                With<KeychainSlot>,
                With<IdentitiesSlot>,
                With<TemporarySlot>,
                With<PasswordSlot>,
                With<PartitionSlot>,
                With<ManifestSlot>,
                With<BranchSlot>,
                With<CommitSlot>,
                With<ProcessSlot>,
                With<StdlibSlot>,
                With<RpathsSlot>,
            )>,
            Or<(
                With<LibrariesSlot>,
                With<StampSlot>,
                With<BinarySlot>,
                With<PathSlot>,
                With<DirectorySlot>,
                With<EntriesSlot>,
                With<SignatureSlot>,
                With<FormatSlot>,
                With<EntitlementsSlot>,
                With<ForInput>,
                With<ForLibrary>,
            )>,
        )>,
        Or<(
            With<ProbeOutput>,
            With<ToolOutput>,
            With<FileBytes>,
            With<FileDigest>,
            With<PathMetadata>,
            With<DirectoryEntries>,
            With<TemporaryValue>,
            With<ProcessValue>,
            With<PendingValue>,
            With<Done>,
        )>,
    ),
>;

#[derive(SystemParam)]
pub(crate) struct Facts<'w, 's> {
    values: NativeResults<'w, 's>,
    states: Query<'w, 's, (&'static OperationState, &'static ChildOf), With<Io>>,
}

pub(super) type ScopedRequests<'w, 's> = Query<
    'w,
    's,
    (
        &'static Root,
        &'static Owner,
        &'static ChildOf,
        Option<&'static Failed>,
        Option<&'static Captured>,
        Option<&'static crate::Attempt>,
    ),
    With<Request>,
>;

#[derive(SystemParam)]
pub(super) struct Scope<'w, 's> {
    pub(super) requests: ScopedRequests<'w, 's>,
    pub(super) roots: Query<'w, 's, &'static OperationState, Without<Io>>,
}

impl Scope<'_, '_> {
    pub(super) fn live(&self, mut entity: Entity) -> bool {
        if SignalDriver::pending().is_some() {
            return false;
        }
        loop {
            let Ok((root, owner, parent, failure, captured, attempt)) = self.requests.get(entity)
            else {
                return false;
            };
            if failure.is_some() || owner.0 != parent.parent() {
                return false;
            }
            if let Some(captured) = captured
                && (captured.root != root.0
                    || captured.root != parent.parent()
                    || attempt.is_none_or(|current| current.0 != captured.attempt))
            {
                return false;
            }
            if owner.0 == root.0 {
                return captured.is_some()
                    && self
                        .roots
                        .get(root.0)
                        .is_ok_and(|state| *state == OperationState::Running);
            }
            entity = owner.0;
        }
    }
}

impl Facts<'_, '_> {
    pub fn get<T: Component, R: Component>(&self, owner: Entity) -> Option<&T> {
        let mut latest = None;
        for (entity, order, parent, state) in &self.values {
            if parent.parent() != owner
                || !entity.contains::<R>()
                || *state != OperationState::Succeeded
            {
                continue;
            }
            if latest.is_none_or(|(_, previous)| order.0 > previous) {
                latest = Some((entity, order.0));
            }
        }
        latest.and_then(|(entity, _)| entity.get::<T>())
    }

    pub(super) fn text<R: Component>(&self, owner: Entity) -> Option<String> {
        if let Some(FileBytes(bytes)) = self.get::<FileBytes, R>(owner) {
            return std::str::from_utf8(bytes).ok().map(String::from);
        }
        if let Some(ToolOutput(output)) = self.get::<ToolOutput, R>(owner) {
            return std::str::from_utf8(&output.stdout).ok().map(String::from);
        }
        self.get::<FileDigest, R>(owner)
            .map(|digest| digest.0.clone())
    }

    pub(super) fn command_output<R: Component>(&self, owner: Entity) -> Option<String> {
        self.get::<ToolOutput, R>(owner)
            .filter(|ToolOutput(output)| output.status.success())
            .and_then(|_| self.text::<R>(owner))
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    }

    pub(super) fn related<T: Component, R: Relationship>(
        &self,
        owner: Entity,
        source: Entity,
    ) -> Option<&T> {
        let mut latest = None;
        for (entity, order, parent, state) in &self.values {
            if parent.parent() != owner || *state != OperationState::Succeeded {
                continue;
            }
            let Some(relationship) = entity.get::<R>() else {
                continue;
            };
            if relationship.get() != source {
                continue;
            }
            if latest.is_none_or(|(_, previous)| order.0 > previous) {
                latest = Some((entity, order.0));
            }
        }
        latest.and_then(|(entity, _)| entity.get::<T>())
    }

    pub(super) fn digest(&self, owner: Entity, source: Entity) -> Option<String> {
        self.related::<FileDigest, ForInput>(owner, source)
            .map(|digest| digest.0.clone())
    }

    pub fn pending(&self, owner: Entity) -> bool {
        self.states.iter().any(|(state, parent)| {
            parent.parent() == owner
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
    }
}

pub(super) type CapacityRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Capacity,
        &'static Checkout,
        &'static Settings,
        &'static mut CapacityPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type IdentityRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static IdentityRequest,
        &'static Checkout,
        &'static Settings,
        &'static mut IdentityPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type ClearRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Clear,
        &'static Checkout,
        &'static Settings,
        &'static mut ClearPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type SignRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Sign,
        &'static Checkout,
        &'static Settings,
        &'static mut SignPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type BundleRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Bundle,
        &'static Checkout,
        &'static Settings,
        &'static mut BundlePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type RunRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Run,
        &'static Checkout,
        &'static Settings,
        &'static mut RunPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type StopRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Stop,
        &'static Checkout,
        &'static Settings,
        &'static mut StopPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type CompileRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Compile,
        &'static Checkout,
        &'static Settings,
        &'static mut CompilePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type SnapshotRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Snapshot,
        &'static Checkout,
        &'static mut SnapshotPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type InvokeRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Invoke,
        &'static Checkout,
        &'static Settings,
        &'static mut InvokePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type SignatureRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Signature,
        &'static Checkout,
        &'static Settings,
        &'static mut SignaturePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type Initializing<'w, 's> =
    Query<'w, 's, (Entity, &'static Captured), (With<Request>, Without<Root>)>;
pub(super) type Canceling<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Owner,
        Option<&'static Failed>,
    ),
    (With<Request>, Without<Complete>),
>;
pub(super) type Signatures<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        Option<&'static Complete>,
        Option<&'static Failed>,
    ),
    With<Sources>,
>;
pub(super) type Finishing<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Captured,
        Option<&'static Complete>,
        Option<&'static Failed>,
    ),
    (With<Request>, With<Released>, Without<Sent>),
>;
