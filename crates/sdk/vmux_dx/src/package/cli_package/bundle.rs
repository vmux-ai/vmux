use std::ffi::OsStr;
use std::path::PathBuf;
use std::str;

use base64::{Engine, engine::general_purpose::STANDARD};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, Order, Ready};

use super::{
    Complete, DecideStep, Failed, Io, IoBundle, Owner, Package, Phase, Published, Purpose,
    Received, Scope,
};
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::package::publication;
use crate::package::storage::cli_jobs::{Bytes, Directory, ReadArchive, WriteArchive};
use crate::package::storage::minisign::{
    MinisignPublicKey, MinisignSignature, MinisignVerification, VerifiedMinisign,
};
use crate::repository::Checkout;
use crate::storage_runtime::jobs::{Capture, Done, FileBytes, ReadFile, ToolOutput};
use crate::{CheckoutSettings, CheckoutSettingsItem};
use crate::{Lease, Settings};

pub(super) struct BundlePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum BundlePhase {
    Archive,
    Sign,
    Publish,
}

impl bevy_app::Plugin for BundlePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                BundlePhase::Archive,
                BundlePhase::Sign,
                BundlePhase::Publish,
            )
                .chain()
                .in_set(DecideStep::Bundle),
        )
        .add_systems(
            Update,
            (archive, ApplyDeferred)
                .chain()
                .in_set(BundlePhase::Archive),
        )
        .add_systems(
            Update,
            (sign_archive, ApplyDeferred, sign_binary)
                .chain()
                .in_set(BundlePhase::Sign),
        )
        .add_systems(
            Update,
            (verify, publish).chain().in_set(BundlePhase::Publish),
        );
    }
}

fn archive(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase, &Directory, &Name),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<CheckoutSettings>,
    outputs: Query<(Entity, &Owner, &Io, &ToolOutput), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, _, mut phase, directory, name) in &mut requests {
        let Ok(CheckoutSettingsItem { checkout, .. }) = contexts.get(scope.context) else {
            continue;
        };
        let archive = directory.0.path.join(name.as_str());
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity {
                continue;
            }
            if !output.0.status.success() {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(output.0.status)));
                commands.entity(receipt).despawn();
                continue;
            }
            match purpose.purpose {
                Purpose::Binary => {
                    *phase = Phase::Archive;
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::Archive,
                        WriteArchive {
                            binary: checkout.target.join("aarch64-apple-darwin/release/vmux"),
                            destination: archive.clone(),
                        },
                    )));
                }
                Purpose::Signature => {
                    *phase = Phase::Verify;
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::ArchiveBytes,
                        ReadArchive(archive.clone()),
                    )));
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::SignatureBytes,
                        ReadFile(directory.0.path.join(format!("{}.sig", name.as_str()))),
                    )));
                }
                _ => continue,
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn sign_archive(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase, &Directory, &Name),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<CheckoutSettings>,
    done: Query<(Entity, &Owner, &Io, &Done), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, _, mut phase, directory, name) in &mut requests {
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let archive = directory.0.path.join(name.as_str());
        for (receipt, owner, purpose, _) in &done {
            if owner.0 != entity || !matches!(purpose.purpose, Purpose::Archive) {
                continue;
            }
            let key = match RequiredEnvVar::try_from((&settings.0, "VMUX_UPDATE_PRIVATE_KEY"))
                .map(|v| v.0)
            {
                Ok(key) => key.to_owned(),
                Err(error) => {
                    commands.entity(entity).insert(Failed(Failure::from(error)));
                    continue;
                }
            };
            *phase = Phase::SignArchive;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::Signature,
                Capture {
                    environment: settings.0.clone(),
                    directory: checkout.root.clone(),
                    program: EnvVar::from((&settings.0, "CARGO_BIN"))
                        .0
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    arguments: vec![
                        "packager".into(),
                        "signer".into(),
                        "sign".into(),
                        archive.clone().into_os_string(),
                        "--private-key".into(),
                        key,
                        "--password".into(),
                        EnvVar::from((&settings.0, "VMUX_UPDATE_PRIVATE_KEY_PASSWORD"))
                            .0
                            .unwrap_or(OsStr::new(""))
                            .to_owned(),
                    ],
                },
            )));
            commands.entity(receipt).despawn();
        }
    }
}

fn sign_binary(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase, &Directory, &Name),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<CheckoutSettings>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, scope, _, phase, directory, name) in &mut requests {
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let _archive = directory.0.path.join(name.as_str());
        if *phase != Phase::SignBinary || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let identity =
            match RequiredEnvVar::try_from((&settings.0, "APPLE_SIGNING_IDENTITY")).map(|v| v.0) {
                Ok(value) => value.to_owned(),
                Err(error) => {
                    commands.entity(entity).insert(Failed(Failure::from(error)));
                    continue;
                }
            };
        let entitlements = EnvVar::from((&settings.0, "VMUX_HOST_ENTITLEMENTS"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| checkout.root.join("packaging/macos/Vmux.entitlements"));
        let namespace = EnvVar::from((&settings.0, "VMUX_HOST_NAMESPACE"))
            .0
            .unwrap_or(OsStr::new("ai.vmux"))
            .to_string_lossy();
        let identifier = EnvVar::from((&settings.0, "VMUX_HOST_CLI_ID"))
            .0
            .map(OsStr::to_owned)
            .unwrap_or_else(|| format!("{namespace}.cli").into());
        let mut arguments = vec![
            "--force".into(),
            "--verify".into(),
            "--sign".into(),
            identity,
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            entitlements.into_os_string(),
        ];
        if let Some(keychain) = EnvVar::from((&settings.0, "CODESIGN_KEYCHAIN")).0 {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        arguments.extend([
            "--identifier".into(),
            identifier,
            checkout
                .target
                .join("aarch64-apple-darwin/release/vmux")
                .into_os_string(),
        ]);
        commands.spawn(IoBundle::from((
            entity,
            Purpose::Binary,
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: "codesign".into(),
                arguments,
            },
        )));
    }
}

fn verify(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<&Settings>,
    archives: Query<(Entity, &Owner, &Io, &Bytes), With<Received>>,
    signatures: Query<(Entity, &Owner, &Io, &FileBytes), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, _, mut phase) in &mut requests {
        if *phase != Phase::Verify {
            continue;
        }
        let Some((archive_receipt, _, _, archive)) =
            archives.iter().find(|(_, owner, _, _)| owner.0 == entity)
        else {
            continue;
        };
        let Some((signature_receipt, _, _, signature)) =
            signatures.iter().find(|(_, owner, purpose, _)| {
                owner.0 == entity && matches!(purpose.purpose, Purpose::SignatureBytes)
            })
        else {
            continue;
        };
        let Ok(settings) = contexts.get(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let key_text = String::from_utf8(
                STANDARD.decode(
                    RequiredEnvVar::try_from((&settings.0, "VMUX_UPDATE_PUBLIC_KEY"))
                        .map(|v| v.0)?
                        .as_encoded_bytes(),
                )?,
            )?;
            let signature_text =
                String::from_utf8(STANDARD.decode(str::from_utf8(&signature.0)?.trim())?)?;
            let public_key = MinisignPublicKey::try_from(key_text.as_str())?;
            let parsed_signature = MinisignSignature::try_from(signature_text.as_str())?;
            VerifiedMinisign::try_from(MinisignVerification {
                public_key: &public_key,
                signature: &parsed_signature,
                payload: &archive.0,
                allow_legacy: false,
            })?;
            Ok(())
        })();
        match result {
            Ok(()) => *phase = Phase::Publication,
            Err(error) => {
                commands.entity(entity).insert(Failed(Failure::from(error)));
            }
        }
        commands.entity(archive_receipt).despawn();
        commands.entity(signature_receipt).despawn();
    }
}

fn publish(
    mut requests: Query<
        (
            Entity,
            &Scope,
            &Package,
            &mut Phase,
            Option<&Directory>,
            Option<&Name>,
            Option<&Published>,
        ),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<(&Checkout, Option<&Lease>)>,
    results: Query<(Has<Ready>, Option<&publication::Failed>), With<publication::Drained>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, scope, _, mut phase, staging, name, published) in &mut requests {
        if *phase != Phase::Publication {
            continue;
        }
        if let Some(publication) = published {
            if let Ok((ready, error)) = results.get(publication.0) {
                if let Some(error) = error {
                    commands.entity(entity).insert(Failed(error.0.clone()));
                } else if ready {
                    *phase = Phase::Done;
                    commands.entity(entity).insert(Complete);
                }
            }
            continue;
        }
        let (Ok((checkout, lease)), Some(directory), Some(name)) =
            (contexts.get(scope.context), staging, name)
        else {
            continue;
        };
        let publication = commands
            .spawn((
                publication::Publication {
                    owner: entity,
                    lease: lease.map(|lease| lease.0.clone()),
                    context: scope.context,
                    attempt: scope.attempt,
                    staging: directory.0.clone(),
                },
                crate::PendingDrain {
                    context: scope.context,
                },
                Owner(entity),
            ))
            .id();
        for (order, name) in [name.as_str().to_owned(), format!("{}.sig", name.as_str())]
            .into_iter()
            .enumerate()
        {
            commands.spawn((
                publication::Move,
                Cwd(directory.0.path.join(&name)),
                publication::Destination(
                    crate::repository::CheckoutDirectory::from((checkout, "release"))
                        .0
                        .join(name),
                ),
                Order(order as u32),
                ChildOf(publication),
            ));
        }
        commands.entity(entity).insert(Published(publication));
        wake.0.wake_by_ref();
    }
}
