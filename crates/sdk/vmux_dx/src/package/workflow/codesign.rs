use super::Bundle;
use super::DecideStep;
use super::Identifier;
use super::Mach;
use super::Scope;
use super::SignTarget;
use super::Signed;
use super::Signing;
use super::queries::{CaptureRequest, IoRequest};
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Scanned;
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::product::ProductMetadata;
use crate::project_config::DxProjectConfig;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::DirectoryEntries;
use crate::storage_runtime::jobs::ReadDirectory;
use crate::storage_runtime::jobs::ToolOutput;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::Cwd;
use vmux_ecs::Order;

pub(super) struct CodesignPlugin;

impl bevy_app::Plugin for CodesignPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (scan_signatures, inspect_signatures, sign)
                .chain()
                .in_set(DecideStep::Codesign),
        );
    }
}

fn scan_signatures(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<&Checkout>,
    bundles: Query<&Bundle>,
    directories: Query<(Entity, &Cwd, &ChildOf), (With<Signing>, Without<Scanned>)>,
    started: Query<(), With<SignaturesStarted>>,
    entries: Query<(Entity, &Owner, &Purpose, &DirectoryEntries), With<super::state::Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::SignScan || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(checkout), Ok(bundle)) = (contexts.get(scope.context), bundles.get(entity)) else {
            continue;
        };
        let desktop_bin = DxProjectConfig::try_from(&checkout.root)
            .map(|config| <(&str, &str)>::from(&config).1.to_owned())
            .unwrap_or_default();
        let mut remaining = false;
        let mut found = false;
        for (directory, path, parent) in &directories {
            if parent.parent() != entity {
                continue;
            };
            found = true;
            remaining = true;
            let mut values = None;
            for (receipt, owner, purpose, entries) in &entries {
                if owner.0 == entity
                    && matches!(purpose, Purpose { kind: PurposeKind::Directory, entity: Some(id) } if *id == directory)
                {
                    values = Some(&entries.0);
                    commands.entity(receipt).despawn();
                    break;
                }
            }
            let Some(values) = values else {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose {
                        kind: PurposeKind::Directory,
                        entity: Some(directory),
                    },
                    ReadDirectory(path.0.clone()),
                )));
                continue;
            };
            for (path, metadata) in values {
                if metadata.is_dir() {
                    commands.spawn((Signing, Cwd(path.clone()), ChildOf(entity)));
                    if path.extension() == Some(OsStr::new("app")) {
                        commands.spawn((
                            SignTarget,
                            Cwd(path.clone()),
                            Identifier(None),
                            Order(2000u32.saturating_sub(path.components().count() as u32)),
                            ChildOf(entity),
                        ));
                    }
                } else if metadata.is_file()
                    && (path.starts_with(bundle.0.join("Contents/Frameworks"))
                        || path.parent() == Some(bundle.0.join("Contents/MacOS").as_path())
                            && path.file_name() != Some(OsStr::new(&desktop_bin)))
                {
                    commands.spawn((Mach, Cwd(path.clone()), ChildOf(entity)));
                }
            }
            commands.entity(directory).insert(Scanned);
        }
        if !started.contains(entity) && !found {
            for path in [
                bundle.0.join("Contents/Frameworks"),
                bundle.0.join("Contents/Library"),
                bundle.0.join("Contents/MacOS"),
            ] {
                commands.spawn((Signing, Cwd(path), ChildOf(entity)));
            }
            commands.entity(entity).insert(SignaturesStarted);
        } else if !remaining {
            *phase = Phase::SignInspect;
        }
    }
}

#[derive(Component)]
struct SignaturesStarted;

fn inspect_signatures(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    files: Query<(Entity, &Cwd, &ChildOf), With<Mach>>,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<super::state::Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::SignInspect || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
                continue;
            }
        };
        let mut inspected = false;
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity {
                continue;
            };
            let Some(file) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Inspect)
            else {
                continue;
            };
            let Ok((_, path, parent)) = files.get(*file) else {
                continue;
            };
            if parent.parent() != entity {
                continue;
            };
            inspected = true;
            if String::from_utf8_lossy(&output.0.stdout).contains("Mach-O") {
                let executable = path.0.parent() == Some(bundle.0.join("Contents/MacOS").as_path());
                let name = path
                    .0
                    .file_name()
                    .unwrap_or(OsStr::new(""))
                    .to_string_lossy();
                let identifier = if executable {
                    Some(if name == "vmux" {
                        product["VMUX_HOST_CLI_ID"].to_owned()
                    } else {
                        format!("{}.{}", &product["VMUX_HOST_NAMESPACE"], name)
                    })
                } else {
                    None
                };
                commands.entity(*file).insert((
                    SignTarget,
                    Identifier(identifier),
                    Order(if executable { 3000 } else { 0 }),
                ));
            }
            commands.entity(receipt).despawn();
        }
        if inspected || files.iter().all(|(_, _, parent)| parent.parent() != entity) {
            commands.spawn((
                SignTarget,
                Cwd(bundle
                    .0
                    .join("Contents/Frameworks/Chromium Embedded Framework.framework")),
                Identifier(None),
                Order(1000),
                ChildOf(entity),
            ));
            commands.spawn((
                SignTarget,
                Cwd(bundle.0.clone()),
                Identifier(None),
                Order(4000),
                ChildOf(entity),
            ));
            *phase = Phase::Sign;
        } else {
            for (file, path, parent) in &files {
                if parent.parent() == entity {
                    commands.spawn(CaptureRequest::from((
                        entity,
                        Purpose {
                            kind: PurposeKind::Inspect,
                            entity: Some(file),
                        },
                        checkout,
                        settings,
                        "file",
                        vec![path.0.clone().into_os_string()],
                    )));
                }
            }
        }
    }
}

fn sign(
    mut requests: Query<(Entity, &Scope, &mut Phase), super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    targets: Query<
        (Entity, &Cwd, &Identifier, &Order, &ChildOf),
        (With<SignTarget>, Without<Signed>),
    >,
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<super::state::Received>>,
    pending: Query<&Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Sign || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let mut just_signed = None;
        for (receipt, owner, purpose, _) in &outputs {
            if owner.0 == entity
                && purpose.kind == PurposeKind::Signature
                && let Some(target) = purpose.entity
            {
                commands.entity(target).insert(Signed);
                just_signed = Some(target);
                commands.entity(receipt).despawn();
            }
        }
        let mut next = None;
        for (target, path, identifier, order, parent) in &targets {
            if parent.parent() != entity || just_signed == Some(target) {
                continue;
            };
            if next.as_ref().is_none_or(
                |(_, _, _, previous): &(Entity, &Cwd, &Identifier, &Order)| order.0 < previous.0,
            ) {
                next = Some((target, path, identifier, order));
            }
        }
        let Some((target, path, identifier, _)) = next else {
            *phase = Phase::Signature;
            continue;
        };
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        let result = (|| -> crate::Result<Vec<OsString>> {
            let project = DxProjectConfig::try_from(&checkout.root)?;
            let product = ProductMetadata::try_from((&settings.0, &checkout.root))?;
            let entitlements = path
                .0
                .file_name()
                .and_then(OsStr::to_str)
                .and_then(|name| {
                    project
                        .targets
                        .desktop
                        .as_ref()?
                        .helpers
                        .iter()
                        .find(|helper| helper.bin == name)?
                        .entitlements
                        .as_deref()
                        .map(|rel| checkout.root.join(rel))
                })
                .unwrap_or_else(|| (&product["VMUX_HOST_ENTITLEMENTS"]).into());
            let mut arguments: Vec<OsString> =
                ["--force", "--verify", "--sign"].map(OsString::from).into();
            arguments.push(
                RequiredEnvVar::try_from((&settings.0, "APPLE_SIGNING_IDENTITY"))?
                    .0
                    .to_owned(),
            );
            arguments.extend([
                "--options".into(),
                "runtime".into(),
                "--entitlements".into(),
                entitlements.into_os_string(),
            ]);
            if let Some(keychain) = EnvVar::from((&settings.0, "CODESIGN_KEYCHAIN")).0 {
                arguments.extend(["--keychain".into(), keychain.to_owned()]);
            }
            if let Some(identifier) = &identifier.0 {
                arguments.extend(["--identifier".into(), identifier.into()]);
            }
            arguments.push(path.0.clone().into_os_string());
            Ok(arguments)
        })();
        match result {
            Ok(arguments) => {
                let purpose = Purpose {
                    kind: PurposeKind::Signature,
                    entity: Some(target),
                };
                commands.spawn(CaptureRequest::from((
                    entity, purpose, checkout, settings, "codesign", arguments,
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from(error)));
            }
        }
    }
}
