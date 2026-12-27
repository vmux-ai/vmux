use super::Bundle;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
use super::KeychainScope;
use super::Keys;
use super::Observation;
use super::Published;
use super::ReleaseKeychain;
use super::Scope;
use super::Verify;
use super::Witness;
use super::queries::PublicationInputs;
use super::queries::Receipts;
use super::queries::{CaptureRequest, IoRequest};
use super::state::Complete;
use super::state::Failed;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::RecoveryFailure;
use crate::Lease;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::package::publication;
use crate::package::storage::cli_jobs::CreateTemporary;
use crate::package::storage::cli_jobs::Directory as TemporaryDirectory;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::ReadDirectory;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_ecs::Order;

pub(super) struct DeliverPlugin;

impl bevy_app::Plugin for DeliverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (verify_desktop, extract_certificate).chain(),
                cleanup_keychain,
                (observe_publication, publish_desktop).chain(),
            )
                .chain()
                .in_set(DecideStep::Deliver),
        );
    }
}

fn verify_desktop(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    verifications: Query<(), With<Verify>>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    mut commands: Commands,
) {
    let Receipts {
        paths,
        files,
        hashes,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::VerifyBundle || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let mut valid = true;
        for (receipt, owner, purpose, path) in &paths {
            if owner.0 != entity {
                continue;
            };
            match purpose.kind {
                PurposeKind::BundleRequired => valid &= path.0.is_some(),
                PurposeKind::BundleForbidden => valid &= path.0.is_none(),
                _ => continue,
            };
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, bytes) in &files {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::BundleLaunch && purpose.entity.is_none())
            {
                continue;
            };
            valid &= !bytes.0.windows(11).any(|window| window == b"{{PROFILE}}");
            commands.entity(receipt).despawn();
        }
        let mut cli = None;
        let mut desktop = None;
        for (receipt, owner, purpose, hash) in &hashes {
            if owner.0 != entity {
                continue;
            };
            match purpose.kind {
                PurposeKind::CliHash => cli = Some(&hash.0),
                PurposeKind::DesktopHash => desktop = Some(&hash.0),
                _ => continue,
            };
            commands.entity(receipt).despawn();
        }
        if !valid || cli.is_none() || desktop.is_none() || cli == desktop {
            commands.entity(entity).insert(Failed(Failure::message(
                "Package resources, LaunchAgent or executable identities failed validation",
            )));
            continue;
        };
        if verifications.contains(entity) {
            commands.entity(entity).insert(Complete);
            continue;
        };
        commands.spawn(CaptureRequest::from((
            entity,
            Purpose::new(PurposeKind::VerifyBundle),
            checkout,
            settings,
            "codesign",
            vec![
                "--verify".into(),
                "--deep".into(),
                "--strict".into(),
                bundle.0.clone().into_os_string(),
            ],
        )));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::new(PurposeKind::CertificateDirectory),
            CreateTemporary {
                parent: std::env::temp_dir(),
                prefix: "vmux-signature-check".into(),
            },
        )));
        *phase = Phase::Certificate;
    }
}

fn extract_certificate(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    directories: Query<super::queries::ReplyRow<TemporaryDirectory>, With<super::state::Received>>,
    pending: Query<&super::state::Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Certificate || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let (Ok(CheckoutSettingsItem { settings, .. }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        for (receipt, owner, purpose, directory) in &directories {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::CertificateDirectory && purpose.entity.is_none())
            {
                continue;
            };
            commands
                .entity(entity)
                .insert(CertificateDirectory(directory.0.clone()));
            commands.spawn(IoRequest::from((
                entity,
                Purpose::new(PurposeKind::Certificate),
                Capture {
                    environment: settings.0.clone(),
                    directory: directory.0.path().into(),
                    program: "codesign".into(),
                    arguments: vec![
                        "--display".into(),
                        "--extract-certificates".into(),
                        bundle.0.join("Contents/MacOS/vmux").into_os_string(),
                    ],
                },
            )));
            commands.entity(receipt).despawn();
        }
        *phase = Phase::Extracted;
    }
}

fn cleanup_keychain(
    requests: Query<(Entity, &Scope, Option<&Failed>, &Phase), With<Desktop>>,
    keys: Keys,
    guard_phases: Query<&CleanupPhase, With<KeychainScope>>,
    failures: Query<&RecoveryFailure>,
    certificates: Query<&CertificateDirectory>,
    receipts: Receipts,
    flights: Query<(&Witness, &Flight)>,
    mut commands: Commands,
) {
    let Receipts { paths, pending, .. } = receipts;
    for (entity, _, failure, phase) in &requests {
        if failure.is_none() && *phase != Phase::Extracted {
            continue;
        };
        if flights
            .iter()
            .any(|(witness, flight)| witness.owner == entity && FlightPending::from(flight).0)
        {
            continue;
        };
        if pending.iter().any(|owner| owner.0 == entity) && failure.is_none() {
            continue;
        };
        if *phase == Phase::Extracted && failure.is_none() {
            let Ok(directory) = certificates.get(entity) else {
                continue;
            };
            let mut checked = false;
            for (receipt, owner, purpose, metadata) in &paths {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Certificate && purpose.entity.is_none())
                {
                    continue;
                };
                checked = true;
                if !metadata
                    .0
                    .as_ref()
                    .is_some_and(|metadata| metadata.is_file() && metadata.len() > 0)
                {
                    commands.entity(entity).insert(Failed(Failure::message(
                        "Packaged CLI has no signing certificate",
                    )));
                }
                commands.entity(receipt).despawn();
            }
            if !checked
                && !keys.entity(entity).is_some_and(|guard| {
                    guard_phases
                        .get(guard)
                        .is_ok_and(|phase| *phase != CleanupPhase::Start)
                })
            {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::new(PurposeKind::Certificate),
                    Inspect(directory.0.path().join("codesign0")),
                )));
                continue;
            }
        }
        let Some(guard) = keys.entity(entity) else {
            commands.entity(entity).insert(CleanupPhase::Done);
            continue;
        };
        if guard_phases
            .get(guard)
            .is_ok_and(|phase| *phase == CleanupPhase::Done)
        {
            if let Ok(error) = failures.get(guard) {
                commands
                    .entity(entity)
                    .insert(RecoveryFailure(error.0.clone()));
                if failure.is_none() {
                    commands.entity(entity).insert(Failed(error.0.clone()));
                }
            } else if failure.is_none() {
                commands.entity(entity).insert(Phase::Publication);
            }
            commands.entity(entity).insert(CleanupPhase::Done);
        } else {
            commands.entity(guard).insert(ReleaseKeychain);
        }
    }
}

fn observe_publication(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    artifacts: PublicationInputs,
    pending: Query<&super::state::Owner, super::queries::PendingFilter>,
    desktops: Query<(), With<Desktop>>,
    mut commands: Commands,
) {
    let PublicationInputs {
        observations,
        processes,
        publications,
        results,
        ..
    } = artifacts;
    for (entity, scope, phase) in &mut requests {
        if *phase != Phase::Publication
            || !desktops.contains(entity)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        if let Ok(observation) = observations.get(entity) {
            if let Some(error) = processes.error(observation.0) {
                commands.entity(entity).insert(Failed(error.clone()));
                continue;
            };
            if !processes.ready(observation.0) {
                continue;
            };
        } else {
            let observation = commands
                .spawn((
                    crate::process_observation::Spec {
                        context: scope.context,
                        attempt: scope.attempt,
                    },
                    ChildOf(entity),
                ))
                .id();
            commands.entity(entity).insert(Observation(observation));
            continue;
        }
        if let Ok(publication) = publications.get(entity)
            && let Ok((ready, failure)) = results.get(publication.0)
        {
            if let Some(failure) = failure {
                commands.entity(entity).insert(Failed(failure.0.clone()));
            } else if ready {
                commands.entity(entity).insert(Complete);
            }
        }
    }
}

fn publish_desktop(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    artifacts: PublicationInputs,
    receipts: Receipts,
    loans: Query<&Lease>,
    desktops: Query<(), With<Desktop>>,
    mut commands: Commands,
) {
    let PublicationInputs {
        observations,
        processes,
        contexts,
        staging,
        publications,
        ..
    } = artifacts;
    let Receipts {
        entries, pending, ..
    } = receipts;
    for (entity, scope, phase) in &mut requests {
        if *phase != Phase::Publication
            || !desktops.contains(entity)
            || publications.contains(entity)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        }
        let Ok(observation) = observations.get(entity) else {
            continue;
        };
        if !processes.ready(observation.0) {
            continue;
        }
        let (Ok(checkout), Ok(staging)) = (contexts.get(scope.context), staging.get(entity)) else {
            continue;
        };
        let release_dir = crate::repository::CheckoutDirectory::from((checkout, "release")).0;
        let mut listed = false;
        for (receipt, owner, purpose, entries) in &entries {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Staging && purpose.entity.is_none())
            {
                continue;
            };
            listed = true;
            if entries.0.iter().any(|(path, _)| {
                path.file_name()
                    .is_some_and(|name| processes.uses(observation.0, &release_dir.join(name)))
            }) {
                commands.entity(entity).insert(Failed(Failure::message(
                    "An artifact being replaced is running; quit that build first",
                )));
                continue;
            }
            let publication = commands
                .spawn((
                    publication::Publication {
                        owner: entity,
                        lease: loans.get(scope.context).ok().map(|lease| lease.0.clone()),
                        context: scope.context,
                        attempt: scope.attempt,
                        staging: staging.0.clone(),
                    },
                    crate::PendingDrain {
                        context: scope.context,
                    },
                ))
                .id();
            for (order, (path, _)) in entries.0.iter().enumerate() {
                let Some(name) = path.file_name() else {
                    continue;
                };
                if name == ".cargo-packager" {
                    continue;
                };
                commands.spawn((
                    publication::Move,
                    Cwd(path.clone()),
                    publication::Destination(release_dir.join(name)),
                    Order(order as u32),
                    ChildOf(publication),
                ));
            }
            commands.entity(entity).insert(Published(publication));
            commands.entity(receipt).despawn();
        }
        if !listed {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::new(PurposeKind::Staging),
                ReadDirectory(staging.0.path().into()),
            )));
        }
    }
}
