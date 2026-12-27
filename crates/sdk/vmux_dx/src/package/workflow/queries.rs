use super::Bundle;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::Desktop;
use super::Fast;
use super::KeychainScope;
use super::Keys;
use super::Manifest;
use super::Observation;
use super::Published;
use super::Scope;
use super::Staging;
use super::Version;
use super::Witness;
use super::state::Complete;
use super::state::Failed;
use super::state::Io;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::RecoveryFailure;
use crate::Lease;
use crate::Settings;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::package::publication;
use crate::package::storage::cli_jobs::Directory as TemporaryDirectory;
use crate::package::storage::package_jobs::Copy;
use crate::package::storage::package_jobs::Fingerprint;
use crate::package::storage::package_jobs::Write;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::DirectoryEntries;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use vmux_ecs::OperationBundle;
use vmux_ecs::OperationState;

pub(super) type RequestRow = (Entity, &'static Scope, &'static mut Phase);
pub(super) type ActiveRequest = (Without<Failed>, Without<Complete>);
pub(super) type ReplyRow<T> = (Entity, &'static Owner, &'static Purpose, &'static T);
pub(super) type PendingFilter = (With<Io>, Without<Received>);

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) files: Query<'w, 's, ReplyRow<FileBytes>, With<Received>>,
    pub(super) outputs: Query<'w, 's, ReplyRow<ToolOutput>, With<Received>>,
    pub(super) paths: Query<'w, 's, ReplyRow<PathMetadata>, With<Received>>,
    pub(super) hashes: Query<'w, 's, ReplyRow<Fingerprint>, With<Received>>,
    pub(super) entries: Query<'w, 's, ReplyRow<DirectoryEntries>, With<Received>>,
    pub(super) temporary: Query<'w, 's, ReplyRow<TemporaryDirectory>, With<Received>>,
    pub(super) pending: Query<'w, 's, &'static Owner, PendingFilter>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Loans<'w, 's> {
    pub(super) keys: Keys<'w, 's>,
    pub(super) staging: Query<'w, 's, &'static Staging>,
    pub(super) certificates: Query<'w, 's, &'static CertificateDirectory>,
    pub(super) targets: Query<'w, 's, &'static Lease>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Inputs<'w, 's> {
    pub(super) desktops: Query<'w, 's, &'static Desktop>,
    pub(super) fast: Query<'w, 's, &'static Fast>,
    pub(super) manifests: Query<'w, 's, &'static Manifest>,
    pub(super) versions: Query<'w, 's, &'static Version>,
    pub(super) names: Query<'w, 's, &'static Name>,
    pub(super) staging: Query<'w, 's, &'static Staging>,
    pub(super) bundles: Query<'w, 's, &'static Bundle>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct CleanupInputs<'w, 's> {
    pub(super) keys: Keys<'w, 's>,
    pub(super) phases: Query<'w, 's, &'static CleanupPhase, With<KeychainScope>>,
    pub(super) failures: Query<'w, 's, &'static RecoveryFailure>,
    pub(super) certificates: Query<'w, 's, &'static CertificateDirectory>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct GuardLifetimes<'w, 's> {
    pub(super) scopes: Query<'w, 's, &'static Scope, Without<Failed>>,
    pub(super) states: Query<'w, 's, &'static OperationState>,
    pub(super) flights: Query<'w, 's, (&'static Witness, &'static Flight)>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct PublicationInputs<'w, 's> {
    pub(super) observations: Query<'w, 's, &'static Observation>,
    pub(super) processes: crate::process_observation::Facts<'w, 's>,
    pub(super) contexts: Query<'w, 's, &'static Checkout>,
    pub(super) staging: Query<'w, 's, &'static Staging>,
    pub(super) publications: Query<'w, 's, &'static Published>,
    pub(super) results: Query<
        'w,
        's,
        (Has<vmux_ecs::Ready>, Option<&'static publication::Failed>),
        With<publication::Drained>,
    >,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Lifetimes<'w, 's> {
    pub(super) observations: Query<'w, 's, &'static Observation>,
    pub(super) processes: crate::process_observation::Facts<'w, 's>,
    pub(super) cleanup: Query<'w, 's, &'static CleanupPhase>,
    pub(super) flights: Query<'w, 's, (&'static Owner, &'static Flight)>,
    pub(super) rows: Query<'w, 's, (Entity, &'static ChildOf)>,
}

impl Lifetimes<'_, '_> {
    pub(super) fn drained(&self, entity: Entity, desktop: bool) -> bool {
        if self
            .flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
        {
            return false;
        };
        if self
            .observations
            .get(entity)
            .is_ok_and(|observation| !self.processes.drained(observation.0))
        {
            return false;
        };
        if desktop
            && !self
                .cleanup
                .get(entity)
                .is_ok_and(|phase| *phase == CleanupPhase::Done)
        {
            return false;
        };
        true
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct ArtifactResults<'w, 's> {
    pub(super) published: Query<'w, 's, &'static Published>,
    pub(super) publications: Query<'w, 's, (), With<publication::Drained>>,
    pub(super) destinations:
        Query<'w, 's, (&'static ChildOf, &'static publication::Destination), With<vmux_ecs::Ready>>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Outcomes<'w, 's> {
    pub(super) desktops: Query<'w, 's, (), With<Desktop>>,
    pub(super) recovery: Query<'w, 's, &'static RecoveryFailure>,
    pub(super) keys: Keys<'w, 's>,
}

impl Outcomes<'_, '_> {
    pub(super) fn result(&self, entity: Entity, error: Option<&Failed>) -> Result<(), Failure> {
        if let Some(error) = error {
            let Ok(recovery) = self.recovery.get(entity) else {
                return Err(error.0.clone());
            };
            let path = match self.keys.directory(entity) {
                Some(directory) => {
                    directory
                        .0
                        .retention()
                        .store(true, std::sync::atomic::Ordering::Release);
                    directory.0.path().display().to_string()
                }
                None => String::new(),
            };
            return Err(error.0.clone().context(&format!(
                "Keychain cleanup failed: {}; retained {}",
                recovery.0, path
            )));
        }
        Ok(())
    }
}

pub(super) type CaptureRequest = IoRequest<Capture>;
pub(super) type WriteRequest = IoRequest<Write>;
pub(super) type CopyRequest = IoRequest<Copy>;

#[derive(Bundle)]
pub(super) struct IoRequest<J: Component> {
    io: Io,
    owner: Owner,
    purpose: Purpose,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoRequest<J> {
    fn from((root, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io,
            owner: Owner(root),
            purpose,
            job,
            operation: OperationBundle::named("dx.package.io"),
            parent: ChildOf(root),
        }
    }
}

impl From<(Entity, PathBuf, Vec<u8>)> for IoRequest<Write> {
    fn from((entity, path, bytes): (Entity, PathBuf, Vec<u8>)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            Write {
                path,
                bytes,
                mode: 0o644,
            },
        ))
    }
}

impl From<(Entity, PathBuf, PathBuf)> for IoRequest<Copy> {
    fn from((entity, source, destination): (Entity, PathBuf, PathBuf)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            Copy {
                source,
                destination,
            },
        ))
    }
}

impl<P: Into<OsString>> From<(Entity, Purpose, &Checkout, &Settings, P, Vec<OsString>)>
    for IoRequest<Capture>
{
    fn from(
        (root, purpose, checkout, settings, program, arguments): (
            Entity,
            Purpose,
            &Checkout,
            &Settings,
            P,
            Vec<OsString>,
        ),
    ) -> Self {
        Self::from((
            root,
            purpose,
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: program.into(),
                arguments,
            },
        ))
    }
}

impl From<(Entity, &Checkout, &Settings, PathBuf)> for IoRequest<Capture> {
    fn from((entity, checkout, settings, path): (Entity, &Checkout, &Settings, PathBuf)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            checkout,
            settings,
            "rm",
            vec![path.into_os_string()],
        ))
    }
}
