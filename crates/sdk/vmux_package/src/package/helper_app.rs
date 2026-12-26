use super::Bundle;
use super::DecideStep;
use super::queries::Receipts;
use super::queries::{CaptureRequest, CopyRequest, IoRequest, WriteRequest};
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::path::PathBuf;
use vmux_dx::execution::Failure;
use vmux_dx::storage_runtime::jobs::Inspect;
use vmux_dx::storage_runtime::jobs::PathMetadata;
use vmux_dx::storage_runtime::jobs::ReadFile;
use vmux_dx::{CheckoutSettings, CheckoutSettingsItem};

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
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&super::state::Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Resources || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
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
            commands.spawn(CopyRequest::from((entity, source, destination)));
        }
        *phase = Phase::Service;
    }
}

fn embed_service(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    pending: Query<&super::state::Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::Service || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
                continue;
            }
        };
        let source = bundle
            .0
            .join("Contents/MacOS")
            .join(product.value("VMUX_HOST_SERVICE_NAME"));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::new(PurposeKind::Service),
            Inspect(source),
        )));
        commands.spawn(IoRequest::from((
            entity,
            Purpose::new(PurposeKind::Launch),
            ReadFile(checkout.root.join("packaging/macos/ai.vmux.service.plist")),
        )));
        *phase = Phase::ServiceCopy;
    }
}

fn remove_service(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    metadata: Query<super::queries::ReplyRow<PathMetadata>, With<super::state::Received>>,
    pending: Query<&super::state::Owner, super::queries::PendingFilter>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if *phase != Phase::ServiceCopy || pending.iter().any(|owner| owner.0 == entity) {
            continue;
        };
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(super::state::Failed(Failure::from_error(error)));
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
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Service && purpose.entity.is_none())
            {
                continue;
            };
            inspected = true;
            if metadata
                .0
                .as_ref()
                .is_some_and(|metadata| metadata.is_file())
            {
                commands.spawn(CopyRequest::from((
                    entity,
                    source.clone(),
                    destination.clone(),
                )));
                commands.entity(entity).insert(RemoveService);
            } else {
                commands.spawn(IoRequest::from((
                    entity,
                    Purpose::new(PurposeKind::Required),
                    Inspect(destination.clone()),
                )));
            }
            commands.entity(receipt).despawn();
        }
        if inspected {
            *phase = Phase::ServiceConfig
        };
    }
}

#[derive(Component)]
struct RemoveService;

fn configure_service(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    receipts: Receipts,
    contexts: Query<CheckoutSettings>,
    bundles: Query<&Bundle>,
    removal: Query<(), With<RemoveService>>,
    mut commands: Commands,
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
        }
        let (Ok(CheckoutSettingsItem { checkout, settings }), Ok(bundle)) =
            (contexts.get(scope.context), bundles.get(entity))
        else {
            continue;
        };
        let result = (|| -> crate::Result<()> {
            let product = settings.0.product(&checkout.root)?;
            let (profile, label) = ServicePlistTemplate::service_identity(&settings.0, &product)?;
            let service = bundle
                .0
                .join("Contents/Library/LoginItems")
                .join(product.value("VMUX_HOST_SERVICE_BUNDLE"))
                .join("Contents");
            if removal.contains(entity) {
                commands.spawn(CaptureRequest::from((
                    entity,
                    checkout,
                    settings,
                    bundle
                        .0
                        .join("Contents/MacOS")
                        .join(product.value("VMUX_HOST_SERVICE_NAME")),
                )));
            }
            for (receipt, owner, purpose, metadata) in &metadata {
                if owner.0 == entity
                    && purpose.kind == PurposeKind::Required
                    && purpose.entity.is_none()
                {
                    if !metadata.0.as_ref().is_some_and(|m| m.is_file()) {
                        return Err("Missing packaged service executable".into());
                    }
                    commands.entity(receipt).despawn();
                }
            }
            let mut prepared = false;
            for (receipt, owner, purpose, bytes) in &files {
                if owner.0 != entity
                    || purpose.kind != PurposeKind::Launch
                    || purpose.entity.is_some()
                {
                    continue;
                }
                let bundle_id = settings
                    .0
                    .get("VMUX_BUNDLE_ID")
                    .unwrap_or(OsStr::new("ai.vmux.desktop"))
                    .to_string_lossy();
                let (info_bytes, bytes) = ServicePlistTemplate(&bytes.0)
                    .service_plists(&product, &label, profile, &bundle_id)?;
                commands.spawn(WriteRequest::from((
                    entity,
                    service.join("Info.plist"),
                    info_bytes,
                )));
                commands.spawn(CopyRequest::from((
                    entity,
                    product.value("VMUX_HOST_ICON").into(),
                    service.join("Resources/Vmux.icns"),
                )));
                commands.spawn(WriteRequest::from((
                    entity,
                    bundle
                        .0
                        .join("Contents/Library/LaunchAgents")
                        .join(product.value("VMUX_HOST_AGENT_PLIST")),
                    bytes,
                )));
                commands.entity(receipt).despawn();
                prepared = true;
            }
            if !prepared {
                return Err("Missing service launch configuration".into());
            }
            Ok(())
        })();
        if let Err(error) = result {
            commands
                .entity(entity)
                .insert(super::state::Failed(Failure::from_error(error)));
            continue;
        };
        *phase = Phase::SignScan;
    }
}

struct ServicePlistTemplate<'a>(&'a [u8]);

impl ServicePlistTemplate<'_> {
    fn service_identity<'a>(
        environment: &'a vmux_dx::environment::Environment,
        product: &vmux_dx::product::ProductMetadata,
    ) -> crate::Result<(&'a str, String)> {
        let profile = environment
            .required("VMUX_BUILD_PROFILE")?
            .to_str()
            .ok_or("Invalid build profile")?;
        let hash = environment
            .get("VMUX_GIT_HASH")
            .unwrap_or(OsStr::new(""))
            .to_string_lossy();
        let id = product.value("VMUX_HOST_SERVICE_ID");
        let label = match profile {
            "local" => format!("{id}.{hash}"),
            "release" => id.to_owned(),
            _ => format!("{id}.{profile}"),
        };
        Ok((profile, label))
    }

    fn service_plists(
        &self,
        product: &vmux_dx::product::ProductMetadata,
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
