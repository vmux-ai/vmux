use std::env;

use super::Bundle;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
use super::GuardRef;
use super::KeychainScope;
use super::Observation;
use super::Published;
use super::ReleaseKeychain;
use super::Scope;
use super::Staging;
use super::Verify;
use super::Witness;
use super::queries::{ActiveRequest, CaptureRequest, IoRequest, PendingFilter};
use super::state::Complete;
use super::state::Failed;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::RecoveryFailure;
use crate::Lease;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::package::publication;
use crate::package::storage::cli_jobs::CreateTemporary;
use crate::package::storage::cli_jobs::Directory as TemporaryDirectory;
use crate::package::storage::package_jobs::Fingerprint;
use crate::process_observation;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::DirectoryEntries;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ReadDirectory;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Order, Ready};

pub(super) struct DeliverPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DeliverPhase {
    Verify,
    Cleanup,
    Publish,
}

impl bevy_app::Plugin for DeliverPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                DeliverPhase::Verify,
                DeliverPhase::Cleanup,
                DeliverPhase::Publish,
            )
                .chain()
                .in_set(DecideStep::Deliver),
        )
        .add_systems(
            Update,
            (verify_desktop, extract_certificate)
                .chain()
                .in_set(DeliverPhase::Verify),
        )
        .add_systems(Update, cleanup_keychain.in_set(DeliverPhase::Cleanup))
        .add_systems(
            Update,
            (observe_publication, publish_desktop)
                .chain()
                .in_set(DeliverPhase::Publish),
        );
    }
}

fn verify_desktop(
    mut requests: Query<(Entity, &Scope, &mut Phase, &Bundle, Has<Verify>), ActiveRequest>,
    paths: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    files: Query<(Entity, &Owner, &Purpose, &FileBytes), With<Received>>,
    hashes: Query<(Entity, &Owner, &Purpose, &Fingerprint), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, bundle, verify) in &mut requests {
        if *phase != Phase::VerifyBundle || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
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
        if verify {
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
                parent: env::temp_dir(),
                prefix: "vmux-signature-check".into(),
            },
        )));
        *phase = Phase::Certificate;
    }
}

fn extract_certificate(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    directories: Query<(Entity, &Owner, &Purpose, &TemporaryDirectory), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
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
    requests: Query<
        (
            Entity,
            &Scope,
            Option<&Failed>,
            &Phase,
            Option<&GuardRef>,
            Option<&CertificateDirectory>,
        ),
        With<Desktop>,
    >,
    guards: Query<(&CleanupPhase, Option<&RecoveryFailure>), With<KeychainScope>>,
    paths: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    flights: Query<(&Witness, &Flight)>,
    mut commands: Commands,
) {
    for (entity, _, failure, phase, guard_ref, certificate) in &requests {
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
            let Some(directory) = certificate else {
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
                && !guard_ref.is_some_and(|guard| {
                    guards
                        .get(guard.0)
                        .is_ok_and(|(phase, _)| *phase != CleanupPhase::Start)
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
        let Some(guard) = guard_ref.map(|reference| reference.0) else {
            commands.entity(entity).insert(CleanupPhase::Done);
            continue;
        };
        if let Ok((guard_phase, guard_failure)) = guards.get(guard)
            && *guard_phase == CleanupPhase::Done
        {
            if let Some(error) = guard_failure {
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
    requests: Query<
        (
            Entity,
            &Scope,
            &Phase,
            Option<&Observation>,
            Option<&Published>,
        ),
        (ActiveRequest, With<Desktop>),
    >,
    obs_state: Query<
        (
            Has<Ready>,
            Has<process_observation::Drained>,
            Option<&process_observation::Failed>,
        ),
        With<process_observation::Spec>,
    >,
    results: Query<(Has<Ready>, Option<&publication::Failed>), With<publication::Drained>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, phase, observation, published) in &requests {
        if *phase != Phase::Publication || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        if let Some(observation) = observation {
            let Ok((ready, drained, error)) = obs_state.get(observation.0) else {
                continue;
            };
            if let Some(error) = error {
                commands.entity(entity).insert(Failed(error.0.clone()));
                continue;
            };
            if !(ready && drained) {
                continue;
            };
        } else {
            let observation = commands
                .spawn((
                    process_observation::Spec {
                        context: scope.context,
                        attempt: scope.attempt,
                    },
                    ChildOf(entity),
                ))
                .id();
            commands.entity(entity).insert(Observation(observation));
            continue;
        }
        if let Some(publication) = published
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
    requests: Query<
        (Entity, &Scope, &Phase, &Observation, &Staging),
        (ActiveRequest, With<Desktop>, Without<Published>),
    >,
    obs_ready: Query<
        (),
        (
            With<process_observation::Spec>,
            With<Ready>,
            With<process_observation::Drained>,
            Without<process_observation::Failed>,
        ),
    >,
    obs_uses: Query<
        (&process_observation::Owner, Option<&Name>, Option<&Cwd>),
        Or<(
            With<process_observation::Pid>,
            With<process_observation::Opened>,
        )>,
    >,
    contexts: Query<(&Checkout, Option<&Lease>)>,
    entries: Query<(Entity, &Owner, &Purpose, &DirectoryEntries), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, phase, observation, staging) in &requests {
        if *phase != Phase::Publication
            || pending.iter().any(|owner| owner.0 == entity)
            || !obs_ready.contains(observation.0)
        {
            continue;
        }
        let Ok((checkout, lease)) = contexts.get(scope.context) else {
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
                path.file_name().is_some_and(|name| {
                    let target = release_dir.join(name);
                    let text = target.to_string_lossy();
                    obs_uses.iter().any(|(obs_owner, command, opened)| {
                        obs_owner.0 == observation.0
                            && (command.is_some_and(|c| c.as_str().contains(text.as_ref()))
                                || opened.is_some_and(|o| o.0.starts_with(&target)))
                    })
                })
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
                        lease: lease.map(|lease| lease.0.clone()),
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
