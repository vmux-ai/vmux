use super::Before;
use super::Binaries;
use super::Bundle;
use super::DecideStep;
use super::Scope;
use super::Verify;
use super::Web;
use super::queries::{ActiveRequest, CopyRequest, IoRequest, PendingFilter};
use super::state::Complete;
use super::state::Directory;
use super::state::Expected;
use super::state::Failed;
use super::state::File;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::Scanned;
use super::state::Source;
use crate::execution::Failure;
use crate::package::storage::package_jobs::{Fingerprint, Hash};
use crate::repository::Checkout;
use crate::storage_runtime::jobs::DirectoryEntries;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ReadDirectory;
use crate::storage_runtime::jobs::ReadFile;
use crate::{CheckoutSettings, CheckoutSettingsItem};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::str;
use vmux_ecs::Cwd;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FrontendPhase {
    Scan,
    Verify,
}

pub(super) struct FrontendPlugin;

impl bevy_app::Plugin for FrontendPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (FrontendPhase::Scan, FrontendPhase::Verify)
                .chain()
                .in_set(DecideStep::Frontend),
        )
        .add_systems(
            Update,
            (prepare_web, scan_web, scan_directories)
                .chain()
                .in_set(FrontendPhase::Scan),
        )
        .add_systems(
            Update,
            (hash_web, verify_web, copy_binaries)
                .chain()
                .in_set(FrontendPhase::Verify),
        );
    }
}

fn prepare_web(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    verifications: Query<&Verify>,
    webs: Query<&Web>,
    before: Query<&Before>,
    contexts: Query<&Checkout>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase == Phase::Start
            && let Ok(verification) = verifications.get(entity)
        {
            if verification.app.as_os_str().is_empty() {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message("Missing app bundle path")));
                continue;
            };
            commands
                .entity(entity)
                .insert(Bundle(verification.app.clone()));
            *phase = Phase::InspectBundle;
            continue;
        }
        let source = if *phase == Phase::Start {
            if let Ok(web) = webs.get(entity) {
                web.directory.clone()
            } else if let Ok(request) = before.get(entity) {
                if !request.force && request.format != "dmg" {
                    commands.entity(entity).insert(Complete);
                    continue;
                }
                let Ok(checkout) = contexts.get(scope.context) else {
                    continue;
                };
                if request.app.as_os_str().is_empty() {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message("Missing VMUX_APP_BUNDLE")));
                    continue;
                };
                if !request.app.is_absolute() || request.app.extension() != Some(OsStr::new("app"))
                {
                    commands.entity(entity).insert(Failed(Failure::message(
                        "Packaging requires an absolute app bundle path",
                    )));
                    continue;
                }
                commands.entity(entity).insert(Bundle(request.app.clone()));
                let web_dir = crate::project_config::DxProjectConfig::load(&checkout.root)
                    .ok()
                    .and_then(|config| config.packaging.and_then(|pkg| pkg.web_bundle_dir))
                    .unwrap_or_else(|| "dist".into());
                checkout.root.join(web_dir)
            } else {
                continue;
            }
        } else if *phase == Phase::Web {
            let Ok(checkout) = contexts.get(scope.context) else {
                continue;
            };
            let web_dir = crate::project_config::DxProjectConfig::load(&checkout.root)
                .ok()
                .and_then(|config| config.packaging.and_then(|pkg| pkg.web_bundle_dir))
                .unwrap_or_else(|| "dist".into());
            checkout.root.join(web_dir)
        } else {
            continue;
        };
        for name in [
            "assets/index.css",
            "assets/theme.css",
            "assets/favicons/tools.svg",
        ] {
            commands.spawn(IoRequest::from((
                entity,
                Purpose::new(PurposeKind::Required),
                Inspect(source.join(name)),
            )));
        }
        commands.spawn(IoRequest::from((
            entity,
            Purpose::new(PurposeKind::Stamp),
            ReadFile(source.join(".bundle-stamp")),
        )));
        commands.entity(entity).insert(Source(source));
        *phase = Phase::Stamp;
    }
}

fn scan_web(
    mut requests: Query<(Entity, &Scope, &mut Phase, &Source), ActiveRequest>,
    required: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    stamps: Query<(Entity, &Owner, &Purpose, &FileBytes), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, _, mut phase, source) in &mut requests {
        if pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        if *phase == Phase::Stamp {
            let mut valid = true;
            for (receipt, owner, purpose, metadata) in &required {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Required && purpose.entity.is_none())
                {
                    continue;
                };
                if !metadata.0.as_ref().is_some_and(|value| value.is_file()) {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message("Incomplete stylesheet bundle")));
                    valid = false;
                }
                commands.entity(receipt).despawn();
            }
            for (receipt, owner, purpose, bytes) in &stamps {
                if owner.0 != entity
                    || !(purpose.kind == PurposeKind::Stamp && purpose.entity.is_none())
                {
                    continue;
                };
                let mut expected = BTreeSet::new();
                if let Ok(text) = str::from_utf8(&bytes.0) {
                    for line in text.lines() {
                        let Some((hash, name)) = line.split_once("  ") else {
                            valid = false;
                            break;
                        };
                        if hash.len() != 64
                            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                            || name.is_empty()
                            || PathBuf::from(name).is_absolute()
                            || name.split('/').any(|part| matches!(part, "" | "." | ".."))
                            || !expected.insert(name.to_owned())
                        {
                            valid = false;
                            break;
                        }
                        commands.spawn((
                            Expected(hash.into()),
                            Cwd(source.0.join(name)),
                            File,
                            Owner(entity),
                            ChildOf(entity),
                        ));
                    }
                } else {
                    valid = false
                };
                commands.entity(receipt).despawn();
            }
            if !valid {
                commands.entity(entity).insert(Failed(Failure::message(
                    "Invalid or unsafe stylesheet stamp",
                )));
                continue;
            }
            commands.spawn((Directory, Cwd(source.0.clone()), ChildOf(entity)));
            *phase = Phase::Scan;
            continue;
        }
    }
}

fn scan_directories(
    mut requests: Query<(Entity, &Scope, &mut Phase), (ActiveRequest, With<Source>)>,
    entries: Query<(Entity, &Owner, &Purpose, &DirectoryEntries), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    directories: Query<(Entity, &Cwd, &ChildOf), (With<Directory>, Without<Scanned>)>,
    mut commands: Commands,
) {
    for (entity, _, mut phase) in &mut requests {
        if pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        if *phase != Phase::Scan {
            continue;
        };
        let mut remaining = false;
        for (directory, path, parent) in &directories {
            if parent.parent() != entity {
                continue;
            };
            remaining = true;
            let mut data = None;
            for (receipt, owner, purpose, value) in &entries {
                if owner.0 == entity
                    && matches!(purpose, Purpose { kind: PurposeKind::Directory, entity: Some(id) } if *id == directory)
                {
                    data = Some(&value.0);
                    commands.entity(receipt).despawn();
                    break;
                }
            }
            let Some(data) = data else {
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
            for (path, metadata) in data {
                if metadata.is_dir() {
                    commands.spawn((Directory, Cwd(path.clone()), ChildOf(entity)));
                } else if metadata.is_file()
                    && path.file_name() != Some(OsStr::new(".bundle-stamp"))
                {
                    commands.spawn((Cwd(path.clone()), Owner(entity), Actual, ChildOf(entity)));
                } else if !metadata.is_file() {
                    commands.entity(entity).insert(Failed(Failure::message(
                        "Stylesheet bundle contains a non-regular entry",
                    )));
                }
            }
            commands.entity(directory).insert(Scanned);
        }
        if !remaining {
            *phase = Phase::Hash
        };
    }
}

#[derive(Component)]
struct Actual;

fn hash_web(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    files: Query<(Entity, &Cwd, &Owner), With<File>>,
    mut commands: Commands,
) {
    for (entity, _, mut phase) in &mut requests {
        if *phase != Phase::Hash {
            continue;
        };
        for (file, path, owner) in &files {
            if owner.0 == entity {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose {
                        kind: PurposeKind::Hash,
                        entity: Some(file),
                    },
                    Hash(path.0.clone()),
                )));
            }
        }
        *phase = Phase::Verify;
    }
}

fn verify_web(
    mut requests: Query<(Entity, &Scope, &mut Phase, Has<Binaries>, Has<Before>), ActiveRequest>,
    hashes: Query<(Entity, &Owner, &Purpose, &Fingerprint), With<Received>>,
    pending: Query<&Owner, PendingFilter>,
    files: Query<(Entity, &Cwd, &Owner, &Expected), With<File>>,
    actual: Query<(&Cwd, &Owner), With<Actual>>,
    mut commands: Commands,
) {
    for (entity, _, mut phase, is_binaries, is_before) in &mut requests {
        if *phase != Phase::Verify || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let mut expected_paths = BTreeSet::new();
        let mut valid = true;
        for (file, path, owner, expected) in &files {
            if owner.0 != entity {
                continue;
            };
            expected_paths.insert(path.0.clone());
            let mut matched = false;
            for (receipt, owner, purpose, hash) in &hashes {
                if owner.0 == entity
                    && matches!(purpose, Purpose { kind: PurposeKind::Hash, entity: Some(id) } if *id == file)
                {
                    matched = hash.0 == expected.0;
                    commands.entity(receipt).despawn();
                    break;
                }
            }
            valid &= matched;
        }
        let mut actual_paths = BTreeSet::new();
        for (path, owner) in &actual {
            if owner.0 == entity {
                actual_paths.insert(path.0.clone());
            }
        }
        if !valid || actual_paths != expected_paths {
            commands.entity(entity).insert(Failed(Failure::message(
                "Stylesheet checksum or file coverage mismatch",
            )));
        } else if is_binaries {
            *phase = Phase::Copy;
        } else if is_before {
            *phase = Phase::Cef;
        } else {
            *phase = Phase::Done;
            commands.entity(entity).insert(Complete);
        }
    }
}

fn copy_binaries(
    mut requests: Query<(Entity, &Scope, &mut Phase), ActiveRequest>,
    binaries: Query<(), With<Binaries>>,
    contexts: Query<CheckoutSettings>,
    pending: Query<&Owner, PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !binaries.contains(entity) {
            continue;
        };
        if *phase == Phase::Copy {
            let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context)
            else {
                continue;
            };
            let project = match crate::project_config::DxProjectConfig::load(&checkout.root) {
                Ok(project) => project,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from_error(error)));
                    continue;
                }
            };
            let product = match settings.0.product(&checkout.root) {
                Ok(product) => product,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from_error(error)));
                    continue;
                }
            };
            let release = crate::repository::CheckoutDirectory::from((checkout, "release")).0;
            let mut copies = Vec::new();
            if let Some(cef) = project.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()) {
                let profile = cef.helper_release_profile.as_deref().unwrap_or("release");
                copies.push((
                    crate::repository::CheckoutDirectory::from((checkout, profile))
                        .0
                        .join(&cef.helper_bin),
                    release.join(&cef.helper_bin),
                ));
            }
            if let Some(service) = project
                .targets
                .desktop
                .as_ref()
                .and_then(|desktop| desktop.service_daemon.as_ref())
            {
                copies.push((
                    release.join(&service.bin),
                    release.join(product.value("VMUX_HOST_SERVICE_NAME")),
                ));
            }
            for (source, destination) in copies {
                commands.spawn(CopyRequest::from((entity, source, destination)));
            }
            *phase = Phase::Done;
        } else if *phase == Phase::Done && !pending.iter().any(|owner| owner.0 == entity) {
            commands.entity(entity).insert(Complete);
        }
    }
}
