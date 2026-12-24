use super::Binaries;
use super::Bundle;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::Desktop;
use super::Fast;
use super::Identifier;
use super::KeychainScope;
use super::Keys;
use super::Manifest;
use super::Observation;
use super::Published;
use super::Scope;
use super::SignTarget;
use super::Signed;
use super::Signing;
use super::SigningDirectory;
use super::Staging;
use super::Version;
use super::Witness;
use super::io::{Outcome, SubmittedParent};
use super::state::CargoPhase;
use super::state::CargoPreparation;
use super::state::Complete;
use super::state::Directory;
use super::state::Failed;
use super::state::Io;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::RecoveryFailure;
use super::state::Scanned;
use super::state::Submitted;
use crate::Lease;
use crate::Settings;
use crate::cli_package::jobs::Directory as TemporaryDirectory;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::package::jobs::Copy;
use crate::package::jobs::Fingerprint;
use crate::package::jobs::Write;
use crate::publication;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::DirectoryEntries;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use vmux_ecs::Cwd;
use vmux_ecs::OperationBundle;
use vmux_ecs::OperationState;
use vmux_ecs::Order;
use vmux_job::BlockingTaskFailed;
use vmux_job::BlockingTaskRunning;

pub(super) type Closing<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope, Option<&'static Failed>),
    Or<(With<Failed>, With<Complete>)>,
>;

pub(super) type WakeRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Scope>, Without<Failed>, Without<Complete>)>;

pub(super) type RetiredGuards<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static KeychainScope,
        &'static CleanupPhase,
        Option<&'static RecoveryFailure>,
        Option<&'static SigningDirectory>,
    ),
>;

pub(super) type SigningTargets<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Cwd,
        &'static Identifier,
        &'static Order,
        &'static ChildOf,
    ),
    (With<SignTarget>, Without<Signed>),
>;

pub(super) type SigningDirectories<'w, 's> =
    Query<'w, 's, (Entity, &'static Cwd, &'static ChildOf), (With<Signing>, Without<Scanned>)>;

pub(super) type WebDirectories<'w, 's> =
    Query<'w, 's, (Entity, &'static Cwd, &'static ChildOf), (With<Directory>, Without<Scanned>)>;

pub(super) type CargoRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope, &'static mut CargoPhase),
    (With<CargoPreparation>, Without<Failed>, Without<Complete>),
>;

pub(super) type CargoIncoming<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope),
    (Or<(With<Desktop>, With<Binaries>)>, Without<CargoPhase>),
>;

pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope, &'static mut Phase),
    (Without<Failed>, Without<Complete>),
>;
pub(super) type Replies<'w, 's, T> =
    Query<'w, 's, (Entity, &'static Owner, &'static Purpose, &'static T), With<Received>>;
pub(super) type Returned<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        &'static ChildOf,
        &'static SubmittedParent,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<Received>,
    ),
>;
pub(super) type Queued<'w, 's, J, V> = Query<
    'w,
    's,
    (Entity, &'static Owner, &'static ChildOf, &'static J),
    (
        With<Io>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;
pub(super) type Pending<'w, 's> = Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) files: Replies<'w, 's, FileBytes>,
    pub(super) outputs: Replies<'w, 's, ToolOutput>,
    pub(super) paths: Replies<'w, 's, PathMetadata>,
    pub(super) hashes: Replies<'w, 's, Fingerprint>,
    pub(super) entries: Replies<'w, 's, DirectoryEntries>,
    pub(super) temporary: Replies<'w, 's, TemporaryDirectory>,
    pub(super) pending: Pending<'w, 's>,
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

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Writer<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
}

impl Writer<'_, '_> {
    pub(super) fn write(&mut self, entity: Entity, path: PathBuf, bytes: Vec<u8>) {
        self.request(
            entity,
            Purpose::new(PurposeKind::Copy),
            Write {
                path,
                bytes,
                mode: 0o644,
            },
        );
    }

    pub(super) fn copy(&mut self, entity: Entity, source: PathBuf, destination: PathBuf) {
        self.request(
            entity,
            Purpose::new(PurposeKind::Copy),
            Copy {
                source,
                destination,
            },
        );
    }

    pub(super) fn remove(
        &mut self,
        entity: Entity,
        checkout: &Checkout,
        settings: &Settings,
        path: PathBuf,
    ) {
        self.capture(
            entity,
            Purpose::new(PurposeKind::Copy),
            checkout,
            settings,
            "rm",
            vec![path.into_os_string()],
        );
    }

    pub(super) fn fail(&mut self, entity: Entity, failure: Failure) {
        self.commands.entity(entity).insert(Failed(failure));
    }

    pub(super) fn request<J: Component>(
        &mut self,
        root: Entity,
        purpose: Purpose,
        job: J,
    ) -> Entity {
        let entity = self
            .commands
            .spawn((
                Io,
                Owner(root),
                purpose,
                job,
                OperationBundle::named("dx.package.io"),
                ChildOf(root),
            ))
            .id();
        if let Some(wake) = &self.wake {
            wake.0.wake_by_ref();
        }
        entity
    }

    pub(super) fn capture(
        &mut self,
        root: Entity,
        purpose: Purpose,
        checkout: &Checkout,
        settings: &Settings,
        program: impl Into<OsString>,
        arguments: Vec<OsString>,
    ) -> Entity {
        self.request(
            root,
            purpose,
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: program.into(),
                arguments,
            },
        )
    }
}
