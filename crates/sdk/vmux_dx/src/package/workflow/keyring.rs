use super::DecideStep;
use super::Keychain;
use super::Keys;
use super::OriginalKeychain;
use super::Password;
use super::queries::Receipts;
use super::queries::{CaptureRequest, IoRequest};
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::execution::Failure;
use crate::package::storage::package_jobs::Write;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use base64::{Engine, engine::general_purpose::STANDARD};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::Order;

pub(super) struct KeyringPlugin;

impl bevy_app::Plugin for KeyringPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                create_keychain,
                configure_keychain,
                activate_keychain,
                confirm_keychain,
            )
                .chain()
                .in_set(DecideStep::Keyring),
        );
    }
}

fn create_keychain(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    keys: Keys,
    passwords: Query<&Password>,
    mut commands: Commands,
) {
    let Receipts {
        outputs: _outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainCreate | Phase::KeychainConfigure)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(directory), Ok(password)) = (
            contexts.get(scope.context),
            keys.directory(entity).ok_or(()),
            passwords.get(entity),
        ) else {
            continue;
        };
        let path = directory.0.path().join("signing.keychain-db");
        let result = (|| -> crate::Result<Vec<OsString>> {
            match *phase {
                Phase::KeychainCreate => {
                    let certificate = STANDARD
                        .decode(settings.0.required("APPLE_CERTIFICATE")?.as_encoded_bytes())?;
                    settings.0.required("APPLE_CERTIFICATE_PASSWORD")?;
                    settings.0.required("APPLE_SIGNING_IDENTITY")?;
                    commands.spawn(IoRequest::from((
                        entity,
                        Purpose::new(PurposeKind::Provision),
                        Write {
                            path: directory.0.path().join("cert.p12"),
                            bytes: certificate,
                            mode: 0o600,
                        },
                    )));
                    let key_entity = keys
                        .entity(entity)
                        .ok_or("Missing signing keychain entity")?;
                    commands.entity(key_entity).insert(Keychain(path.clone()));
                    *phase = Phase::KeychainConfigure;
                    Ok(vec![
                        "create-keychain".into(),
                        "-p".into(),
                        password.0.clone().into(),
                        path.into_os_string(),
                    ])
                }
                Phase::KeychainConfigure => {
                    *phase = Phase::KeychainUnlock;
                    Ok(vec![
                        "set-keychain-settings".into(),
                        "-lut".into(),
                        "21600".into(),
                        path.into_os_string(),
                    ])
                }
                _ => unreachable!(),
            }
        })();
        match result {
            Ok(arguments) => {
                commands.spawn(CaptureRequest::from((
                    entity,
                    if *phase == Phase::KeychainConfirm {
                        Purpose::new(PurposeKind::Identity)
                    } else {
                        Purpose::new(PurposeKind::Provision)
                    },
                    checkout,
                    settings,
                    "security",
                    arguments,
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
            }
        }
    }
}

fn configure_keychain(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    keys: Keys,
    passwords: Query<&Password>,
    mut commands: Commands,
) {
    let Receipts {
        outputs: _outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(
            *phase,
            Phase::KeychainUnlock | Phase::KeychainImport | Phase::KeychainPartition
        ) || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(directory), Ok(password)) = (
            contexts.get(scope.context),
            keys.directory(entity).ok_or(()),
            passwords.get(entity),
        ) else {
            continue;
        };
        let path = directory.0.path().join("signing.keychain-db");
        let result = (|| -> crate::Result<Vec<OsString>> {
            match *phase {
                Phase::KeychainUnlock => {
                    *phase = Phase::KeychainImport;
                    Ok(vec![
                        "unlock-keychain".into(),
                        "-p".into(),
                        password.0.clone().into(),
                        path.into_os_string(),
                    ])
                }
                Phase::KeychainImport => {
                    *phase = Phase::KeychainPartition;
                    Ok(vec![
                        "import".into(),
                        directory.0.path().join("cert.p12").into_os_string(),
                        "-P".into(),
                        settings
                            .0
                            .required("APPLE_CERTIFICATE_PASSWORD")?
                            .to_owned(),
                        "-A".into(),
                        "-f".into(),
                        "pkcs12".into(),
                        "-k".into(),
                        path.into_os_string(),
                    ])
                }
                Phase::KeychainPartition => {
                    *phase = Phase::KeychainActivate;
                    Ok(vec![
                        "set-key-partition-list".into(),
                        "-S".into(),
                        "apple-tool:,apple:".into(),
                        "-k".into(),
                        password.0.clone().into(),
                        path.into_os_string(),
                    ])
                }
                _ => unreachable!(),
            }
        })();
        match result {
            Ok(arguments) => {
                commands.spawn(CaptureRequest::from((
                    entity,
                    if *phase == Phase::KeychainConfirm {
                        Purpose::new(PurposeKind::Identity)
                    } else {
                        Purpose::new(PurposeKind::Provision)
                    },
                    checkout,
                    settings,
                    "security",
                    arguments,
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
            }
        }
    }
}

fn activate_keychain(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    keys: Keys,
    passwords: Query<&Password>,
    originals: Query<(&OriginalKeychain, &Order, &ChildOf)>,
    mut commands: Commands,
) {
    let Receipts {
        outputs: _outputs,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainActivate)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(directory), Ok(_password)) = (
            contexts.get(scope.context),
            keys.directory(entity).ok_or(()),
            passwords.get(entity),
        ) else {
            continue;
        };
        let path = directory.0.path().join("signing.keychain-db");
        let result: crate::Result<Vec<OsString>> = {
            match *phase {
                Phase::KeychainActivate => {
                    *phase = Phase::KeychainIdentity;
                    let mut arguments = vec![
                        "list-keychains".into(),
                        "-d".into(),
                        "user".into(),
                        "-s".into(),
                        path.into_os_string(),
                    ];
                    let mut original = Vec::new();
                    for (keychain, order, parent) in &originals {
                        if Some(parent.parent()) == keys.entity(entity) {
                            original.push((order.0, keychain.0.clone()));
                        }
                    }
                    original.sort_by_key(|(order, _)| *order);
                    for (_, path) in original {
                        arguments.push(path);
                    }
                    Ok(arguments)
                }
                _ => unreachable!(),
            }
        };
        match result {
            Ok(arguments) => {
                commands.spawn(CaptureRequest::from((
                    entity,
                    if *phase == Phase::KeychainConfirm {
                        Purpose::new(PurposeKind::Identity)
                    } else {
                        Purpose::new(PurposeKind::Provision)
                    },
                    checkout,
                    settings,
                    "security",
                    arguments,
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
            }
        }
    }
}

fn confirm_keychain(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    keys: Keys,
    passwords: Query<&Password>,
    mut commands: Commands,
) {
    let Receipts {
        outputs, pending, ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if !matches!(*phase, Phase::KeychainIdentity | Phase::KeychainConfirm)
            || pending.iter().any(|owner| owner.0 == entity)
        {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(directory), Ok(_password)) = (
            contexts.get(scope.context),
            keys.directory(entity).ok_or(()),
            passwords.get(entity),
        ) else {
            continue;
        };
        let path = directory.0.path().join("signing.keychain-db");
        let result: crate::Result<Vec<OsString>> = {
            if *phase == Phase::KeychainIdentity {
                *phase = Phase::KeychainConfirm;
            }
            Ok(vec![
                "find-identity".into(),
                "-v".into(),
                "-p".into(),
                "codesigning".into(),
                path.into_os_string(),
            ])
        };
        if *phase == Phase::KeychainConfirm {
            for (receipt, owner, purpose, output) in &outputs {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Identity && purpose.entity.is_none())
                {
                    continue;
                };
                let identity = settings
                    .0
                    .get("APPLE_SIGNING_IDENTITY")
                    .unwrap_or(OsStr::new(""))
                    .to_string_lossy();
                if !String::from_utf8_lossy(&output.0.stdout).contains(&format!("\"{identity}\"")) {
                    commands
                        .entity(entity)
                        .insert(super::state::Failed(Failure::message(
                            "APPLE_SIGNING_IDENTITY does not match the imported identity",
                        )));
                } else {
                    *phase = Phase::Packager
                };
                commands.entity(receipt).despawn();
            }
            if *phase == Phase::Packager {
                continue;
            };
            if outputs.iter().any(|(_, owner, purpose, _)| {
                owner.0 == entity
                    && (purpose.kind == PurposeKind::Identity && purpose.entity.is_none())
            }) {
                continue;
            };
        }
        match result {
            Ok(arguments) => {
                commands.spawn(CaptureRequest::from((
                    entity,
                    if *phase == Phase::KeychainConfirm {
                        Purpose::new(PurposeKind::Identity)
                    } else {
                        Purpose::new(PurposeKind::Provision)
                    },
                    checkout,
                    settings,
                    "security",
                    arguments,
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
            }
        }
    }
}
