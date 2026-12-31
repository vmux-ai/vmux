use super::Captured;
use super::Complete;
use super::Failed;
use super::Io;
use super::Owner;
use super::Root;
use super::Sequence;
use super::Work;
use super::requests::Snapshot;
use super::requests::SnapshotPhase;
use super::state::BinarySlot;
use super::state::BranchSlot;
use super::state::CapacitySlot;
use super::state::CommitSlot;
use super::state::DirectorySlot;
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
use super::state::RpathsSlot;
use super::state::SignatureSlot;
use super::state::StampSlot;
use super::state::StdlibSlot;
use super::state::TemporarySlot;
use crate::Settings;
use crate::debug::jobs::DirectoryEntries;
use crate::debug::jobs::Done;
use crate::debug::jobs::FileBytes;
use crate::debug::jobs::FileDigest;
use crate::debug::jobs::PathMetadata;
use crate::debug::jobs::PendingValue;
use crate::debug::jobs::ProbeOutput;
use crate::debug::jobs::ProcessValue;
use crate::debug::jobs::TemporaryValue;
use crate::debug::jobs::ToolOutput;
use crate::repository::Checkout;
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use std::path::PathBuf;
use std::str;
use vmux_ecs::OperationState;
use vmux_ecs::Order;

#[derive(Component)]
pub(super) struct Layout {
    pub(super) app: PathBuf,
    pub(super) service: PathBuf,
    pub(super) binary: PathBuf,
    pub(super) plist: PathBuf,
}

#[derive(QueryData)]
pub(super) struct ScopeRequestRow {
    pub(super) root: &'static Root,
    pub(super) owner: &'static Owner,
    pub(super) parent: &'static ChildOf,
    pub(super) failure: Option<&'static Failed>,
    pub(super) captured: Option<&'static Captured>,
    pub(super) attempt: Option<&'static crate::Attempt>,
}

#[derive(SystemParam)]
pub struct Facts<'w, 's> {
    values: Query<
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
    >,
    states: Query<'w, 's, (&'static OperationState, &'static ChildOf), With<Io>>,
    pub(super) requests: Query<'w, 's, ScopeRequestRow, With<Work>>,
    roots: Query<'w, 's, &'static OperationState, Without<Io>>,
}

impl Facts<'_, '_> {
    pub(super) fn live(&self, mut entity: Entity) -> bool {
        if crate::platform::SignalPending::from(()).0.is_some() {
            return false;
        }
        loop {
            let Ok(row) = self.requests.get(entity) else {
                return false;
            };
            if row.failure.is_some() || row.owner.0 != row.parent.parent() {
                return false;
            }
            if let Some(captured) = row.captured
                && (captured.root != row.root.0
                    || captured.root != row.parent.parent()
                    || row
                        .attempt
                        .is_none_or(|current| current.0 != captured.attempt))
            {
                return false;
            }
            if row.owner.0 == row.root.0 {
                return row.captured.is_some()
                    && self
                        .roots
                        .get(row.root.0)
                        .is_ok_and(|state| *state == OperationState::Running);
            }
            entity = row.owner.0;
        }
    }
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
            return str::from_utf8(bytes).ok().map(String::from);
        }
        if let Some(ToolOutput(output)) = self.get::<ToolOutput, R>(owner) {
            return str::from_utf8(&output.stdout).ok().map(String::from);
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

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct RequestRow<R: Component, P: Component<Mutability = Mutable>> {
    pub(super) entity: Entity,
    pub(super) request: &'static R,
    pub(super) checkout: &'static Checkout,
    pub(super) settings: &'static Settings,
    pub(super) phase: &'static mut P,
    pub(super) sequence: &'static mut Sequence,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct SnapshotRequestRow {
    pub(super) entity: Entity,
    pub(super) request: &'static Snapshot,
    pub(super) checkout: &'static Checkout,
    pub(super) phase: &'static mut SnapshotPhase,
    pub(super) sequence: &'static mut Sequence,
}

#[derive(QueryFilter)]
pub(super) struct ActiveRequest {
    _root: With<Root>,
    _not_io: Without<Io>,
    _incomplete: Without<Complete>,
    _unfailed: Without<Failed>,
}
