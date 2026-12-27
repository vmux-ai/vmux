use super::Bundle;
use super::CleanupPhase;
use super::DecideStep;
use super::GuardRef;
use super::KeychainScope;
use super::Keys;
use super::OriginalKeychain;
use super::Password;
use super::SigningDirectory;
use super::Staging;
use super::queries::Receipts;
use super::queries::{CaptureRequest, IoRequest};
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::Lease;
use crate::package::storage::cli_jobs::CreateTemporary;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Order;

pub(super) struct ProvisioningPlugin;

impl bevy_app::Plugin for ProvisioningPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (create_staging, provision_keychain, prepare_certificate)
                .chain()
                .in_set(DecideStep::Provision),
        );
    }
}

fn create_staging(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    names: Query<&Name>,
    mut commands: Commands,
) {
    let Receipts {
        temporary: directories,
        outputs: _outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::Staging) || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };

        let mut created = false;
        for (receipt, owner, purpose, directory) in &directories {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Staging && purpose.entity.is_none())
            {
                continue;
            };
            let Ok(name) = names.get(entity) else {
                continue;
            };
            commands.entity(entity).insert((
                Staging(directory.0.clone()),
                Bundle(directory.0.path().join(format!("{}.app", name.as_str()))),
            ));
            commands.entity(receipt).despawn();
            created = true;
        }
        if created {
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::new(PurposeKind::Keychains),
                checkout,
                settings,
                "security",
                vec!["list-keychains".into(), "-d".into(), "user".into()],
            )));
            *phase = Phase::KeychainList;
        } else {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::new(PurposeKind::Staging),
                CreateTemporary {
                    parent: crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                    prefix: ".vmux-package".into(),
                },
            )));
        }
    }
}

fn provision_keychain(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    loans: Query<&Lease>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    let Receipts {
        temporary: _directories,
        outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainList) || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };

        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Keychains && purpose.entity.is_none())
            {
                continue;
            };
            let guard = commands
                .spawn((
                    KeychainScope {
                        owner: entity,
                        context: scope.context,
                        attempt: scope.attempt,
                        directory: checkout.root.clone(),
                        environment: settings.0.clone(),
                        lease: loans.get(scope.context).ok().map(|lease| lease.0.clone()),
                    },
                    crate::PendingDrain {
                        context: scope.context,
                    },
                    CleanupPhase::Start,
                    Name::new("Signing keychain cleanup"),
                    vmux_ecs::CreatedAt::now(),
                ))
                .id();
            commands.entity(entity).insert(GuardRef(guard));
            for (order, line) in String::from_utf8_lossy(&output.0.stdout)
                .lines()
                .enumerate()
            {
                let path = line.trim().trim_matches('"');
                if !path.is_empty() {
                    commands.spawn((
                        OriginalKeychain(path.into()),
                        Order(order as u32),
                        ChildOf(guard),
                    ));
                }
            }
            commands.entity(receipt).despawn();
        }
        if settings.0.present("APPLE_CERTIFICATE")
            || settings.0.present("APPLE_CERTIFICATE_PASSWORD")
        {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::new(PurposeKind::SigningDirectory),
                CreateTemporary {
                    parent: std::env::temp_dir(),
                    prefix: "vmux-build".into(),
                },
            )));
            *phase = Phase::KeychainTemporary;
        } else {
            *phase = Phase::Packager
        };
    }
}

fn prepare_certificate(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    keys: Keys,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    let Receipts {
        temporary: directories,
        outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainTemporary | Phase::KeychainPassword)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        if *phase == Phase::KeychainTemporary {
            for (receipt, owner, purpose, directory) in &directories {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::SigningDirectory && purpose.entity.is_none())
                {
                    continue;
                };
                let Some(guard) = keys.entity(entity) else {
                    continue;
                };
                commands
                    .entity(guard)
                    .insert(SigningDirectory(directory.0.clone()));
                commands.spawn(CaptureRequest::from((
                    entity,
                    Purpose::new(PurposeKind::Password),
                    checkout,
                    settings,
                    "uuidgen",
                    Vec::new(),
                )));
                commands.entity(receipt).despawn();
            }
            *phase = Phase::KeychainPassword;
        } else {
            for (receipt, owner, purpose, output) in &outputs {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Password && purpose.entity.is_none())
                {
                    continue;
                };
                commands.entity(entity).insert(Password(
                    String::from_utf8_lossy(&output.0.stdout).trim().into(),
                ));
                commands.entity(receipt).despawn();
                *phase = Phase::KeychainCreate;
            }
        }
    }
}
