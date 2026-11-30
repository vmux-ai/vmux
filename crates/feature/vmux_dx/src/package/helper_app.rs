use super::Bundle;
use super::DecideStep;
use super::queries::Pending;
use super::queries::Receipts;
use super::queries::Replies;
use super::queries::Requests;
use super::queries::Writer;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use crate::Settings;
use crate::driver::storage::DirectoryEntries;
use crate::driver::storage::FileBytes;
use crate::driver::storage::Inspect;
use crate::driver::storage::PathMetadata;
use crate::driver::storage::ReadFile;
use crate::execution::Failure;
use crate::repository::Checkout;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::path::PathBuf;
use vmux_ecs::Cwd;

pub(super) struct HelperAppPlugin;

impl bevy_app::Plugin for HelperAppPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resources, embed_service, remove_service, configure_service)
                .chain()
                .in_set(DecideStep::HelperApp),
        );
    }
}

fn resources(
    mut requests: Requests,
    contexts: Query<(&Checkout, &Settings)>,
    bundles: Query<&Bundle>,
    helpers: Replies<DirectoryEntries>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Resources || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok((checkout, settings)), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.fail(entity, Failure::from_error(error));
                continue;
            }
        };
        let destination = bundle.0.join("Contents/Resources");
        for (source, destination) in [
            (
                PathBuf::from(product.value("VMUX_HOST_ICON")),
                destination.join("Vmux.icns"),
            ),
            (
                PathBuf::from(product.value("VMUX_HOST_TRAY_ICON")),
                destination.join("tray.png"),
            ),
            (
                checkout.root.join("packaging/macos/crash_reporter.cfg"),
                destination.join("crash_reporter.cfg"),
            ),
        ] {
            io.copy(entity, source, destination);
        }
        for (receipt, owner, purpose, value) in &helpers {
            if owner.0 != entity || !purpose.is(PurposeKind::Helpers) {
                continue;
            };
            for (path, _) in &value.0 {
                if path.extension() != Some(OsStr::new("app")) {
                    continue;
                };
                io.copy(
                    entity,
                    product.value("VMUX_HOST_ICON").into(),
                    path.join("Contents/Resources/Vmux.icns"),
                );
                let helper = io
                    .commands
                    .spawn((
                        HelperPlist,
                        Cwd(path.join("Contents/Info.plist")),
                        ChildOf(entity),
                    ))
                    .id();
                io.request(
                    entity,
                    Purpose::targeted(PurposeKind::Plist, helper),
                    ReadFile(path.join("Contents/Info.plist")),
                );
            }
            io.commands.entity(receipt).despawn();
        }
        *phase = Phase::Service;
    }
}

#[derive(Component)]
struct HelperPlist;

fn embed_service(
    mut requests: Requests,
    contexts: Query<(&Checkout, &Settings)>,
    bundles: Query<&Bundle>,
    helper_paths: Query<&Cwd, With<HelperPlist>>,
    files: Replies<FileBytes>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Service || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok((checkout, settings)), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        for (receipt, owner, purpose, bytes) in &files {
            if owner.0 != entity {
                continue;
            };
            let Some(helper) = purpose.target(PurposeKind::Plist) else {
                continue;
            };
            let Ok(path) = helper_paths.get(*helper) else {
                continue;
            };
            let mut value = match plist::Value::from_reader(std::io::Cursor::new(&bytes.0)) {
                Ok(value) => value,
                Err(error) => {
                    io.fail(entity, Failure::message(error.to_string()));
                    continue;
                }
            };
            let Some(dictionary) = value.as_dictionary_mut() else {
                io.fail(entity, Failure::message("Invalid helper plist"));
                continue;
            };
            dictionary.insert(
                "CFBundleIconFile".into(),
                plist::Value::String("Vmux".into()),
            );
            let mut bytes = Vec::new();
            if let Err(error) = value.to_writer_xml(&mut bytes) {
                io.fail(entity, Failure::message(error.to_string()));
                continue;
            };
            io.write(entity, path.0.clone(), bytes);
            io.commands.entity(receipt).despawn();
        }
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.fail(entity, Failure::from_error(error));
                continue;
            }
        };
        let source = bundle
            .0
            .join("Contents/MacOS")
            .join(product.value("VMUX_HOST_SERVICE_NAME"));
        io.request(entity, Purpose::new(PurposeKind::Service), Inspect(source));
        io.request(
            entity,
            Purpose::new(PurposeKind::Launch),
            ReadFile(checkout.root.join("packaging/macos/ai.vmux.service.plist")),
        );
        *phase = Phase::ServiceCopy;
    }
}

fn remove_service(
    mut requests: Requests,
    contexts: Query<(&Checkout, &Settings)>,
    bundles: Query<&Bundle>,
    metadata: Replies<PathMetadata>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::ServiceCopy || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok((checkout, settings)), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.fail(entity, Failure::from_error(error));
                continue;
            }
        };
        let source = bundle
            .0
            .join("Contents/MacOS")
            .join(product.value("VMUX_HOST_SERVICE_NAME"));
        let destination = bundle
            .0
            .join("Contents/Library/LoginItems")
            .join(product.value("VMUX_HOST_SERVICE_BUNDLE"))
            .join("Contents/MacOS")
            .join(product.value("VMUX_HOST_SERVICE_NAME"));
        let mut inspected = false;
        for (receipt, owner, purpose, metadata) in &metadata {
            if owner.0 != entity || !purpose.is(PurposeKind::Service) {
                continue;
            };
            inspected = true;
            if metadata
                .0
                .as_ref()
                .is_some_and(|metadata| metadata.is_file())
            {
                io.copy(entity, source.clone(), destination.clone());
                io.commands.entity(entity).insert(RemoveService);
            } else {
                io.request(
                    entity,
                    Purpose::new(PurposeKind::Required),
                    Inspect(destination.clone()),
                );
            }
            io.commands.entity(receipt).despawn();
        }
        if inspected {
            *phase = Phase::ServiceConfig
        };
    }
}

#[derive(Component)]
struct RemoveService;

fn configure_service(
    mut requests: Requests,
    receipts: Receipts,
    contexts: Query<(&Checkout, &Settings)>,
    bundles: Query<&Bundle>,
    removal: Query<(), With<RemoveService>>,
    mut io: Writer,
) {
    let Receipts {
        files,
        paths: metadata,
        pending,
        ..
    } = receipts;
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::ServiceConfig || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok((checkout, settings)), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let product = settings.0.product(&checkout.root)?;
            let profile = settings
                .0
                .required("VMUX_BUILD_PROFILE")?
                .to_str()
                .ok_or("Invalid build profile")?;
            let hash = settings
                .0
                .get("VMUX_GIT_HASH")
                .unwrap_or(OsStr::new(""))
                .to_string_lossy();
            let label = if profile == "local" {
                format!("{}.{hash}", product.value("VMUX_HOST_SERVICE_ID"))
            } else if profile != "release" {
                format!("{}.{profile}", product.value("VMUX_HOST_SERVICE_ID"))
            } else {
                product.value("VMUX_HOST_SERVICE_ID").to_owned()
            };
            let service = bundle.service_contents(&product);
            if removal.contains(entity) {
                io.remove(
                    entity,
                    checkout,
                    settings,
                    bundle
                        .0
                        .join("Contents/MacOS")
                        .join(product.value("VMUX_HOST_SERVICE_NAME")),
                );
            }
            for (receipt, owner, purpose, metadata) in &metadata {
                if owner.0 == entity && purpose.is(PurposeKind::Required) {
                    if !metadata
                        .0
                        .as_ref()
                        .is_some_and(|metadata| metadata.is_file())
                    {
                        return Err("Missing packaged service executable".into());
                    };
                    io.commands.entity(receipt).despawn();
                }
            }
            let mut prepared = false;
            for (receipt, owner, purpose, bytes) in &files {
                if owner.0 != entity || !purpose.is(PurposeKind::Launch) {
                    continue;
                };
                let bundle_id = settings
                    .0
                    .get("VMUX_BUNDLE_ID")
                    .unwrap_or(OsStr::new("ai.vmux.desktop"))
                    .to_string_lossy();
                let (info_bytes, bytes) =
                    bytes.service_plists(&product, &label, profile, &bundle_id)?;
                io.write(entity, service.join("Info.plist"), info_bytes);
                io.copy(
                    entity,
                    product.value("VMUX_HOST_ICON").into(),
                    service.join("Resources/Vmux.icns"),
                );
                io.write(
                    entity,
                    bundle
                        .0
                        .join("Contents/Library/LaunchAgents")
                        .join(product.value("VMUX_HOST_AGENT_PLIST")),
                    bytes,
                );
                io.commands.entity(receipt).despawn();
                prepared = true;
            }
            if !prepared {
                return Err("Missing service launch configuration".into());
            }
            Ok(())
        })();
        if let Err(error) = result {
            io.fail(entity, Failure::from_error(error));
            continue;
        };
        *phase = Phase::SignScan;
    }
}

impl FileBytes {
    fn service_plists(
        &self,
        product: &crate::product::ProductMetadata,
        label: &str,
        profile: &str,
        bundle_id: &str,
    ) -> crate::Result<(Vec<u8>, Vec<u8>)> {
        let name = product.value("VMUX_HOST_SERVICE_NAME");
        let mut info = plist::Dictionary::new();
        for (key, value) in [
            ("CFBundleDevelopmentRegion", "en"),
            ("CFBundleExecutable", name),
            ("CFBundleName", name),
            ("CFBundleDisplayName", name),
            ("CFBundleIdentifier", label),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleIconFile", "Vmux"),
        ] {
            info.insert(key.into(), plist::Value::String(value.into()));
        }
        info.insert("LSUIElement".into(), plist::Value::Boolean(true));
        let mut info_bytes = Vec::new();
        plist::Value::Dictionary(info).to_writer_xml(&mut info_bytes)?;
        let mut launch = plist::Value::from_reader(std::io::Cursor::new(&self.0))?;
        let dictionary = launch
            .as_dictionary_mut()
            .ok_or("Invalid service launch plist")?;
        dictionary.insert("Label".into(), plist::Value::String(label.to_owned()));
        dictionary.insert(
            "BundleProgram".into(),
            plist::Value::String(format!(
                "Contents/Library/LoginItems/{}/Contents/MacOS/{}",
                product.value("VMUX_HOST_SERVICE_BUNDLE"),
                product.value("VMUX_HOST_SERVICE_NAME")
            )),
        );
        dictionary.insert(
            "AssociatedBundleIdentifiers".into(),
            plist::Value::Array(vec![plist::Value::String(bundle_id.to_owned())]),
        );
        dictionary
            .get_mut("EnvironmentVariables")
            .and_then(plist::Value::as_dictionary_mut)
            .ok_or("Missing launch environment")?
            .insert(
                "VMUX_BUILD_PROFILE".into(),
                plist::Value::String(profile.into()),
            );
        let log = plist::Value::String(format!(
            "/tmp/{}-service.log",
            product.value("VMUX_HOST_RUNTIME_STEM")
        ));
        dictionary.insert("StandardOutPath".into(), log.clone());
        dictionary.insert("StandardErrorPath".into(), log);
        let mut bytes = Vec::new();
        launch.to_writer_xml(&mut bytes)?;
        Ok((info_bytes, bytes))
    }
}
