use std::env;

use super::Bundle;
use super::CleanupPhase;
use super::DecideStep;
use super::GuardRef;
use super::KeychainScope;
use super::OriginalKeychain;
use super::Password;
use super::Scope;
use super::SigningDirectory;
use super::Staging;
use super::queries::{ActiveRequest, CaptureRequest, IoRequest, PendingFilter};
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use crate::Lease;
use crate::environment::EnvPresent;
use crate::package::storage::cli_jobs::{CreateTemporary, Directory as TemporaryDirectory};
use crate::storage_runtime::jobs::ToolOutput;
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
    mut requests: Query<(Entity, &Scope, &mut Phase, Option<&Name>), ActiveRequest>,
    directories: Query<(Entity, &Owner, &Purpose, &TemporaryDirectory), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, name) in &mut requests {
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
            let Some(name) = name else {
                continue;
            };
            commands.entity(entity).insert((
                Staging(directory.0.clone()),
                Bundle(directory.0.path.join(format!("{}.app", name.as_str()))),
            ));
            commands.entity(receipt).despawn();
            created = true;
        }
        if created {
            commands.spawn(CaptureRequest::from((
                entity,
                Purpose::from(PurposeKind::Keychains),
                checkout,
                settings,
                "security",
                vec!["list-keychains".into(), "-d".into(), "user".into()],
            )));
            *phase = Phase::KeychainList;
        } else {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::Staging),
                CreateTemporary {
                    parent: crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                    prefix: ".vmux-package".into(),
                },
            )));
        }
    }
}

fn provision_keychain(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    contexts: Query<(CheckoutSettings, Option<&Lease>)>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainList) || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let Ok((CheckoutSettingsItem { checkout, settings }, lease)) = contexts.get(scope.context)
        else {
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
                        lease: lease.map(|lease| lease.0.clone()),
                    },
                    crate::PendingDrain {
                        context: scope.context,
                    },
                    CleanupPhase::Start,
                    Name::new("Signing keychain cleanup"),
                    vmux_ecs::CreatedAt(vmux_ecs::UnixMillis::now().0),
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
        if EnvPresent::from((&settings.0, "APPLE_CERTIFICATE")).0
            || EnvPresent::from((&settings.0, "APPLE_CERTIFICATE_PASSWORD")).0
        {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::from(PurposeKind::SigningDirectory),
                CreateTemporary {
                    parent: env::temp_dir(),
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
    mut requests: Query<(Entity, &Scope, &mut Phase, Option<&GuardRef>), ActiveRequest>,
    directories: Query<(Entity, &Owner, &Purpose, &TemporaryDirectory), With<Received>>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    contexts: Query<CheckoutSettings>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, guard_ref) in &mut requests {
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
                let Some(guard) = guard_ref.map(|reference| reference.0) else {
                    continue;
                };
                commands
                    .entity(guard)
                    .insert(SigningDirectory(directory.0.clone()));
                commands.spawn(CaptureRequest::from((
                    entity,
                    Purpose::from(PurposeKind::Password),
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
